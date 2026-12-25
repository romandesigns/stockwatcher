//! The real Alpaca stream client (`market_providers::alpaca_stream`) against the simulator's
//! Alpaca-compatible WebSocket, end to end: auth, subscribe, normalization, refusal, reconnect,
//! and live-vs-replay parity of the engine output.
//!
//! Lives here rather than in market-providers because provider-sim already depends on it (a
//! dev-dependency the other way would be a cycle).

use chart_engine::wire::ChartUpdate;
use chart_engine::{ChartEngine, Timeframe};
use chrono::NaiveDate;
use market_archive::fixture::{fixture_symbol, symbol_params};
use market_archive::{Archive, ArchiveConfig, FsyncPolicy};
use market_events::conditions::Tape;
use market_events::session::{SessionKind, et};
use market_events::{
    Cancel, CancelAction, Correction, MarketEvent, Price, Source, Status, StatusKind, Trade,
    UnixNanos, classify,
};
use market_providers::alpaca_stream::{
    AlpacaStream, AlpacaStreamConfig, Backoff, LiveSymbols, ReceiveTime, StreamFeed, StreamStats,
};
use market_providers::import::alpaca::AlpacaCredentials;
use market_providers::{
    ClockMode, ClockState, FeedItem, LinkState, LiveOptions, LiveProvider, MarketDataProvider,
    ProviderSession, ReplayProvider, Speed,
};
use market_replay::{ArchiveDaySource, EventSource, ReplayOptions, day_bounds};
use provider_sim::{Sim, SimConfig};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 15).unwrap()
}

fn at(h: u32, m: u32, s: u32) -> UnixNanos {
    et(day(), h, m, s, 0).unwrap()
}

fn sim_creds() -> AlpacaCredentials {
    AlpacaCredentials {
        key_id: "sim-key".into(),
        secret: "sim-secret".into(),
    }
}

/// The simulator's router on an ephemeral port.
async fn serve(sim: &Sim) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = sim.router();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

/// A TCP forwarder in front of the simulator whose live connections can be cut at once, like a
/// network drop: the listener stays up, so the client can reconnect through it.
struct Proxy {
    addr: SocketAddr,
    cut: broadcast::Sender<()>,
}

async fn proxy(upstream: SocketAddr) -> Proxy {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (cut, _) = broadcast::channel::<()>(4);
    let c = cut.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut down, _)) = listener.accept().await else {
                return;
            };
            let mut stop = c.subscribe();
            tokio::spawn(async move {
                let Ok(mut up) = TcpStream::connect(upstream).await else {
                    return;
                };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut down, &mut up) => {}
                    _ = stop.recv() => {} // both sockets drop here: an abrupt close
                }
            });
        }
    });
    Proxy { addr, cut }
}

fn fast_backoff() -> Backoff {
    Backoff {
        initial: Duration::from_millis(50),
        max: Duration::from_millis(200),
        stable_after: Duration::ZERO,
    }
}

fn client(
    base: String,
    symbols: LiveSymbols,
    creds: AlpacaCredentials,
    receive: ReceiveTime,
) -> (Box<AlpacaStream>, Arc<StreamStats>) {
    let mut c = AlpacaStreamConfig::new(base, StreamFeed::Sip, symbols, creds);
    c.backoff = fast_backoff();
    c.handshake_timeout = Duration::from_secs(5);
    c.receive_time = receive;
    let s = AlpacaStream::new(c);
    let stats = s.stats();
    (Box::new(s), stats)
}

fn start_live(feed: Box<AlpacaStream>) -> ProviderSession {
    Box::new(LiveProvider::with_feed(
        feed,
        LiveOptions {
            idle_tick: None,
            ..LiveOptions::default()
        },
    ))
    .start()
    .unwrap()
}

async fn next(s: &mut ProviderSession) -> FeedItem {
    tokio::time::timeout(Duration::from_secs(10), s.items.recv())
        .await
        .expect("timed out waiting for a feed item")
        .expect("feed ended")
}

/// Skips marks and returns the next link change.
async fn next_link(s: &mut ProviderSession) -> market_providers::Link {
    loop {
        match next(s).await {
            FeedItem::Link(l) => return l,
            FeedItem::Advance(_) => {}
            other => panic!("expected a link change, got {other:?}"),
        }
    }
}

async fn wait_up(s: &mut ProviderSession) -> market_providers::Link {
    loop {
        let l = next_link(s).await;
        if l.state == LinkState::Up {
            return l;
        }
    }
}

/// Skips marks and returns the next event.
async fn next_event(s: &mut ProviderSession) -> MarketEvent {
    loop {
        match next(s).await {
            FeedItem::Event(e) => return e,
            FeedItem::Advance(_) | FeedItem::Link(_) => {}
            other => panic!("expected an event, got {other:?}"),
        }
    }
}

fn clock(now: UnixNanos) -> ClockState {
    ClockState {
        mode: ClockMode::Replay,
        now,
        speed: Speed::Times(1),
        playing: false,
        day: Some(day()),
        start: None,
        end: None,
        finished: false,
        events: 0,
    }
}

/// A one-symbol simulator over an archive with one trade (the sim needs a day to serve).
fn small_sim() -> (tempfile::TempDir, Sim, watch::Sender<ClockState>) {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::new(ArchiveConfig {
        root: tmp.path().join("archive"),
        retention_days: 0,
        min_free_bytes: 0,
    });
    let mut w = archive.writer(day(), "SMPL", FsyncPolicy::Never).unwrap();
    w.append(&Trade::new("SMPL", at(9, 31, 0), Price::from_cents(300), 100, 1).into())
        .unwrap();
    archive.commit(day(), w.finalize().unwrap()).unwrap();
    let (tx, rx) = watch::channel(clock(at(10, 0, 0)));
    let sim = Sim::new(
        SimConfig::default(),
        archive,
        day(),
        vec!["SMPL".into()],
        true,
        rx,
    );
    (tmp, sim, tx)
}

fn trade(t: UnixNanos, cents: i64, size: u64, seq: u64, x: &str) -> Trade {
    Trade::new("SMPL", t, Price::from_cents(cents), size, seq)
        .with_exchange(x)
        .with_tape(Tape::C)
        .with_source(Source::Fixture)
        .with_conditions(["@"])
}

