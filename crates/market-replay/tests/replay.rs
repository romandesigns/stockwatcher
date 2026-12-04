use chart_engine::{ChartEngine, Timeframe};
use chrono::NaiveDate;
use market_archive::fixture::write_fixture_day;
use market_archive::{Archive, ArchiveConfig};
use market_events::session::et;
use market_events::{MarketEvent, UnixNanos};
use market_replay::merge::raw_delivery;
use market_replay::{
    ArchiveDaySource, Command, EventSource, FeedItem, ReplayCore, ReplayOptions, Speed, spawn,
};
use std::sync::Arc;
use std::time::Duration;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 15).unwrap()
}

fn fixture_source() -> (tempfile::TempDir, Arc<dyn EventSource>) {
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
    write_fixture_day(&archive, day(), &syms, 7).unwrap();
    let src = ArchiveDaySource::new(archive, day()).unwrap();
    (tmp, Arc::new(src))
}

fn events_of(items: &[FeedItem]) -> Vec<MarketEvent> {
    items
        .iter()
        .filter_map(|i| match i {
            FeedItem::Event(e) => Some(e.clone()),
            _ => None,
        })
        .collect()
}

fn run_core_to(core: &mut ReplayCore, until: UnixNanos) -> Vec<FeedItem> {
    let mut out = Vec::new();
    while !core.advance(until, 1000, &mut out).unwrap() {}
    out
}

fn feed(engine: &mut ChartEngine, items: &[FeedItem]) {
    for i in items {
        match i {
            FeedItem::Event(e) => {
                engine.apply(e);
            }
            FeedItem::Advance(t) => {
                engine.advance_clock(*t);
            }
            _ => {}
        }
    }
}

fn assert_same_state(a: &ChartEngine, b: &ChartEngine, symbols: &[String]) {
    for s in symbols {
        for tf in Timeframe::ALL {
            let sa = a.snapshot(s, tf, None);
            let sb = b.snapshot(s, tf, None);
            assert_eq!(sa, sb, "{s} {tf}");
        }
        for bin in [1, 2, 5] {
            let bin = market_events::Price::from_cents(bin);
            for sess in a.sessions(s) {
                assert_eq!(
                    a.profile_rows(s, sess, bin),
                    b.profile_rows(s, sess, bin),
                    "{s} {sess} profile"
                );
            }
        }
        assert_eq!(a.quality(s), b.quality(s), "{s} quality");
    }
}

#[test]
fn same_archive_yields_identical_event_sequence_twice() {
    let (_tmp, src) = fixture_source();
    let end = market_replay::day_bounds(day()).unwrap().1;
    let mut c1 = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let mut c2 = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let a = run_core_to(&mut c1, end);
    // Different batch sizes and intermediate stops must not change anything.
    let mut b = Vec::new();
    let mut t = c2.start().nanos();
    while t < end.nanos() {
        t = (t + 7_919_000_000).min(end.nanos());
        while !c2.advance(UnixNanos(t), 37, &mut b).unwrap() {}
    }
    assert!(c1.finished() && c2.finished());
    let (ea, eb) = (events_of(&a), events_of(&b));
    assert!(ea.len() > 60_000, "{}", ea.len());
    assert_eq!(ea, eb);

    // Merge invariants: delivery never decreases; each symbol keeps its file (arrival) order.
    let mut running = std::collections::HashMap::<String, i64>::new();
    let mut last = i64::MIN;
    for e in &ea {
        let s = e.symbol().unwrap().to_string();
        let d = running
            .get(&s)
            .copied()
            .unwrap_or(i64::MIN)
            .max(raw_delivery(e));
        running.insert(s, d);
        assert!(d >= last);
        last = d;
    }
    for sym in src.symbols() {
        let file: Vec<MarketEvent> = market_archive::Archive::new(ArchiveConfig {
            root: _tmp.path().join("archive"),
            ..ArchiveConfig::default()
        })
        .reader(day(), &sym)
        .unwrap()
        .map(|r| r.unwrap().event)
        .collect();
        let replayed: Vec<MarketEvent> = ea
            .iter()
            .filter(|e| e.symbol() == Some(sym.as_str()))
            .cloned()
            .collect();
        assert_eq!(file, replayed, "{sym}");
    }
}

