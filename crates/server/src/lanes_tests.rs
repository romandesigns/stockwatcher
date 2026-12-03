//! The ingest lanes' determinism check (`crate::lanes`, docs/perf/multicore-ingest.md): the same
//! synthetic session through a single-threaded market and a laned one must produce the same
//! outputs, item for item. The recorded-day version of this check is the ingest bench's digest
//! (`BENCH_DIGEST`, tools/latency/compare-digests.py); this one is small enough for every run.
//!
//! The session has what each path of the lanes needs: prints across the band on forty symbols
//! (board and context lanes), three +20 % legs in one second (Runners notices), quotes (the
//! ingest-only path), a halt and its resumption, and a correction and a cancel (statuses and
//! revisions take the single-threaded path with the lanes held), each second closed the way
//! the live market closes it: a clock mark, the provider clock, then every background pass.

use super::*;
use market_events::{Cancel, Correction, Quote, Status, StatusKind, Trade};

const SEC: i64 = 1_000_000_000;

/// Keys that carry wall time or the process's identity, not market state.
const WALL_KEYS: [&str; 4] = ["boot", "observed_at", "runEpoch", "emitted_at"];

fn strip(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for k in WALL_KEYS {
                m.remove(k);
            }
            m.values_mut().for_each(strip);
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

fn norm(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(mut v) => {
            strip(&mut v);
            v.to_string()
        }
        Err(_) => text.to_string(),
    }
}

fn frame_text(k: &OutKind) -> String {
    match k {
        OutKind::Chart { json, .. }
        | OutKind::Indicator { json, .. }
        | OutKind::Levels { json, .. }
        | OutKind::Zones { json, .. } => json.clone(),
        OutKind::Resync => "resync".into(),
        OutKind::Clock(f)
        | OutKind::Paper(f)
        | OutKind::Quotes(f)
        | OutKind::Loaded(f)
        | OutKind::Pressure(f)
        | OutKind::Ross(f)
        | OutKind::Rocket(f)
        | OutKind::RunnersEvent(f)
        | OutKind::Practice(f)
        | OutKind::Favorites(f)
        | OutKind::Movers(f)
        | OutKind::Symbols(f)
        | OutKind::Hod(f)
        | OutKind::Pending(f)
        | OutKind::Prewatch(f) => f.clone(),
        OutKind::MoversSession { kind, frame } => format!("{kind:?} {frame}"),
        OutKind::Detection { frame, .. } => frame.clone(),
    }
}