/// What the archive event becomes after a trip through the SIP stream: the source is the feed's,
/// and the client stamped a receive time. Everything else is unchanged.
fn as_live(e: &MarketEvent, got: &MarketEvent) -> MarketEvent {
    let mut e = e.clone();
    let r = match got {
        MarketEvent::Trade(t) => t.receive_ts,
        MarketEvent::Correction(c) => c.receive_ts,
        MarketEvent::Cancel(c) => c.receive_ts,
        MarketEvent::Status(s) => s.receive_ts,
        MarketEvent::Quote(q) => q.receive_ts,
    };
    assert!(r.is_some(), "receive time stamped");
    match &mut e {
        MarketEvent::Trade(t) => (t.source, t.receive_ts) = (Source::AlpacaSip, r),
        MarketEvent::Correction(c) => (c.source, c.receive_ts) = (Source::AlpacaSip, r),
        MarketEvent::Cancel(c) => (c.source, c.receive_ts) = (Source::AlpacaSip, r),
        MarketEvent::Status(s) => (s.source, s.receive_ts) = (Source::AlpacaSip, r),
        MarketEvent::Quote(q) => (q.source, q.receive_ts) = (Source::AlpacaSip, r),
    }
    e
}

#[tokio::test]
async fn client_authenticates_subscribes_normalizes_and_reconnects() {
    let (_tmp, sim, _clock) = small_sim();
    let upstream = serve(&sim).await;
    let px = proxy(upstream).await;
    let (feed, stats) = client(
        format!("ws://{}", px.addr),
        LiveSymbols::List(vec!["SMPL".into()]),
        sim_creds(),
        ReceiveTime::Wall,
    );
    let mut s = start_live(feed);
    assert_eq!(s.info.mode, ClockMode::Live);
    assert_eq!(s.info.symbols, vec!["SMPL".to_string()]);
    assert!(s.control.is_none());
    assert_eq!(next_link(&mut s).await.state, LinkState::Connecting);
    let up = wait_up(&mut s).await;
    let detail = up.detail.unwrap();
    assert!(
        detail.contains("trades=[SMPL]") && detail.contains("statuses=[SMPL]"),
        "{detail}"
    );

    // Every kind the client subscribes to, in order; the quote is not subscribed and never
    // arrives, and another symbol is filtered by the server.
    let events: Vec<MarketEvent> = vec![
        trade(at(10, 0, 1), 318, 100, 7, "V").into(),
        MarketEvent::Quote(market_events::Quote {
            symbol: "SMPL".into(),
            event_ts: at(10, 0, 2),
            receive_ts: None,
            bid_price: Price::from_cents(317),
            bid_size: 3,
            bid_exchange: "Q".into(),
            ask_price: Price::from_cents(319),
            ask_size: 5,
            ask_exchange: "V".into(),
            conditions: vec![],
            tape: Tape::C,
            source: Source::Fixture,
        }),
        Trade::new("OTHR", at(10, 0, 3), Price::from_cents(500), 1, 1).into(),
        trade(at(10, 1, 5), 319, 300, 9, "Z").into(),
        MarketEvent::Cancel(Cancel {
            symbol: "SMPL".into(),
            event_ts: at(10, 1, 20),
            receive_ts: None,
            source: Source::Fixture,
            exchange: "Z".into(),
            tape: Tape::C,
            trade_id: 9,
            price: Price::from_cents(319),
            size: 300,
            action: CancelAction::Cancel,
        }),
        MarketEvent::Correction(Correction {
            symbol: "SMPL".into(),
            event_ts: at(10, 1, 40),
            receive_ts: None,
            source: Source::Fixture,
            exchange: "K".into(),
            tape: Tape::C,
            original_id: 10,
            original_price: Price::from_cents(321),
            original_size: 200,
            original_conditions: vec!["@".into()],
            corrected_id: 11,
            corrected_price: Price::from_cents(322),
            corrected_size: 200,
            corrected_conditions: vec!["@".into()],
        }),
        MarketEvent::Status(Status {
            symbol: Some("SMPL".into()),
            event_ts: at(10, 2, 0),
            receive_ts: None,
            source: Source::Fixture,
            kind: StatusKind::Halt,
            code: "H".into(),
            reason: "LUDP".into(),
            tape: Tape::C,
        }),
    ];
    for e in &events {
        sim.ingest(&FeedItem::Event(e.clone()));
    }
    for want in [&events[0], &events[3], &events[4], &events[5], &events[6]] {
        let got = next_event(&mut s).await;
        assert_eq!(got, as_live(want, &got));
    }

    // The network drops: the client notices, backs off, re-authenticates and re-subscribes.
    px.cut.send(()).unwrap();
    let down = next_link(&mut s).await;
    assert_eq!(down.state, LinkState::Down, "{down:?}");
    assert!(down.detail.unwrap().contains("reconnecting in"));
    wait_up(&mut s).await;
    let resume = MarketEvent::Status(Status {
        symbol: Some("SMPL".into()),
        event_ts: at(10, 3, 0),
        receive_ts: None,
        source: Source::Fixture,
        kind: StatusKind::Resume,
        code: "T".into(),
        reason: String::new(),
        tape: Tape::C,
    });
    let after: MarketEvent = trade(at(10, 3, 1), 325, 100, 12, "V").into();
    sim.ingest(&FeedItem::Event(resume.clone()));
    sim.ingest(&FeedItem::Event(after.clone()));
    let got = next_event(&mut s).await;
    assert_eq!(got, as_live(&resume, &got));
    let got = next_event(&mut s).await;
    assert_eq!(got, as_live(&after, &got));

    let st = stats.snapshot();
    assert_eq!(st.connects, 2);
    assert_eq!(st.subscribed, 2);
    assert_eq!(st.events, 7);
    assert_eq!((st.dropped, st.malformed, st.errors), (0, 0, 0));
}

#[tokio::test]
async fn refused_credentials_are_reported_and_retried_at_the_slow_pace() {
    let (_tmp, sim, _clock) = small_sim();
    let upstream = serve(&sim).await;
    let (feed, stats) = client(
        format!("ws://{upstream}"),
        LiveSymbols::All,
        AlpacaCredentials {
            key_id: "wrong".into(),
            secret: "wrong".into(),
        },
        ReceiveTime::Wall,
    );
    let mut s = start_live(feed);
    assert!(
        s.info.symbols.is_empty(),
        "* is the whole market, not a list"
    );
    let mut downs = Vec::new();
    while downs.len() < 2 {
        let l = next_link(&mut s).await;
        assert_ne!(l.state, LinkState::Up);
        if l.state == LinkState::Down {
            downs.push(l.detail.unwrap());
        }
    }
    for d in &downs {
        assert!(d.contains("402") && d.contains("ALPACA_API_KEY"), "{d}");
        assert!(!d.contains("wrong"), "never echoes the credentials: {d}");
    }
    let st = stats.snapshot();
    assert!(
        st.connects >= 2 && st.errors >= 2 && st.subscribed == 0,
        "{st:?}"
    );
}