#[test]
fn seek_rebuild_equals_linear_play() {
    let (_tmp, src) = fixture_source();
    // After the 11:00 correction was published and inside the regular session.
    for target in [
        et(day(), 11, 7, 3, 250),
        et(day(), 12, 0, 45, 0),
        et(day(), 3, 0, 0, 0),
    ] {
        let target = target.unwrap();
        // Linear: odd-sized hops (as wall ticks would produce), engine fed as it goes.
        let mut lin = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
        let mut e1 = ChartEngine::default();
        let mut t = lin.start().nanos();
        while t < target.nanos() {
            t = (t + 3_333_333_333).min(target.nanos());
            let items = run_core_to(&mut lin, UnixNanos(t));
            feed(&mut e1, &items);
        }
        // Seek: play somewhere else first, then reset and jump straight to the target.
        let mut sk = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
        let mut e2 = ChartEngine::default();
        let _ = run_core_to(&mut sk, et(day(), 15, 0, 0, 0).unwrap());
        sk.reset().unwrap();
        let items = run_core_to(&mut sk, target);
        feed(&mut e2, &items);
        assert_eq!(lin.now(), sk.now());
        assert_eq!(lin.emitted(), sk.emitted());
        assert_same_state(&e1, &e2, &src.symbols());
    }
}

#[test]
fn step_emits_exactly_one_event() {
    let (_tmp, src) = fixture_source();
    let mut c = ReplayCore::new(src, 1_000_000_000).unwrap();
    let _ = run_core_to(&mut c, et(day(), 10, 40, 0, 0).unwrap());
    let before = c.emitted();
    let next = c.next_delivery().unwrap();
    let mut out = Vec::new();
    assert!(c.step(&mut out).unwrap());
    assert_eq!(events_of(&out).len(), 1);
    assert_eq!(c.emitted(), before + 1);
    assert_eq!(c.now(), next);
}

async fn collect_until_finished(rx: &mut tokio::sync::mpsc::Receiver<FeedItem>) -> Vec<FeedItem> {
    let mut items = Vec::new();
    while let Some(i) = rx.recv().await {
        let done = matches!(&i, FeedItem::Clock(c) if c.finished);
        items.push(i);
        if done {
            break;
        }
    }
    items
}

#[tokio::test]
async fn driver_at_max_is_deterministic_and_matches_the_core() {
    let (_tmp, src) = fixture_source();
    let mut runs = Vec::new();
    for batch in [512, 4096] {
        let (_h, mut rx) = spawn(
            src.clone(),
            ReplayOptions {
                speed: Speed::Max,
                batch,
                channel: 64,
                ..ReplayOptions::default()
            },
        )
        .unwrap();
        let items = collect_until_finished(&mut rx).await;
        assert!(matches!(items[0], FeedItem::Reset(_)));
        runs.push(items);
    }
    assert_eq!(events_of(&runs[0]), events_of(&runs[1]));
    let mut core = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let all = run_core_to(&mut core, market_replay::day_bounds(day()).unwrap().1);
    assert_eq!(events_of(&runs[0]), events_of(&all));
    // Same derived state at the end of the day whatever the batching.
    let mut e1 = ChartEngine::default();
    let mut e2 = ChartEngine::default();
    feed(&mut e1, &runs[0]);
    feed(&mut e2, &all);
    assert_same_state(&e1, &e2, &src.symbols());
}

#[tokio::test(start_paused = true)]
async fn paced_play_moves_virtual_time_by_speed_times_wall_time() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 10, 40, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            speed: Speed::Times(60),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    // Drain the initial catch-up.
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let s = h.command(Command::Pause).await.unwrap();
    assert_eq!(s.now, start);
    h.command(Command::Play).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let s = h.command(Command::Pause).await.unwrap();
    let advanced = s.now.nanos() - start.nanos();
    // 60× for one wall second = 60 virtual seconds, give or take one 50 ms tick (3 s).
    assert!(
        (57_000_000_000..=63_000_000_000).contains(&advanced),
        "advanced {advanced} ns"
    );
    // Speed change, then step-interval to the next 1-minute boundary.
    let s = h.command(Command::Speed(Speed::Times(2))).await.unwrap();
    assert_eq!(s.speed, Speed::Times(2));
    let s = h
        .command(Command::StepInterval(60_000_000_000))
        .await
        .unwrap();
    assert_eq!(s.now.nanos() % 60_000_000_000, 0);
    assert!(!s.playing);
    // Seek back: clock lands exactly on the target.
    let s = h.command(Command::Seek(start)).await.unwrap();
    assert_eq!(s.now, start);
    drop(h);
    drain.abort();
}