/// A small deterministic generator (no `rand` in the server's dependencies).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn session() -> Vec<(i64, MarketEvent)> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
    let t0 = market_events::session::et(day, 9, 58, 0, 0).unwrap().0;
    let syms: Vec<String> = (0..40).map(|i| format!("L{i:02}")).collect();
    let mut price: Vec<f64> = (0..40).map(|i| 1.0 + (i as f64) * 0.45).collect();
    let mut rng = Lcg(7);
    let mut id = 0u64;
    let mut out: Vec<(i64, MarketEvent)> = Vec::new();
    let mut trade = |out: &mut Vec<(i64, MarketEvent)>, s: &str, ts: i64, p: f64, size: u64| {
        id += 1;
        let mut t = Trade::new(
            s,
            UnixNanos(ts),
            Price::from_micros((p * 1e6).round() as i64),
            size,
            id,
        );
        t.receive_ts = Some(UnixNanos(ts + 2_000_000));
        t.exchange = if id.is_multiple_of(5) {
            "D".into()
        } else {
            "V".into()
        };
        out.push((ts, MarketEvent::Trade(t)));
        id
    };
    // Four minutes around the open, ~25 prints a second.
    let mut corrected = None;
    for sec in 0..240i64 {
        for k in 0..25i64 {
            let i = (rng.next() % 40) as usize;
            let drift = ((rng.next() % 2001) as f64 - 1000.0) / 1e6;
            price[i] = (price[i] * (1.0 + drift)).max(0.5);
            let ts = t0 + sec * SEC + k * (SEC / 25) + (rng.next() % 1000) as i64;
            let size = 100 * (1 + rng.next() % 20);
            let id = trade(&mut out, &syms[i], ts, price[i], size);
            if sec == 150 && k == 3 {
                corrected = Some((syms[i].clone(), ts, price[i], size, id));
            }
            if k % 7 == 0 {
                let p = Price::from_micros((price[i] * 1e6).round() as i64);
                out.push((
                    ts + 1,
                    MarketEvent::Quote(Quote {
                        symbol: syms[i].clone(),
                        event_ts: UnixNanos(ts + 1),
                        receive_ts: Some(UnixNanos(ts + 1_000_001)),
                        bid_price: p,
                        bid_size: 100,
                        bid_exchange: "V".into(),
                        ask_price: Price::from_micros(p.micros() + 10_000),
                        ask_size: 200,
                        ask_exchange: "V".into(),
                        conditions: Vec::new(),
                        tape: Default::default(),
                        source: market_events::Source::AlpacaSip,
                    }),
                ));
            }
        }
        // Three fast legs: +20 % in one second on a dozen prints (the Runners fast arm).
        if [130, 170, 200].contains(&sec) {
            let i = (sec as usize / 10) % 40;
            for j in 0..14 {
                price[i] *= 1.015;
                let ts = t0 + sec * SEC + 400_000_000 + j * 20_000_000;
                trade(&mut out, &syms[i], ts, price[i], 5_000);
            }
        }
    }
    // A halt and its resumption on the first leg's symbol, after the leg.
    let halted = syms[13].clone();
    for (sec, kind, code) in [(140, StatusKind::Halt, "H"), (180, StatusKind::Resume, "T")] {
        let ts = t0 + sec * SEC + 500_000_000;
        out.push((
            ts,
            MarketEvent::Status(Status {
                symbol: Some(halted.clone()),
                event_ts: UnixNanos(ts),
                receive_ts: Some(UnixNanos(ts + 1_000_000)),
                source: market_events::Source::AlpacaSip,
                kind,
                code: code.into(),
                reason: "LUDP".into(),
                tape: Default::default(),
            }),
        ));
    }
    // A correction and a cancel of real prints (the single path, with the lanes held).
    if let Some((s, ts, p, size, id)) = corrected {
        let at = ts + 30 * SEC;
        let price = Price::from_micros((p * 1e6).round() as i64);
        let fixed = Price::from_micros((p * 1.01 * 1e6).round() as i64);
        out.push((
            at,
            MarketEvent::Correction(Correction {
                symbol: s.clone(),
                event_ts: UnixNanos(at),
                receive_ts: Some(UnixNanos(at + 1_000_000)),
                source: market_events::Source::AlpacaSip,
                exchange: "V".into(),
                tape: Default::default(),
                original_id: id,
                original_price: price,
                original_size: size,
                original_conditions: Vec::new(),
                corrected_id: id + 1_000_000,
                corrected_price: fixed,
                corrected_size: size,
                corrected_conditions: Vec::new(),
            }),
        ));
        out.push((
            at + SEC,
            MarketEvent::Cancel(Cancel {
                symbol: s,
                event_ts: UnixNanos(at + SEC),
                receive_ts: Some(UnixNanos(at + SEC + 1_000_000)),
                source: market_events::Source::AlpacaSip,
                exchange: "V".into(),
                tape: Default::default(),
                trade_id: id + 1_000_000,
                price: fixed,
                size,
                action: market_events::CancelAction::Cancel,
            }),
        ));
    }
    out.sort_by_key(|e| e.0);
    out
}

fn clock(now: i64) -> ClockState {
    ClockState {
        mode: ClockMode::Live,
        now: UnixNanos(now),
        speed: market_providers::Speed::Times(1),
        playing: true,
        day: None,
        start: None,
        end: None,
        finished: false,
        events: 0,
    }
}

/// Everything one market emitted for the session.
#[derive(Debug, PartialEq)]
struct Outputs {
    frames: Vec<(u64, String)>,
    inputs: Vec<String>,
    runners: Vec<String>,
    snapshots: Vec<String>,
}