// --- parity ------------------------------------------------------------------

/// Feeds items into an engine and keeps the tape rows it produced (as in market-providers'
/// tests/parity.rs).
struct Consumer {
    engine: ChartEngine,
    tape: Vec<ChartUpdate>,
}

impl Consumer {
    fn new() -> Self {
        Consumer {
            engine: ChartEngine::default(),
            tape: Vec::new(),
        }
    }

    fn take(&mut self, item: &FeedItem) {
        match item {
            FeedItem::Reset(_) => *self = Consumer::new(),
            FeedItem::Event(e) => self.tape.extend(
                self.engine
                    .apply(e)
                    .into_iter()
                    .filter(|u| matches!(u, ChartUpdate::Tape(_))),
            ),
            FeedItem::Advance(t) => {
                self.engine.advance_clock(*t);
            }
            _ => {}
        }
    }
}

/// Whether the simulator's SIP stream carries this event: overnight prints go to BOATS, quotes
/// are not subscribed, and market-wide statuses have no symbol to subscribe to.
fn on_sip(e: &MarketEvent) -> bool {
    let overnight = classify(e.event_ts()).is_some_and(|s| s.kind == SessionKind::Overnight);
    !overnight && !matches!(e, MarketEvent::Quote(_)) && e.symbol().is_some()
}