#[tokio::test]
async fn driver_seek_matches_linear_state() {
    let (_tmp, src) = fixture_source();
    let target = et(day(), 11, 2, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(et(day(), 9, 0, 0, 0).unwrap()),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let consumer = tokio::spawn(async move {
        let mut engine = ChartEngine::default();
        let mut seeks = 0;
        let mut forward = 0;
        while let Some(i) = rx.recv().await {
            match &i {
                FeedItem::Reset(_) => {
                    seeks += 1;
                    engine = ChartEngine::default();
                }
                FeedItem::FastForward(_) => {
                    seeks += 1;
                    forward += 1;
                }
                FeedItem::Clock(c) if seeks == 2 && !c.playing => {
                    return (engine, c.clone(), forward);
                }
                _ => {}
            }
            feed(&mut engine, std::slice::from_ref(&i));
        }
        panic!("stream ended");
    });
    h.command(Command::Seek(target)).await.unwrap();
    let (engine, clock, forward) = consumer.await.unwrap();
    assert_eq!(clock.now, target);
    assert_eq!(forward, 1, "09:00 to 11:02 is a seek forward");
    let mut core = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let mut linear = ChartEngine::default();
    let items = run_core_to(&mut core, target);
    feed(&mut linear, &items);
    assert_same_state(&engine, &linear, &src.symbols());
}

/// A consumer that keeps the engine across a `FastForward` and rebuilds it on a `Reset`, as the
/// server's market does; it returns at the first `Clock` at `until`.
async fn follow_until(
    rx: &mut tokio::sync::mpsc::Receiver<FeedItem>,
    engine: &mut ChartEngine,
    until: UnixNanos,
) -> (Vec<FeedItem>, market_replay::ClockState) {
    let mut seen = Vec::new();
    while let Some(i) = rx.recv().await {
        match &i {
            FeedItem::Reset(_) => *engine = ChartEngine::default(),
            FeedItem::Clock(c) if c.now == until => {
                let c = c.clone();
                seen.push(i);
                return (seen, c);
            }
            _ => {}
        }
        feed(engine, std::slice::from_ref(&i));
        seen.push(i);
    }
    panic!("stream ended");
}

fn linear_engine(src: &Arc<dyn EventSource>, to: UnixNanos) -> ChartEngine {
    let mut core = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let mut linear = ChartEngine::default();
    feed(&mut linear, &run_core_to(&mut core, to));
    linear
}

/// 2026-11-30, production: a forward seek ("Next alert", a drag forward) re-read the whole day
/// from its start, and a whole-market day replays at only ~6x real time during the session, so
/// the Practice page sat on the old clock for tens of minutes. Forward now runs on from now.
#[tokio::test]
async fn a_forward_seek_runs_on_from_now_and_a_backward_one_rebuilds() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 9, 30, 0, 0).unwrap();
    let ahead = et(day(), 11, 0, 0, 0).unwrap();
    let back = et(day(), 10, 0, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let mut engine = ChartEngine::default();
    follow_until(&mut rx, &mut engine, start).await;

    // Sent from a task: the catch-up waits for this test to read.
    let seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(ahead)).await }
    });
    let (items, clock) = follow_until(&mut rx, &mut engine, ahead).await;
    seek.await.unwrap().unwrap();
    assert_eq!(clock.now, ahead);
    assert!(matches!(items.first(), Some(FeedItem::FastForward(c)) if c.now == ahead));
    assert!(!items.iter().any(|i| matches!(i, FeedItem::Reset(_))));
    let mut already = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let before_start = events_of(&run_core_to(&mut already, start)).len();
    let mut all = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let up_to_ahead = events_of(&run_core_to(&mut all, ahead)).len();
    assert!(before_start > 0, "the fixture has prints before 09:30");
    assert_eq!(
        events_of(&items).len(),
        up_to_ahead - before_start,
        "only the prints after now are replayed"
    );
    assert_same_state(&engine, &linear_engine(&src, ahead), &src.symbols());

    let seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(back)).await }
    });
    let (items, _) = follow_until(&mut rx, &mut engine, back).await;
    seek.await.unwrap().unwrap();
    assert!(matches!(items.first(), Some(FeedItem::Reset(c)) if c.now == back));
    assert_same_state(&engine, &linear_engine(&src, back), &src.symbols());
}