fn play(lanes: bool, events: &[(i64, MarketEvent)]) -> Outputs {
    let m = Market::idle(ClockMode::Live, "running", None);
    m.set_rocket_watch(true, crate::rocket::Policy::default());
    m.set_stock_context(true);
    m.set_detection_panel(true);
    m.bench_freeze_clock();
    let (sink, mut inputs, mut runners, _tags) = crate::alerts::AlertSink::for_bench(1 << 20);
    m.attach_alerts(sink);
    let _guards: Vec<Box<dyn std::any::Any>> = vec![
        Box::new(m.quotes_subscribe()),
        Box::new(m.pressure_subscribe()),
        Box::new(m.rocket_subscribe()),
        Box::new(m.movers_subscribe()),
        Box::new(m.detection_subscribe()),
        Box::new(m.ross_subscribe()),
        Box::new(m.favorites_subscribe()),
        Box::new(m.symbols_subscribe()),
        Box::new(m.chart_watch("L13")),
        Box::new(m.chart_watch("L17")),
        Box::new(m.chart_watch("L05")),
        Box::new(m.movers_session_subscribe(SessionKind::Regular)),
        Box::new(m.movers_session_subscribe(SessionKind::Pre)),
    ];
    m.set_favorites(vec!["L13".into(), "L20".into()]);
    let mut rx = m.subscribe();
    if lanes {
        m.enable_ingest_lanes();
    }
    let base = std::time::Instant::now();
    let mut out = Outputs {
        frames: Vec::new(),
        inputs: Vec::new(),
        runners: Vec::new(),
        snapshots: Vec::new(),
    };
    let mut drain = |out: &mut Outputs| {
        loop {
            match rx.try_recv() {
                Ok(o) => out.frames.push((o.seq, norm(&frame_text(&o.kind)))),
                Err(broadcast::error::TryRecvError::Empty) => break,
                Err(e) => panic!("the test's receiver: {e:?}"),
            }
        }
        while let Ok(i) = inputs.try_recv() {
            out.inputs.push(format!("{i:?}"));
        }
        while let Ok(n) = runners.try_recv() {
            out.runners.push(format!("{n:?}"));
        }
    };
    let first = events[0].0.div_euclid(SEC);
    let mut cur = first;
    let mut tick = 0u64;
    for (at, e) in events {
        let s = at.div_euclid(SEC);
        while cur < s {
            // The second `cur` is over: the mark, the clock and every background pass.
            m.apply(FeedItem::Advance(UnixNanos((cur + 1) * SEC)));
            m.apply(FeedItem::Clock(clock((cur + 1) * SEC)));
            m.decide_rocket();
            m.publish_quotes();
            m.flush_chart_zones();
            m.publish_pressure();
            m.broadcast_rocket();
            m.drain_context();
            m.publish_context();
            m.publish_favorites();
            m.publish_movers_at(base + Duration::from_secs((cur - first) as u64));
            m.publish_symbols(tick);
            m.publish_detection();
            tick += 1;
            cur += 1;
            drain(&mut out);
        }
        m.apply(FeedItem::Event(e.clone()));
    }
    for (k, v) in [
        ("rocket", m.rocket_snapshot().1),
        ("movers", m.movers_snapshot().1),
        ("pressure", m.pressure_snapshot().1),
        ("quotes", m.quotes_snapshot().1),
        ("ross", m.ross_snapshot().1),
        ("detection", m.detection_snapshot().2),
        ("symbols", m.symbols_snapshot().1),
    ] {
        out.snapshots.push(format!("{k} {}", norm(&v)));
    }
    for s in ["L13", "L17", "L05"] {
        let o = m
            .snapshot(s, Timeframe::S10, m.default_bin())
            .expect("a chart");
        out.snapshots.push(format!("{s} {} {}", o.seq, o.json));
        out.snapshots.push(format!("{s} {}", m.context_decision(s)));
    }
    drain(&mut out);
    out
}

#[test]
fn lanes_produce_the_single_threaded_outputs() {
    let events = session();
    let single = play(false, &events);
    let laned = play(true, &events);
    // The session reaches every path it was built for, or the comparison proves little.
    assert!(
        single.frames.len() > 1_000,
        "{} frames",
        single.frames.len()
    );
    assert!(!single.inputs.is_empty());
    assert!(
        single.frames.iter().any(|(_, f)| f.contains("chart.halt")),
        "the halt reached a watched chart"
    );
    for (what, a, b) in [
        ("frames", &single.frames.len(), &laned.frames.len()),
        ("alert inputs", &single.inputs.len(), &laned.inputs.len()),
        (
            "runner notices",
            &single.runners.len(),
            &laned.runners.len(),
        ),
    ] {
        assert_eq!(a, b, "{what}: count");
    }
    if let Some(i) = (0..single.frames.len()).find(|&i| single.frames[i] != laned.frames[i]) {
        panic!(
            "frame {i} differs:\n single {:?}\n lanes  {:?}",
            single.frames[i], laned.frames[i]
        );
    }
    assert_eq!(single.inputs, laned.inputs, "alert inputs");
    assert_eq!(single.runners, laned.runners, "runner notices");
    for (a, b) in single.snapshots.iter().zip(&laned.snapshots) {
        assert_eq!(a, b, "final snapshot");
    }
}

#[test]
fn a_reader_sees_everything_applied_before_it() {
    // A hold parks both lanes behind the last op sent: the boards a reader reads already have
    // every print the ingest took before it, as with the single-threaded ingest.
    let m = Market::idle(ClockMode::Live, "running", None);
    m.set_rocket_watch(true, crate::rocket::Policy::default());
    m.set_stock_context(true);
    m.enable_ingest_lanes();
    let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
    let t0 = market_events::session::et(day, 10, 0, 0, 0).unwrap().0;
    for i in 0..5_000u64 {
        let t = Trade::new(
            "RDR",
            UnixNanos(t0 + i as i64 * 1_000_000),
            Price::from_micros(3_000_000 + (i as i64 % 50) * 1_000),
            100,
            i + 1,
        );
        m.apply(FeedItem::Event(MarketEvent::Trade(t)));
        if i.is_multiple_of(997) {
            let core = m.0.core();
            assert_eq!(core.seq, i + 1);
            assert!(core.rocket.enabled(), "the board is checked in while held");
            assert!(core.context.is_some(), "so is the context board");
        }
    }
    let core = m.0.core();
    assert_eq!(core.seq, 5_000);
    drop(core);
    // And released: the ingest goes on.
    m.apply(FeedItem::Event(MarketEvent::Trade(Trade::new(
        "RDR",
        UnixNanos(t0 + 6 * SEC),
        Price::from_micros(3_100_000),
        100,
        9_999,
    ))));
    assert_eq!(m.0.core().seq, 5_001);
}