/// Neutralizes what legitimately differs between the two paths (the feed's source label, and the
/// receive time the live client stamps), so the rest can be compared exactly.
fn identity(e: &MarketEvent) -> MarketEvent {
    let mut e = e.clone();
    match &mut e {
        MarketEvent::Trade(t) => (t.source, t.receive_ts) = (Source::Fixture, None),
        MarketEvent::Correction(c) => (c.source, c.receive_ts) = (Source::Fixture, None),
        MarketEvent::Cancel(c) => (c.source, c.receive_ts) = (Source::Fixture, None),
        MarketEvent::Status(s) => (s.source, s.receive_ts) = (Source::Fixture, None),
        MarketEvent::Quote(q) => (q.source, q.receive_ts) = (Source::Fixture, None),
    }
    e
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_prints_via_the_live_client_and_via_replay_give_identical_engine_output() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::new(ArchiveConfig {
        root: tmp.path().join("archive"),
        retention_days: 0,
        min_free_bytes: 0,
    });
    let syms: Vec<String> = ["SMPL", "FXLO", "FXMD"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // The fixture day, minus recorded receive times. Alpaca's wire carries none: a live client's
    // receive time is its own clock, so the prints the wire can deliver identically to both
    // paths are the ones without. (Late *arrival* is a property of when the frame comes, which
    // production stamps from the wall clock; tests/parity.rs in market-providers covers it with
    // recorded receive times.) Arrival order, duplicates, out-of-order prints, the halt, the
    // correction and the cancel all stay.
    for (i, sym) in syms.iter().enumerate() {
        let (seed, scale) = symbol_params(7, i, sym);
        let mut w = archive.writer(day(), sym, FsyncPolicy::Never).unwrap();
        for mut e in fixture_symbol(day(), sym, seed, scale).unwrap() {
            match &mut e {
                MarketEvent::Trade(t) => t.receive_ts = None,
                MarketEvent::Quote(q) => q.receive_ts = None,
                MarketEvent::Correction(c) => c.receive_ts = None,
                MarketEvent::Cancel(c) => c.receive_ts = None,
                MarketEvent::Status(s) => s.receive_ts = None,
            }
            w.append(&e).unwrap();
        }
        archive.commit(day(), w.finalize().unwrap()).unwrap();
    }
    let source: Arc<dyn EventSource> =
        Arc::new(ArchiveDaySource::new(archive.clone(), day()).unwrap());
    let end = day_bounds(day()).unwrap().1;

    // Replay at max speed drives both the reference engine and the simulator.
    let mut replay = Box::new(ReplayProvider::new(
        source,
        ReplayOptions {
            speed: Speed::Max,
            ..ReplayOptions::default()
        },
    ))
    .start()
    .unwrap();
    let sim = Sim::new(
        SimConfig::default(),
        archive,
        day(),
        syms.clone(),
        true,
        replay.clock.clone(),
    );
    let upstream = serve(&sim).await;

    // The live side: the real client over the simulator's SIP stream, whole market, with the
    // receive time set to the print's own time so the engine clock follows the prints.
    let (feed, stats) = client(
        format!("ws://{upstream}"),
        LiveSymbols::All,
        sim_creds(),
        ReceiveTime::EventTime,
    );
    let mut live = start_live(feed);
    wait_up(&mut live).await;
    let received = Arc::new(AtomicU64::new(0));
    let b = Arc::new(Mutex::new(Consumer::new()));
    let live_events = Arc::new(Mutex::new(Vec::<MarketEvent>::new()));
    {
        let (received, b, live_events) = (received.clone(), b.clone(), live_events.clone());
        tokio::spawn(async move {
            while let Some(item) = live.items.recv().await {
                if let FeedItem::Link(l) = &item {
                    assert_eq!(l.state, LinkState::Up, "the link must not drop: {l:?}");
                }
                b.lock().unwrap().take(&item);
                if let FeedItem::Event(e) = item {
                    live_events.lock().unwrap().push(e);
                    received.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
    }

    let mut a = Consumer::new();
    let mut sent_events = Vec::new();
    let mut rebuilding = false;
    while let Some(item) = replay.items.recv().await {
        // The simulator drops what a rebuild re-emits; the reference must see the same.
        match &item {
            FeedItem::Reset(_) => rebuilding = true,
            FeedItem::Clock(_) => rebuilding = false,
            _ => {}
        }
        let visible = match &item {
            FeedItem::Event(e) => on_sip(e) && !rebuilding,
            _ => true,
        };
        if visible {
            a.take(&item);
        }
        if let FeedItem::Event(e) = &item
            && visible
        {
            sent_events.push(e.clone());
        }
        sim.ingest(&item);
        // Keep the simulator's broadcast (and our channel) from overflowing: its 407 "slow
        // client" is correct behaviour, but not what this test is about.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while sent_events.len() as u64 > received.load(Ordering::SeqCst) + 500 {
            assert!(tokio::time::Instant::now() < deadline, "live side stalled");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        if matches!(&item, FeedItem::Clock(c) if c.finished) {
            break;
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while (sent_events.len() as u64) > received.load(Ordering::SeqCst) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "live side never caught up"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(sent_events.len() > 50_000, "{}", sent_events.len());

    // Event for event: what the client normalized is what the archive holds.
    let got = live_events.lock().unwrap().clone();
    assert_eq!(got.len(), sent_events.len());
    for (i, (l, r)) in got.iter().zip(&sent_events).enumerate() {
        assert_eq!(identity(l), identity(r), "event {i}");
        assert_eq!(l.event_ts(), r.event_ts());
    }

    let mut b = std::mem::replace(&mut *b.lock().unwrap(), Consumer::new());
    a.engine.advance_clock(end);
    b.engine.advance_clock(end);
    // Tape rows say how every print was counted; report the first difference, not 60k rows.
    if let Some(i) = (0..a.tape.len().max(b.tape.len())).find(|&i| a.tape.get(i) != b.tape.get(i)) {
        panic!(
            "tape row {i} differs:
replay {:?}
live   {:?}",
            a.tape.get(i),
            b.tape.get(i)
        );
    }
    for sym in &syms {
        for tf in Timeframe::ALL {
            assert_eq!(
                a.engine.snapshot(sym, tf, None),
                b.engine.snapshot(sym, tf, None),
                "{sym} {tf}"
            );
        }
        assert_eq!(a.engine.quality(sym), b.engine.quality(sym));
        for sess in a.engine.sessions(sym) {
            assert_eq!(
                a.engine.profile(sym, sess, None),
                b.engine.profile(sym, sess, None)
            );
        }
        // Non-vacuous: the cancel and correction paths went over the wire too.
        let q: Vec<_> = b.engine.quality(sym).into_iter().map(|(_, q)| q).collect();
        assert_eq!(q.iter().map(|q| q.cancels_applied).sum::<u64>(), 1, "{sym}");
        assert_eq!(
            q.iter().map(|q| q.corrections_applied).sum::<u64>(),
            1,
            "{sym}"
        );
    }
    let st = stats.snapshot();
    assert_eq!((st.connects, st.dropped, st.malformed), (1, 0, 0), "{st:?}");
    assert_eq!(st.events, sent_events.len() as u64);
}

#[tokio::test]
async fn a_lagging_consumer_costs_events_not_the_connection() {
    let (_tmp, sim, _clock) = small_sim();
    let upstream = serve(&sim).await;
    let mut c = AlpacaStreamConfig::new(
        format!("ws://{upstream}"),
        StreamFeed::Sip,
        LiveSymbols::All,
        sim_creds(),
    );
    c.channel = 16;
    c.lag_grace = Duration::from_millis(100);
    let mut feed = AlpacaStream::new(c);
    let stats = feed.stats();
    let mut link = market_providers::LiveFeed::link(&mut feed).unwrap();
    let mut rx = market_providers::LiveFeed::connect(Box::new(feed)).unwrap();
    let until = |link: &mut watch::Receiver<market_providers::Link>, f: fn(&str) -> bool| {
        let mut link = link.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    {
                        let l = link.borrow_and_update();
                        if l.state == LinkState::Up && l.detail.as_deref().is_some_and(f) {
                            return;
                        }
                    }
                    link.changed().await.unwrap();
                }
            })
            .await
            .expect("link never reached the expected state")
        }
    };
    until(&mut link, |d| d.contains("subscribed")).await;

    // Nobody reads: 16 fit, the 17th waits out the grace, the rest are shed without waiting.
    for seq in 1..=200 {
        sim.ingest(&FeedItem::Event(
            trade(at(10, 0, 1), 318, 100, seq, "V").into(),
        ));
    }
    until(&mut link, |d| d.contains("lagging")).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while stats.snapshot().events < 200 {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(stats.snapshot().dropped, 184);
    for want in 1..=16 {
        let Some(MarketEvent::Trade(t)) = rx.recv().await else {
            panic!("expected a trade")
        };
        assert_eq!(t.source_seq, want, "the oldest events are the ones kept");
    }
    // The consumer is back: the next event goes through and the gap is reported.
    sim.ingest(&FeedItem::Event(
        trade(at(10, 0, 2), 318, 100, 201, "V").into(),
    ));
    let Some(MarketEvent::Trade(t)) = rx.recv().await else {
        panic!("expected a trade")
    };
    assert_eq!(t.source_seq, 201);
    until(&mut link, |d| d.contains("184 events were dropped")).await;
    let st = stats.snapshot();
    assert_eq!((st.connects, st.subscribed, st.errors), (1, 1, 0), "{st:?}");
}

/// Connects a SIP client to `sim` with `tune` applied and waits until it is subscribed.
async fn flood_client(
    sim: &Sim,
    tune: impl FnOnce(&mut AlpacaStreamConfig),
) -> (
    tokio::sync::mpsc::Receiver<MarketEvent>,
    Arc<StreamStats>,
    watch::Receiver<market_providers::Link>,
) {
    let upstream = serve(sim).await;
    let mut c = AlpacaStreamConfig::new(
        format!("ws://{upstream}"),
        StreamFeed::Sip,
        LiveSymbols::All,
        sim_creds(),
    );
    c.backoff = fast_backoff();
    c.channel = 16;
    tune(&mut c);
    let mut feed = AlpacaStream::new(c);
    let stats = feed.stats();
    let mut link = market_providers::LiveFeed::link(&mut feed).unwrap();
    let rx = market_providers::LiveFeed::connect(Box::new(feed)).unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            {
                let l = link.borrow_and_update();
                if l.state == LinkState::Up
                    && l.detail
                        .as_deref()
                        .is_some_and(|d| d.contains("subscribed"))
                {
                    return;
                }
            }
            link.changed().await.unwrap();
        }
    })
    .await
    .expect("subscribed");
    (rx, stats, link)
}

/// `n` trades into the simulator's stream as fast as it takes them, from a task of its own.
fn flood(sim: &Sim, n: u64) -> tokio::task::JoinHandle<()> {
    let sim = sim.clone();
    tokio::spawn(async move {
        for seq in 1..=n {
            sim.ingest(&FeedItem::Event(
                trade(at(15, 59, 0), 318, 100, seq, "V").into(),
            ));
            if seq % 100 == 0 {
                tokio::task::yield_now().await;
            }
        }
    })
}

/// Everything the consumer gets until the stream has been quiet for half a second.
async fn drain(rx: &mut tokio::sync::mpsc::Receiver<MarketEvent>) -> u64 {
    let mut got = 0;
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
        got += 1;
    }
    got
}