/// The owner's taps on a page that looked frozen (2026-11-30): each queued seek used to run in
/// turn, each a full rebuild. Now play, pause and speed apply during a catch-up, a newer seek
/// stops the one in progress, and a seek it makes moot is answered without running.
#[tokio::test(start_paused = true)]
async fn a_newer_seek_stops_the_catch_up_in_progress() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 9, 30, 0, 0).unwrap();
    let far = et(day(), 15, 0, 0, 0).unwrap();
    let moot = et(day(), 10, 0, 0, 0).unwrap();
    let last = et(day(), 10, 30, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            autoplay: false,
            batch: 8,
            channel: 16,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let mut engine = ChartEngine::default();
    let (startup, _) = follow_until(&mut rx, &mut engine, start).await;
    // The seek far ahead fills the channel and stalls in its flush: nobody reads.
    let far_seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(far)).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!far_seek.is_finished(), "the catch-up is stalled");
    let speed = tokio::time::timeout(
        Duration::from_millis(50),
        h.command(Command::Speed(Speed::Times(30))),
    )
    .await
    .expect("speed answered during a catch-up")
    .unwrap();
    assert_eq!(speed.speed, Speed::Times(30));
    let play = tokio::time::timeout(Duration::from_millis(50), h.command(Command::Play))
        .await
        .expect("play answered during a catch-up")
        .unwrap();
    assert!(play.playing);
    let moot_seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(moot)).await }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let last_seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(last)).await }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(
        moot_seek.is_finished(),
        "a seek a newer one makes moot is answered without running"
    );
    moot_seek.await.unwrap().unwrap();
    // Reading again: the far catch-up stops, and the newest seek lands.
    let (items, clock) = follow_until(&mut rx, &mut engine, last).await;
    assert_eq!(clock.now, last);
    assert!(
        clock.playing,
        "play applied during the catch-up rides on the clock"
    );
    assert_eq!(clock.speed, Speed::Times(30));
    far_seek.await.unwrap().unwrap();
    last_seek.await.unwrap().unwrap();
    assert!(
        !items
            .iter()
            .any(|i| matches!(i, FeedItem::Clock(c) if c.now != last)),
        "no Clock closes the rebuild before the newest seek lands"
    );
    let mut all = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    let to_far = events_of(&run_core_to(&mut all, far)).len();
    assert!(
        events_of(&startup).len() + events_of(&items).len() < to_far,
        "the catch-up to 15:00 was not run to its end"
    );
    assert_same_state(&engine, &linear_engine(&src, last), &src.symbols());
}

/// A day switch that is refused after it stopped a catch-up: the catch-up is finished, so the
/// consumer's rebuild still closes with a `Clock` over a complete state.
#[tokio::test(start_paused = true)]
async fn a_refused_day_during_a_catch_up_finishes_it() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 9, 30, 0, 0).unwrap();
    let far = et(day(), 12, 0, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            autoplay: false,
            batch: 8,
            channel: 16,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let mut engine = ChartEngine::default();
    follow_until(&mut rx, &mut engine, start).await;
    let far_seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(far)).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let missing = NaiveDate::from_ymd_opt(2026, 10, 13).unwrap();
    let day_switch = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Day(missing)).await }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let (_, clock) = follow_until(&mut rx, &mut engine, far).await;
    assert_eq!(clock.now, far);
    far_seek.await.unwrap().unwrap();
    assert!(day_switch.await.unwrap().is_err());
    assert_same_state(&engine, &linear_engine(&src, far), &src.symbols());
}

/// Two fixture days of one archive with different symbol sets, the source opened on `day()`.
fn two_day_source() -> (tempfile::TempDir, Arc<dyn EventSource>, NaiveDate) {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::new(ArchiveConfig {
        root: tmp.path().join("archive"),
        retention_days: 0,
        min_free_bytes: 0,
    });
    let other = NaiveDate::from_ymd_opt(2026, 10, 14).unwrap();
    let syms = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    write_fixture_day(&archive, day(), &syms(&["SMPL", "FXLO"]), 7).unwrap();
    write_fixture_day(&archive, other, &syms(&["FXMD", "FXHI", "SMPL"]), 11).unwrap();
    let src = ArchiveDaySource::new(archive, day()).unwrap();
    (tmp, Arc::new(src), other)
}

#[tokio::test]
async fn day_switch_announces_the_source_then_rebuilds_like_a_seek_at_the_start_time() {
    let (_tmp, src, other) = two_day_source();
    let start_time = chrono::NaiveTime::from_hms_opt(10, 40, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(et(day(), 10, 40, 0, 0).unwrap()),
            start_time: Some(start_time),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    // The initial catch-up ends with its Clock; then only the switch's items arrive. The switch
    // is sent after that Clock: one sent during the catch-up would stop it (during_catch_up).
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let consumer = tokio::spawn(async move {
        let mut items = Vec::new();
        let mut ready = Some(ready_tx);
        while let Some(i) = rx.recv().await {
            let clock = matches!(i, FeedItem::Clock(_));
            if ready.is_none() {
                items.push(i);
                if clock {
                    return items;
                }
            } else if clock {
                let _ = ready.take().unwrap().send(());
            }
        }
        panic!("stream ended");
    });
    ready_rx.await.unwrap();
    let s = h.command(Command::Day(other)).await.unwrap();
    assert_eq!(s.day, Some(other));
    assert_eq!(s.now, et(other, 10, 40, 0, 0).unwrap());
    assert!(!s.playing, "paused before, paused after");
    let items = consumer.await.unwrap();
    let FeedItem::Source(info) = &items[0] else {
        panic!("expected Source first, got {:?}", items[0]);
    };
    assert_eq!(info.day, other);
    assert_eq!(info.symbols, ["FXHI", "FXMD", "SMPL"]);
    assert!(info.fixture);
    assert!(info.label.contains("2026-10-14"));
    assert!(matches!(&items[1], FeedItem::Reset(c) if c.day == Some(other)));
    // What follows the Reset is exactly a linear play of the new day to the start time.
    let new_src: Arc<dyn EventSource> = src.for_day(other).unwrap();
    let mut core = ReplayCore::new(new_src.clone(), 1_000_000_000).unwrap();
    let linear = run_core_to(&mut core, et(other, 10, 40, 0, 0).unwrap());
    assert_eq!(events_of(&items[2..]), events_of(&linear));
    let mut switched = ChartEngine::default();
    let mut expected = ChartEngine::default();
    feed(&mut switched, &items[2..]);
    feed(&mut expected, &linear);
    assert_same_state(&switched, &expected, &new_src.symbols());
}

#[tokio::test]
async fn a_day_that_cannot_be_opened_is_refused_and_nothing_changes() {
    let (_tmp, src, _) = two_day_source();
    let (h, mut rx) = spawn(
        src,
        ReplayOptions {
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let before = h.command(Command::Pause).await.unwrap();
    while let Ok(i) = rx.try_recv() {
        drop(i);
    }
    let missing = NaiveDate::from_ymd_opt(2026, 10, 13).unwrap();
    let err = h.command(Command::Day(missing)).await.unwrap_err();
    assert!(
        matches!(&err, market_replay::CommandError::Rejected(m) if m.contains("2026-10-13")),
        "{err:?}"
    );
    assert_eq!(h.state(), before);
    // No Source, no Reset: the consumer saw nothing at all.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn a_playing_replay_keeps_playing_on_the_new_day() {
    let (_tmp, src, other) = two_day_source();
    let (h, mut rx) = spawn(
        src,
        ReplayOptions {
            speed: Speed::Times(1),
            autoplay: true,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let s = h.command(Command::Day(other)).await.unwrap();
    assert!(s.playing);
    assert_eq!(s.speed, Speed::Times(1));
    // No start_time configured: the new day starts at its first session start.
    assert_eq!(s.now, market_replay::day_bounds(other).unwrap().0);
    drain.abort();
}

/// The Practice-page freeze (2026-11-26): a consumer that stops reading (the market's ingest
/// behind at the open) used to hold every command until its backlog drained. Pause, play and
/// speed now apply during the stalled flush; a seek still waits for it, and commands keep their
/// order.
#[tokio::test(start_paused = true)]
async fn pause_and_play_apply_while_the_consumer_is_stalled() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 9, 30, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            speed: Speed::Times(600),
            autoplay: false,
            batch: 8,
            channel: 16,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    // Let the initial seek through, then stop reading.
    let mut seen = Vec::new();
    while let Some(i) = rx.recv().await {
        let done = matches!(&i, FeedItem::Clock(c) if c.now == start);
        seen.push(i);
        if done {
            break;
        }
    }
    h.command(Command::Play).await.unwrap();
    // Paced at 600×: a wall second is ten market minutes, far more than 16 items.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(h.state().playing);
    // Nobody reads: the driver is stuck in a flush. Pause still answers, promptly.
    let paused = tokio::time::timeout(Duration::from_millis(50), h.command(Command::Pause))
        .await
        .expect("pause answered during a stalled flush")
        .unwrap();
    assert!(!paused.playing);
    assert!(!h.state().playing);
    // A seek waits for the flush; play queued behind it stays behind it.
    let seek = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Seek(start)).await }
    });
    let play = tokio::spawn({
        let h = h.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(1)).await;
            h.command(Command::Play).await
        }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !seek.is_finished(),
        "a seek waits for the flush it would interrupt"
    );
    assert!(
        !play.is_finished(),
        "play does not overtake the seek queued before it"
    );
    // Reading again: everything applies, in order, and the stream confirms the pause.
    let drain = tokio::spawn(async move {
        let mut clocks = Vec::new();
        while let Some(i) = rx.recv().await {
            if let FeedItem::Clock(c) = i {
                clocks.push(c);
            }
        }
        clocks
    });
    let s = seek.await.unwrap().unwrap();
    assert_eq!(s.now, start);
    let p = play.await.unwrap().unwrap();
    assert!(p.playing);
    drop(h);
    drain.abort();
    let _ = drain.await;
}