/// The closing rush of 2026-11-25 (eight `407 slow client` drops in nine minutes) in small: the
/// stream floods while the consumer stops taking events for longer than its grace. The reader
/// must keep reading the socket all along: the simulator, like Alpaca, drops a client whose
/// connection backs up (407), and that must not happen. What the consumer could not take is
/// shed and counted, not waited for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_with_a_stalled_consumer_never_makes_a_slow_client() {
    let (_tmp, sim, _clock) = small_sim();
    let (mut rx, stats, _link) = flood_client(&sim, |_| {}).await;
    let n = 100_000;
    let producer = flood(&sim, n);
    // The consumer is stuck (a long core-lock hold) for longer than the 2 s grace.
    tokio::time::sleep(Duration::from_secs(3)).await;
    producer.await.unwrap();
    let got = drain(&mut rx).await;
    let st = stats.snapshot();
    assert_eq!(
        (st.connects, st.errors),
        (1, 0),
        "no slow-client drop, no reconnect: {st:?}"
    );
    assert_eq!(st.events, n, "every event was read off the socket: {st:?}");
    assert_eq!(got + st.dropped, n, "each one delivered or counted: {st:?}");
    assert!(st.dropped > 0, "the stall outlasted the grace: {st:?}");
}

/// The reader's queue itself full: the reader still never stops reading. It drops frames,
/// counts them (and the events they carried), says so on the link, and recovers when the parser
/// catches up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_reader_queue_drops_frames_and_keeps_reading() {
    let (_tmp, sim, _clock) = small_sim();
    let (mut rx, stats, mut link) = flood_client(&sim, |c| {
        c.reader_queue = 16;
        c.lag_grace = Duration::from_secs(2);
    })
    .await;
    let n = 100_000;
    let producer = flood(&sim, n);
    let mut saw_full = false;
    let watch_full = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if link.changed().await.is_err() {
                return false;
            }
            if link
                .borrow_and_update()
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("reader queue full"))
            {
                return true;
            }
        }
    });
    if let Ok(true) = watch_full.await {
        saw_full = true;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    producer.await.unwrap();
    let mut got = drain(&mut rx).await;
    let st = stats.snapshot();
    assert_eq!((st.connects, st.errors), (1, 0), "{st:?}");
    assert!(saw_full, "the link named the gap: {st:?}");
    assert!(st.queue_dropped_frames > 0, "{st:?}");
    assert!(st.queue_peak_bytes > 0, "{st:?}");
    assert_eq!((st.queue_frames, st.queue_bytes), (0, 0), "drained: {st:?}");
    // Every event was either parsed (and then delivered or shed) or dropped with its frame.
    assert_eq!(got + st.dropped, n, "{st:?}");
    assert!(st.events < n, "some never reached the parser: {st:?}");

    // The parser is caught up: the next frame is queued and delivered again.
    sim.ingest(&FeedItem::Event(
        trade(at(15, 59, 1), 318, 100, n + 1, "V").into(),
    ));
    got += drain(&mut rx).await;
    assert_eq!(got + stats.snapshot().dropped, n + 1);
    assert_eq!(stats.snapshot().connects, 1);
}

/// The status lane (`alpaca_stream::client`, "Status lane"; 2026-11-27: DCX's halt waited 35 s
/// behind the open's prints). A halt sent behind a flood while the consumer is stalled: the lane
/// has it at once, the ordered stream only once the consumer has taken every print before it,
/// and both copies are the same status.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_halt_behind_a_flood_reaches_the_status_lane_at_once() {
    const STALL: Duration = Duration::from_secs(2);
    let (_tmp, sim, _clock) = small_sim();
    let upstream = serve(&sim).await;
    let mut c = AlpacaStreamConfig::new(
        format!("ws://{upstream}"),
        StreamFeed::Sip,
        LiveSymbols::All,
        sim_creds(),
    );
    c.backoff = fast_backoff();
    c.channel = 16;
    // Nothing shed: the ordered copy must come, late.
    c.lag_grace = Duration::from_secs(60);
    let mut feed = AlpacaStream::new(c);
    let mut link = market_providers::LiveFeed::link(&mut feed).unwrap();
    let mut lane = market_providers::LiveFeed::status_lane(&mut feed).expect("a lane");
    let mut rx = market_providers::LiveFeed::connect(Box::new(feed)).unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if link
                .borrow_and_update()
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("subscribed"))
            {
                return;
            }
            link.changed().await.unwrap();
        }
    })
    .await
    .expect("subscribed");
    let n = 50_000;
    flood(&sim, n).await.unwrap();
    let halt = MarketEvent::Status(Status {
        symbol: Some("SMPL".into()),
        event_ts: at(15, 59, 1),
        receive_ts: None,
        source: Source::Fixture,
        kind: StatusKind::Halt,
        code: "H".into(),
        reason: "LUDP".into(),
        tape: Tape::C,
    });
    sim.ingest(&FeedItem::Event(halt));
    let sent = std::time::Instant::now();
    // The consumer is stuck; the lane is not.
    let first = tokio::time::timeout(Duration::from_secs(5), lane.recv())
        .await
        .expect("the lane has the halt")
        .unwrap();
    let lane_ms = sent.elapsed().as_secs_f64() * 1e3;
    let MarketEvent::Status(s) = &first else {
        panic!("only statuses on the lane: {first:?}")
    };
    assert_eq!(s.kind, StatusKind::Halt);
    assert!(s.receive_ts.is_some(), "stamped like the ordered copy");
    tokio::time::sleep(STALL.saturating_sub(sent.elapsed())).await;
    let mut prints = 0u64;
    let ordered = loop {
        match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
            Ok(Some(MarketEvent::Status(s))) => break s,
            Ok(Some(_)) => prints += 1,
            other => panic!("the ordered halt never came: {other:?}"),
        }
    };
    let ordered_ms = sent.elapsed().as_secs_f64() * 1e3;
    println!(
        "halt behind {prints} prints, consumer stalled {} ms: status lane {lane_ms:.1} ms, ordered stream {ordered_ms:.1} ms",
        STALL.as_millis()
    );
    assert_eq!(prints, n, "the ordered copy is behind every print");
    assert_eq!(MarketEvent::Status(ordered), first, "the same status twice");
    assert!(lane_ms < 250.0, "lane {lane_ms:.1} ms");
    assert!(lane.try_recv().is_err(), "statuses only, once each");
}

/// A live provider recording into `root`, over a SIP client to `sim` with `tune` applied, waited
/// on until it is subscribed. The session's items are the market's ingest.
async fn recorded_session(
    sim: &Sim,
    root: &std::path::Path,
    channel: usize,
    tune: impl FnOnce(&mut AlpacaStreamConfig),
) -> (ProviderSession, Arc<StreamStats>) {
    let upstream = serve(sim).await;
    let mut c = AlpacaStreamConfig::new(
        format!("ws://{upstream}"),
        StreamFeed::Sip,
        LiveSymbols::All,
        sim_creds(),
    );
    c.backoff = fast_backoff();
    c.channel = channel;
    tune(&mut c);
    let feed = AlpacaStream::new(c);
    let stats = feed.stats();
    let mut session = Box::new(LiveProvider::with_feed(
        Box::new(feed),
        LiveOptions {
            idle_tick: None,
            channel,
            record: Some(market_providers::RecorderConfig::new(ArchiveConfig {
                root: root.to_path_buf(),
                retention_days: 0,
                min_free_bytes: 0,
            })),
            ..LiveOptions::default()
        },
    ))
    .start()
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let FeedItem::Link(l) = next(&mut session).await
                && l.state == LinkState::Up
                && l.detail
                    .as_deref()
                    .is_some_and(|d| d.contains("subscribed"))
            {
                return;
            }
        }
    })
    .await
    .expect("subscribed");
    (session, stats)
}

fn recording(root: &std::path::Path) -> Archive {
    Archive::new(ArchiveConfig {
        root: root.to_path_buf(),
        retention_days: 0,
        min_free_bytes: 0,
    })
}

/// Every trade of the recording under `root` (one trading date of wall time), in file order.
fn recorded_trades(root: &std::path::Path) -> Vec<Trade> {
    let a = recording(root);
    let days = a.live_days().unwrap();
    assert_eq!(days.len(), 1, "one trading date of wall time: {days:?}");
    a.live_reader(days[0], "SMPL", None)
        .unwrap()
        .map(|r| match r.unwrap().event {
            MarketEvent::Trade(t) => t,
            other => panic!("only trades were sent: {other:?}"),
        })
        .collect()
}

/// B2 (2026-12-01): the closing rush overflowed the reader's queue behind a slow ingest, and
/// the recorder, which sat behind that queue, lost the same 1.9M events. Now the stream records
/// each frame as it reads it. Here the reader's queue is tiny and the ingest stalls through a
/// 50,000-trade burst: the live market loses most of it, the recording loses nothing, and what
/// the market did get carries exactly the receive times the recording has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closing_burst_the_ingest_drops_is_still_recorded_in_full() {
    let (tmp, sim, _clock) = small_sim();
    let root = tmp.path().join("recording");
    let (mut session, stats) = recorded_session(&sim, &root, 16, |c| {
        c.reader_queue = 16;
    })
    .await;
    let n = 50_000;
    let producer = flood(&sim, n);
    // The ingest is stuck past the grace while the burst arrives.
    tokio::time::sleep(Duration::from_secs(3)).await;
    producer.await.unwrap();
    let mut delivered = std::collections::HashMap::new();
    while let Ok(Some(item)) =
        tokio::time::timeout(Duration::from_millis(500), session.items.recv()).await
    {
        if let FeedItem::Event(MarketEvent::Trade(t)) = item {
            delivered.insert(t.source_seq, t.receive_ts);
        }
    }
    let st = stats.snapshot();
    assert_eq!((st.connects, st.errors), (1, 0), "{st:?}");
    assert!(
        st.dropped > 0,
        "the live market lost part of the burst: {st:?}"
    );
    assert_eq!(delivered.len() as u64 + st.dropped, n, "{st:?}");
    assert_eq!((st.record_dropped, st.recorded), (0, n), "{st:?}");
    let rec = session.recorder.take().unwrap();
    assert!(rec.close(Duration::from_secs(30)));
    assert_eq!(rec.dropped(), 0);
    let got = recorded_trades(&root);
    assert_eq!(got.len() as u64, n, "every trade of the burst is recorded");
    let seqs: Vec<u64> = got.iter().map(|t| t.source_seq).collect();
    assert_eq!(seqs, (1..=n).collect::<Vec<_>>(), "in read order");
    let mut last = 0;
    for t in &got {
        let r = t.receive_ts.expect("stamped").0;
        assert!(r >= last, "delivery times are monotone");
        last = r;
        if let Some(d) = delivered.get(&t.source_seq) {
            assert_eq!(*d, t.receive_ts, "the market and the recording agree");
        }
    }
    // The coverage names no recording gap: the drops were the live market's only.
    let a = recording(&root);
    let day = a.coverage_days().unwrap()[0];
    let log = a.read_coverage(day).unwrap().unwrap();
    assert!(
        !log.records
            .iter()
            .any(|r| matches!(r.event, market_archive::CoverageEvent::Drop { .. })),
        "no drop records"
    );
}

/// An ingest that applies `per_sec` events a second (the VPS managed ~25k on 2026-12-01), on a
/// thread of its own as the market's is. Returns the events it applied and the worst lag it saw
/// between an event's read time and its apply.
fn paced_ingest(
    mut items: tokio::sync::mpsc::Receiver<FeedItem>,
    per_sec: u64,
    want: u64,
) -> std::thread::JoinHandle<(u64, Duration)> {
    std::thread::spawn(move || {
        let cost = Duration::from_nanos(1_000_000_000 / per_sec);
        let (mut got, mut worst) = (0u64, Duration::ZERO);
        let mut idle_since = std::time::Instant::now();
        while got < want {
            let item = match items.try_recv() {
                Ok(i) => i,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                    if idle_since.elapsed() > Duration::from_secs(20) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(_) => break,
            };
            idle_since = std::time::Instant::now();
            if let FeedItem::Event(MarketEvent::Trade(t)) = item {
                // The apply's cost, as a busy wait: a sleep this short is not precise.
                let until = std::time::Instant::now() + cost;
                while std::time::Instant::now() < until {
                    std::hint::spin_loop();
                }
                got += 1;
                let now = chrono::Utc::now().timestamp_nanos_opt().unwrap();
                let lag = now - t.receive_ts.unwrap().0;
                worst = worst.max(Duration::from_nanos(lag.max(0) as u64));
            }
        }
        (got, worst)
    })
}