/// A replay that fell behind (its consumer stalled) paces on from where it is instead of
/// sprinting through the whole debt: the owner's clock froze, then jumped ten seconds at once.
#[tokio::test(start_paused = true)]
async fn a_replay_behind_wall_time_drops_the_debt_instead_of_sprinting() {
    let (_tmp, src) = fixture_source();
    let start = et(day(), 10, 0, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(start),
            speed: Speed::Times(60),
            autoplay: false,
            batch: 8,
            channel: 16,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    while let Some(i) = rx.recv().await {
        if matches!(&i, FeedItem::Clock(c) if c.now == start) {
            break;
        }
    }
    h.command(Command::Play).await.unwrap();
    // Nobody reads for 20 wall seconds: twenty market minutes at 60×.
    tokio::time::sleep(Duration::from_secs(20)).await;
    let drain = tokio::spawn(async move {
        let mut clocks = Vec::new();
        while let Some(i) = rx.recv().await {
            if let FeedItem::Clock(c) = i {
                clocks.push(c.now);
            }
        }
        clocks
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let s = h.command(Command::Pause).await.unwrap();
    let ran = (s.now.nanos() - start.nanos()) / 1_000_000_000;
    // About one MAX_CATCH_UP (60 s at 60×) plus the half second since, not the 20 minutes owed.
    assert!(ran < 200, "the replay sprinted {ran} s after the stall");
    assert!(ran >= 30, "the replay did not go on ({ran} s)");
    drop(h);
    drain.abort();
}

/// What a symbol's own events are, in a linear play of `src` to `to`.
fn events_for(src: &Arc<dyn EventSource>, to: UnixNanos, symbol: &str) -> Vec<MarketEvent> {
    let mut core = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    events_of(&run_core_to(&mut core, to))
        .into_iter()
        .filter(|e| e.symbol() == Some(symbol))
        .collect()
}

/// Reads items until the first `Clock` after a `Reset` (a rebuild's end), returning them all.
async fn until_rebuilt(rx: &mut tokio::sync::mpsc::Receiver<FeedItem>) -> Vec<FeedItem> {
    let mut items = Vec::new();
    let mut reset = false;
    while let Some(i) = rx.recv().await {
        reset |= matches!(i, FeedItem::Reset(_));
        let done = reset && matches!(i, FeedItem::Clock(_));
        items.push(i);
        if done {
            return items;
        }
    }
    panic!("stream ended");
}

/// The Practice page's quick mode (owner, 2026-12-03: "clicking the play button takes a long
/// time"): a scope rebuilds the same day at the same instant on the scoped symbols only, and
/// what it replays is exactly those symbols' events of a whole-market play, so the scoped
/// stock's chart is the whole market's.
#[tokio::test]
async fn a_scope_rebuilds_the_same_instant_on_the_scoped_symbols_only() {
    let (_tmp, src) = fixture_source();
    let at = et(day(), 10, 5, 0, 0).unwrap();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            start: Some(at),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    until_rebuilt(&mut rx).await;
    let scoped = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Scope(Some(vec!["FXLO".into()]))).await }
    });
    let items = until_rebuilt(&mut rx).await;
    let s = scoped.await.unwrap().unwrap();
    assert_eq!(s.now, at, "same instant");
    assert!(!s.playing, "paused before, paused after");
    let FeedItem::Source(info) = &items[0] else {
        panic!("expected Source first, got {:?}", items[0]);
    };
    assert_eq!(info.day, day());
    assert_eq!(info.scope.as_deref(), Some(&["FXLO".to_string()][..]));
    assert_eq!(
        info.symbols,
        ["FXLO", "FXMD", "SMPL"],
        "the whole day is still listed"
    );
    assert!(matches!(&items[1], FeedItem::Reset(c) if c.now == at));
    let replayed = events_of(&items);
    assert!(!replayed.is_empty());
    assert_eq!(replayed, events_for(&src, at, "FXLO"));
    let mut scoped_engine = ChartEngine::default();
    feed(&mut scoped_engine, &items);
    assert_same_state(
        &scoped_engine,
        &linear_engine(&src, at),
        &["FXLO".to_string()],
    );

    // Back to the whole market: every symbol again, at the same instant.
    let whole = tokio::spawn({
        let h = h.clone();
        async move { h.command(Command::Scope(None)).await }
    });
    let items = until_rebuilt(&mut rx).await;
    whole.await.unwrap().unwrap();
    assert!(matches!(&items[0], FeedItem::Source(i) if i.scope.is_none()));
    let mut core = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
    assert_eq!(events_of(&items), events_of(&run_core_to(&mut core, at)));
}