/// Runs `n` trades from the simulator, as fast as it sends them, into a recorded live session
/// whose ingest applies `per_sec` a second, behind channels of `channel` events (so the backlog
/// lands in the reader's queue, as at the close) and a reader queue of `queue_bytes`.
async fn burst_run(n: u64, per_sec: u64, channel: usize, queue_bytes: usize) -> BurstResult {
    let (tmp, sim, _clock) = small_sim();
    let root = tmp.path().join("recording");
    let (mut session, stats) = recorded_session(&sim, &root, channel, |c| {
        c.reader_queue_bytes = queue_bytes;
    })
    .await;
    let (tx, rx) = tokio::sync::mpsc::channel(channel.max(16));
    let mut items = std::mem::replace(&mut session.items, tokio::sync::mpsc::channel(1).1);
    tokio::spawn(async move {
        while let Some(i) = items.recv().await {
            if tx.send(i).await.is_err() {
                return;
            }
        }
    });
    let ingest = paced_ingest(rx, per_sec, n);
    let sent = std::time::Instant::now();
    flood(&sim, n).await.unwrap();
    let send_s = sent.elapsed().as_secs_f64();
    let (applied, worst) = tokio::task::spawn_blocking(move || ingest.join().unwrap())
        .await
        .unwrap();
    let st = stats.snapshot();
    let rec = session.recorder.take().unwrap();
    assert!(rec.close(Duration::from_secs(60)));
    let recorded = recorded_trades(&root).len() as u64;
    let r = BurstResult {
        send_s,
        applied,
        worst,
        recorded,
        st,
    };
    eprintln!(
        "burst: {n} trades sent in {:.2} s ({:.0}/s) into a {per_sec}/s ingest, queue {} MiB: \
         applied {}, dropped live {}, recorded {}, worst lag {:.2} s, \
         reader queue peak {} B, tap peak {} B, tap waits timed out {}",
        r.send_s,
        n as f64 / r.send_s,
        queue_bytes >> 20,
        r.applied,
        r.st.dropped,
        r.recorded,
        r.worst.as_secs_f64(),
        r.st.queue_peak_bytes,
        r.st.record_peak_bytes,
        r.st.record_wait_timeouts,
    );
    r
}

struct BurstResult {
    send_s: f64,
    applied: u64,
    worst: Duration,
    recorded: u64,
    st: market_providers::alpaca_stream::StatsSnapshot,
}

/// The reader's queue holds a burst faster than the ingest instead of dropping it: 40,000
/// trades as fast as the simulator sends them (debug build: ~15-20k/s) against a 5k/s ingest,
/// behind 1,024-event channels so the backlog sits in the reader's queue. Nothing is lost, live
/// or recorded; the lag is the backlog's drain time, not a gap.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_burst_faster_than_the_ingest_is_delayed_not_dropped() {
    let n = 40_000;
    let r = burst_run(
        n,
        5_000,
        1024,
        market_providers::alpaca_stream::client::READER_QUEUE_BYTES,
    )
    .await;
    assert_eq!((r.st.connects, r.st.errors), (1, 0), "{:?}", r.st);
    assert_eq!(
        (r.st.dropped, r.st.queue_dropped_frames),
        (0, 0),
        "{:?}",
        r.st
    );
    assert_eq!(r.applied, n, "the ingest applied every trade");
    assert_eq!((r.st.record_dropped, r.st.recorded, r.recorded), (0, n, n));
    assert!(
        r.st.queue_peak_bytes > 0,
        "the backlog was in the reader's queue"
    );
    // Delayed by the backlog (n at 5k/s is 8 s), never by more than draining it takes.
    assert!(
        r.worst > Duration::from_secs(1),
        "a real backlog: {:?}",
        r.worst
    );
    assert!(r.worst < Duration::from_secs(12), "worst lag {:?}", r.worst);
}

/// Manual: the closing rush at scale, in release. `BURST_N` trades (default 3,000,000, about
/// 12-01's last minute) against a `BURST_RATE` (default 25,000)/s ingest behind the production
/// channels, with the reader queue at `BURST_QUEUE_MB` (default: the production default).
///
/// ```text
/// BURST_QUEUE_MB=128 cargo test -p provider-sim --release --test live_client closing_rush_bench -- --ignored --nocapture
/// ```
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual burst bench; see the doc comment"]
async fn closing_rush_bench() {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let n = env("BURST_N", 3_000_000);
    let rate = env("BURST_RATE", 25_000);
    let queue = env(
        "BURST_QUEUE_MB",
        (market_providers::alpaca_stream::client::READER_QUEUE_BYTES >> 20) as u64,
    ) as usize;
    let r = burst_run(n, rate, LiveOptions::default().channel, queue << 20).await;
    assert_eq!(r.recorded, n, "the recording is complete either way");
}

/// A recorded live session with the quote recording on (`alpaca_stream::quotes`): trades into
/// `root`, quotes into `qroot`, the set republished every 50 ms.
async fn quote_session(
    sim: &Sim,
    root: &std::path::Path,
    qroot: &std::path::Path,
) -> (
    ProviderSession,
    Arc<market_providers::alpaca_stream::QuoteStats>,
) {
    let upstream = serve(sim).await;
    let mut c = AlpacaStreamConfig::new(
        format!("ws://{upstream}"),
        StreamFeed::Sip,
        LiveSymbols::All,
        sim_creds(),
    );
    c.backoff = fast_backoff();
    let mut q = market_providers::alpaca_stream::QuoteRecording::new(
        Price::from_cents(10),
        Price::from_cents(2500),
    );
    q.update_every = Duration::from_millis(50);
    c.quotes = Some(q);
    let feed = AlpacaStream::new(c);
    let qstats = feed.quote_stats();
    let arch = |r: &std::path::Path| ArchiveConfig {
        root: r.to_path_buf(),
        retention_days: 0,
        min_free_bytes: 0,
    };
    let mut session = Box::new(LiveProvider::with_feed(
        Box::new(feed),
        LiveOptions {
            idle_tick: None,
            record: Some(market_providers::RecorderConfig::new(arch(root))),
            quotes_record: Some(market_providers::RecorderConfig::new(arch(qroot))),
            ..LiveOptions::default()
        },
    ))
    .start()
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let FeedItem::Link(l) = next(&mut session).await
                && l.state == LinkState::Up
                && l.detail
                    .as_deref()
                    .is_some_and(|d| d.contains("subscribed"))
            {
                return;
            }
        }
    })
    .await
    .expect("subscribed");
    (session, qstats)
}

fn sim_quote(sym: &str, t: UnixNanos, bid_cents: i64) -> MarketEvent {
    MarketEvent::Quote(market_events::Quote {
        symbol: sym.into(),
        event_ts: t,
        receive_ts: None,
        bid_price: Price::from_cents(bid_cents),
        bid_size: 3,
        bid_exchange: "Q".into(),
        ask_price: Price::from_cents(bid_cents + 1),
        ask_size: 5,
        ask_exchange: "V".into(),
        conditions: vec!["R".into()],
        tape: Tape::C,
        source: Source::Fixture,
    })
}

fn sim_trade(sym: &str, t: UnixNanos, cents: i64, seq: u64) -> MarketEvent {
    Trade::new(sym, t, Price::from_cents(cents), 100, seq)
        .with_exchange("V")
        .with_tape(Tape::C)
        .with_source(Source::Fixture)
        .with_conditions(["@"])
        .into()
}

/// Waits until `cond` holds (polling), or fails naming `what`.
async fn until(what: &str, mut cond: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !cond() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

/// The quote recording end to end (AI panel P0, 2026-12-10): the set follows the in-band prints
/// (subscribe on the first, unsubscribe once idle), quotes land in their own archive root and
/// nowhere else, and the market's ingest never receives one, quote-only frame or mixed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quotes_are_recorded_for_in_band_symbols_only_and_never_reach_the_market() {
    let (tmp, sim, _clock) = small_sim();
    let (root, qroot) = (tmp.path().join("recording"), tmp.path().join("quotes"));
    let (mut session, q) = quote_session(&sim, &root, &qroot).await;
    let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
    // SMPL trades in the band, BIGC above it: only SMPL is subscribed.
    sim.ingest(&FeedItem::Event(sim_trade("SMPL", at(10, 0, 0), 300, 1)));
    sim.ingest(&FeedItem::Event(sim_trade("BIGC", at(10, 0, 0), 30_000, 2)));
    until("SMPL subscribed", || g(&q.subscribed) == 1).await;
    // Quotes: three of SMPL (one in a frame with a trade), two of BIGC (not subscribed, so the
    // provider never sends them).
    sim.ingest(&FeedItem::Event(sim_quote("SMPL", at(10, 0, 1), 300)));
    sim.ingest(&FeedItem::Event(sim_quote("BIGC", at(10, 0, 1), 30_000)));
    sim.ingest(&FeedItem::Event(sim_quote("SMPL", at(10, 0, 2), 301)));
    sim.ingest(&FeedItem::Event(sim_trade("SMPL", at(10, 0, 3), 302, 3)));
    sim.ingest(&FeedItem::Event(sim_quote("SMPL", at(10, 0, 3), 302)));
    sim.ingest(&FeedItem::Event(sim_quote("BIGC", at(10, 0, 3), 30_001)));
    until("SMPL's quotes recorded", || g(&q.recorded) == 3).await;
    // Eleven minutes of market time later NEWS trades and SMPL has gone idle: the set swaps.
    sim.ingest(&FeedItem::Event(sim_trade("NEWS", at(10, 11, 4), 150, 4)));
    // Four confirmations: the trades, SMPL in, SMPL out, NEWS in. Not `actions`: that counts what
    // was sent, and a quote put in before the provider applied it is (rightly) never delivered,
    // which failed this test on a slow CI machine (2026-12-25).
    until("the set swapped", || {
        g(&q.confirmed) >= 4 && g(&q.subscribed) == 1
    })
    .await;
    sim.ingest(&FeedItem::Event(sim_quote("SMPL", at(10, 11, 5), 303)));
    sim.ingest(&FeedItem::Event(sim_quote("NEWS", at(10, 11, 5), 150)));
    until("NEWS's quote recorded", || g(&q.recorded) == 4).await;
    assert_eq!((g(&q.dropped), g(&q.malformed)), (0, 0));
    assert!(!q.disabled.load(Ordering::Relaxed));
    // The market saw four trades and no quote.
    let mut trades = 0;
    while let Ok(Some(item)) =
        tokio::time::timeout(Duration::from_millis(300), session.items.recv()).await
    {
        match item {
            FeedItem::Event(MarketEvent::Quote(x)) => panic!("a quote reached the market: {x:?}"),
            FeedItem::Event(MarketEvent::Trade(_)) => trades += 1,
            _ => {}
        }
    }
    assert_eq!(trades, 4);
    assert!(
        session
            .recorder
            .take()
            .unwrap()
            .close(Duration::from_secs(30))
    );
    assert!(
        session
            .quote_recorder
            .take()
            .unwrap()
            .close(Duration::from_secs(30))
    );
    // The trade recording holds no quote; the quote recording holds exactly the subscribed ones.
    let events = |r: &std::path::Path, sym: &str| -> Vec<MarketEvent> {
        let a = recording(r);
        let day = a.live_days().unwrap()[0];
        match a.live_reader(day, sym, None) {
            Ok(rd) => rd.map(|r| r.unwrap().event).collect(),
            Err(_) => Vec::new(),
        }
    };
    for sym in ["SMPL", "BIGC", "NEWS"] {
        assert!(
            events(&root, sym)
                .iter()
                .all(|e| matches!(e, MarketEvent::Trade(_))),
            "{sym}: trades only in the trade recording"
        );
    }
    let smpl: Vec<i64> = events(&qroot, "SMPL")
        .into_iter()
        .map(|e| match e {
            MarketEvent::Quote(x) => {
                assert!(x.receive_ts.is_some(), "stamped");
                x.bid_price.micros() / 10_000
            }
            other => panic!("quotes only: {other:?}"),
        })
        .collect();
    assert_eq!(
        smpl,
        vec![300, 301, 302],
        "SMPL's quotes while subscribed, in order"
    );
    assert_eq!(events(&qroot, "NEWS").len(), 1);
    assert!(events(&qroot, "BIGC").is_empty(), "never subscribed");
}