#[tokio::test]
async fn a_day_switch_keeps_the_scope_and_a_playing_scope_keeps_playing() {
    let (_tmp, src, other) = two_day_source();
    let (h, mut rx) = spawn(
        src.clone(),
        ReplayOptions {
            speed: Speed::Times(1),
            autoplay: true,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let drain = tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(i) = rx.recv().await {
            if let FeedItem::Source(info) = &i {
                seen.push(info.clone());
            }
            if let FeedItem::Event(e) = &i
                && !seen.is_empty()
            {
                assert_eq!(e.symbol(), Some("SMPL"), "only the scope is replayed");
            }
            if seen.len() == 2 {
                return seen;
            }
        }
        panic!("stream ended");
    });
    let s = h
        .command(Command::Scope(Some(vec!["SMPL".into()])))
        .await
        .unwrap();
    assert!(s.playing);
    let s = h.command(Command::Day(other)).await.unwrap();
    assert!(s.playing);
    assert_eq!(s.day, Some(other));
    let seen = drain.await.unwrap();
    assert_eq!(seen[1].day, other);
    assert_eq!(seen[1].scope.as_deref(), Some(&["SMPL".to_string()][..]));
    assert_eq!(seen[1].symbols, ["FXHI", "FXMD", "SMPL"]);
}

/// A scoped source given to `spawn` (the quick mode kept across a restart) announces its scope
/// before the first rebuild, which reads only the scope.
#[tokio::test]
async fn a_scoped_start_announces_the_scope_first() {
    let (_tmp, src) = fixture_source();
    let at = et(day(), 9, 45, 0, 0).unwrap();
    let scoped = src
        .scoped(Some(Arc::new(["SMPL".to_string()].into_iter().collect())))
        .unwrap();
    let (_h, mut rx) = spawn(
        scoped,
        ReplayOptions {
            start: Some(at),
            autoplay: false,
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let items = until_rebuilt(&mut rx).await;
    assert!(
        matches!(&items[0], FeedItem::Source(i) if i.scope.as_deref() == Some(&["SMPL".to_string()][..]))
    );
    assert_eq!(events_of(&items), events_for(&src, at, "SMPL"));
}
