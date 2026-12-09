//! Ingest bench (manual): a recorded live day through the production-configured live market,
//! driven by hand, timing every piece of work that takes the core lock.
//!
//! The live ingest (`ingest`) applies one feed item at a time under `Core`'s mutex, and the
//! background tasks (the rocket decision, the 1 Hz broadcast tick, the detection publish) take
//! the same mutex. Whatever holds it stops the ingest; once the two channels in front of it are
//! full (8192 + 8192 items, under half a second at the open's ~45k events/s) the Alpaca reader
//! waits `lag_grace` (2 s) and then sheds events, and a reader that stops reading long enough is
//! dropped by Alpaca ("407 slow client"). This bench measures each holder on real data so a stall
//! can be pinned on one of them.
//!
//! Run (one test thread; the bench is single-threaded by design: it is the ingest's own order):
//!
//! ```text
//! BENCH_ARCHIVE=<archive root: metadata + the PREVIOUS trading day only>
//! BENCH_FEED=<root holding <day>/live/*.swa of the day to play>
//! BENCH_DAY=2026-11-23 BENCH_FROM=04:00 BENCH_TO=09:33 BENCH_OUT=<csv path>
//! cargo test -p stockwatcher-server --release ingest_bench -- --ignored --nocapture
//! ```
//!
//! The day being played must NOT be under `BENCH_ARCHIVE`: the live history would preload it,
//! i.e. the future. Not measured: the WebSocket fan-out (no clients here) and what the publish
//! steps skip without subscribers, so production's holds are at least these.

use super::*;
use market_archive::ArchiveConfig;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::Instant;

const SEC: i64 = 1_000_000_000;

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

fn et_ns(day: NaiveDate, hm: &str) -> i64 {
    let (day, hm) = match hm.strip_prefix('-') {
        Some(rest) => (day.pred_opt().expect("a day before"), rest),
        None => (day, hm),
    };
    let mut it = hm.split(':').map(|p| p.parse::<u32>().expect("HH:MM[:SS]"));
    let h = it.next().unwrap();
    let m = it.next().unwrap_or(0);
    let s = it.next().unwrap_or(0);
    market_events::session::et(day, h, m, s, 0)
        .expect("ET time")
        .0
}

fn clock_at(now: i64, events: u64) -> ClockState {
    ClockState {
        mode: ClockMode::Live,
        now: UnixNanos(now),
        speed: market_providers::Speed::Times(1),
        playing: true,
        day: None,
        start: None,
        end: None,
        finished: false,
        events,
    }
}

/// A day's recorded files: the live recording (`<day>/live/*.swa`) while it is open, else the
/// sealed day (`<day>/*.swa`, what the archiver leaves after the night's seal). Same records,
/// same arrival order.
fn day_dir(feed: &Archive, day: NaiveDate) -> (std::path::PathBuf, bool) {
    let live = feed.live_dir(day);
    if live.is_dir() {
        (live, true)
    } else {
        (feed.day_dir(day), false)
    }
}

fn day_reader(
    feed: &Archive,
    day: NaiveDate,
    symbol: &str,
    live: bool,
) -> Result<market_archive::SymbolReader, market_archive::ArchiveError> {
    if live {
        feed.live_reader(day, symbol, None)
    } else {
        feed.reader(day, symbol)
    }
}

#[path = "market_ingest_digest.rs"]
mod digest;

#[derive(Default, Clone)]
struct Sec {
    events: u64,
    apply_us: u64,
    apply_max_us: u64,
    decide_us: u64,
    tick_us: u64,
    detect_us: u64,
}

fn ms(d: std::time::Duration) -> u64 {
    d.as_micros() as u64
}

#[cfg(test)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual ingest bench on a recorded day; see the module docs"]
async fn ingest_bench() {
    run().await;
}

/// The bench itself (module docs). `BENCH_FROM` / `BENCH_TO` are ET clock times of `BENCH_DAY`;
/// a leading `-` means that time on the calendar day before (the overnight session that opens a
/// trading date starts at 20:00 the evening before: `-20:00`).
pub async fn run() {
    let (Some(hist), Some(feed_root), Some(day)) =
        (env("BENCH_ARCHIVE"), env("BENCH_FEED"), env("BENCH_DAY"))
    else {
        eprintln!("set BENCH_ARCHIVE, BENCH_FEED and BENCH_DAY");
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(
            env("RUST_LOG").unwrap_or("warn".into()),
        ))
        .try_init();
    let day: NaiveDate = day.parse().expect("BENCH_DAY");
    let from = et_ns(day, &env("BENCH_FROM").unwrap_or("04:00".into()));
    let to = et_ns(day, &env("BENCH_TO").unwrap_or("09:33".into()));
    let out = env("BENCH_OUT").unwrap_or("ingest-bench.csv".into());

    // 1. The day's events in arrival order (receive time, then each file's own order).
    let t0 = Instant::now();
    let feed = Archive::new(ArchiveConfig {
        root: feed_root.into(),
        ..ArchiveConfig::default()
    });
    let (dir, live) = day_dir(&feed, day);
    let mut symbols: Vec<String> = std::fs::read_dir(&dir)
        .expect("feed live dir")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.strip_suffix(".swa").map(str::to_string)
        })
        .collect();
    symbols.sort();
    let mut events: Vec<(i64, u32, u32, MarketEvent)> = Vec::new();
    for (si, s) in symbols.iter().enumerate() {
        let Ok(r) = day_reader(&feed, day, s, live) else {
            continue;
        };
        for (i, ev) in r.enumerate() {
            let Ok(ev) = ev else { break };
            let at = market_providers::recorder::receive_time(&ev.event).0;
            if at >= from && at < to {
                events.push((at, si as u32, i as u32, ev.event));
            }
        }
    }
    events.sort_by_key(|e| (e.0, e.1, e.2));
    eprintln!(
        "bench: {} events from {} symbols in {:.1}s",
        events.len(),
        symbols.len(),
        t0.elapsed().as_secs_f64()
    );

    // 2. The live market as `Market::start` configures it in production (`.env`: STOCK_CONTEXT=1,
    // DETECTION_PANEL=1; everything else at its default), without its background tasks.
    // BENCH_LANES=1: the ingest on lanes (crate::lanes). BENCH_DIGEST=<dir>: every output
    // captured for the determinism comparison (`digest` below); the evidence re-check, a
    // wall-timed input, is then off (startup load only), so two runs see the same evidence.
    let lanes = env("BENCH_LANES").is_some_and(|v| v != "0");
    let digest_dir = env("BENCH_DIGEST").map(std::path::PathBuf::from);
    let mut cfg = MarketConfig {
        stock_context: true,
        detection_panel: true,
        meta_check: Duration::ZERO,
        ..MarketConfig::default()
    };
    if digest_dir.is_some() {
        cfg.evidence_check = Duration::ZERO;
    }
    if env("BENCH_UNTIMED_BUDGET").is_some_and(|v| v != "0") {
        crate::context::BENCH_UNTIMED_BUDGET.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    cfg.provider.archive.root = hist.into();
    let archive = Archive::new(cfg.provider.archive.clone());
    let market = Market::build(
        ClockMode::Live,
        Some(ProviderInfo {
            mode: ClockMode::Live,
            label: "ingest bench".into(),
            day: None,
            symbols: Vec::new(),
            fixture: false,
        }),
        ProviderStatus {
            state: "running",
            detail: None,
        },
        None,
        cfg.band,
        ArchiveMeta {
            assets: load_assets(&archive),
            closes: Arc::new(load_closes(&archive)),
            days: None,
            files: Some(MetaFiles::new(archive.clone())),
            follow_latest: false,
        },
    );
    market.configure_features(&cfg, ClockMode::Live, &archive, None);
    market.bench_freeze_clock();
    let mut digest = digest_dir.map(|d| digest::Digest::start(&market, d, &events));
    // With a digest: one Runners pass at the window's start, then a pause, so the day tables
    // its detectors load on their own threads (rw-mp5-1's time-of-day table, the HOD facts,
    // N1's facts...) are in before the first event rather than landing wherever the playback
    // has got to by then, which depends on how fast it plays.
    if digest.is_some()
        && let Some(first) = events.first()
    {
        let t = first.0.div_euclid(SEC) * SEC;
        market.apply(FeedItem::Clock(clock_at(t, 0)));
        market.decide_rocket();
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
    if lanes {
        market.enable_ingest_lanes();
    }
    eprintln!("bench: ingest lanes {}", if lanes { "on" } else { "off" });
    // Production restarted at 01:11 ET: the previous day's history was loaded long before 04:00.
    let t1 = Instant::now();
    loop {
        let left = market.0.core().unloaded.len();
        if left == 0 || t1.elapsed() > Duration::from_secs(1800) {
            eprintln!(
                "bench: history loaded ({left} left) in {:.0}s",
                t1.elapsed().as_secs_f64()
            );
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    tokio::time::sleep(Duration::from_secs(5)).await;

    // 3. Play it, as the live forwarder and the background tasks would: a mark at every new
    // receive second, the provider's clock once a second, then the rocket decision, the 1 Hz
    // tick and the detection publish, each timed.
    // The live forwarder's marks (`market_replay::marks::MarkClock`, a dev-only dependency
    // here): the start of each new receive second, once.
    let mut last_mark = i64::MIN;
    let mut secs: BTreeMap<i64, Sec> = BTreeMap::new();
    let mut cur_sec = i64::MIN;
    let mut n = 0u64;
    let mut tick_n = 0u64;
    // BENCH_PAUSE_AT: stop before the first event at or after this time, write BENCH_PAUSED
    // (a path) and wait until BENCH_RESUME (a path) exists. Lets a script change the process's
    // conditions at a chosen market moment (e.g. push idle memory out to swap before the open).
    let mut pause_at = env("BENCH_PAUSE_AT").map(|t| et_ns(day, &t));
    let (paused, resume) = (env("BENCH_PAUSED"), env("BENCH_RESUME"));
    let play = Instant::now();
    let feed_wall = play;
    let first_sec = events.first().map_or(0, |e| e.0.div_euclid(SEC));
    // BENCH_PACE=1: play at the recorded arrival times (1x), each event's receive stamp set to
    // the wall time it is due, so `socket_to_apply` / `socket_to_done` and the lanes' latencies
    // are what a live session would have shown on this machine. Otherwise as fast as it goes.
    let pace = env("BENCH_PACE").is_some_and(|v| v != "0");
    // BENCH_PACE_FROM=<ET time>: as fast as it goes up to there, then 1x. The cost of a clock
    // mark grows with what the engines hold (a 09:59 start makes a 10:00 mark cost 25 ms here,
    // against 0.4-0.65 s live after a whole day since 04:00), so a paced window of a busy hour
    // should follow the day's earlier hours, played fast. Every latency figure, the holds and
    // their sites start over at that moment.
    let pace_from = env("BENCH_PACE_FROM").map(|t| et_ns(day, &t));
    let mut pace_base: Option<(i64, i64)> = None;
    // BENCH_EVENTS=<path> (paced only): every event's (receive second, socket -> ingest done
    // in µs) as little-endian u32 pairs.
    let events_out = env("BENCH_EVENTS");
    let mut per_event: Vec<(u32, u32)> = Vec::new();
    for (at, _, _, mut e) in events {
        let mut due_at = None;
        if pace && pace_from.is_none_or(|p| at >= p) {
            let (wall0, first_at) = *pace_base.get_or_insert_with(|| {
                if pace_from.is_some() {
                    eprintln!("bench: pacing 1x from {at}; latency figures start over");
                    let l = &market.0.latency;
                    for h in [
                        &l.socket_to_apply,
                        &l.apply,
                        &l.advance,
                        &l.decide,
                        &l.socket_to_done,
                        &l.board_lane,
                        &l.context_lane,
                    ] {
                        let _ = h.take();
                    }
                    if let Some(lanes) = market.0.lanes.get() {
                        let _ = lanes.take_sites();
                        lanes.holds.store(0, std::sync::atomic::Ordering::Relaxed);
                        lanes
                            .hold_wait_ns
                            .store(0, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                (crate::observe::wall_now() + SEC / 10, at)
            });
            let due = wall0 + (at - first_at);
            if events_out.is_some() {
                due_at = Some(due);
            }
            while crate::observe::wall_now() < due {
                std::hint::spin_loop();
            }
            // Restamped with the wall time only when the whole window is paced: after a fast
            // part, a receive stamp jumping from the recorded day to today would move the
            // context engine (which admits by receive time) a day ahead mid-run. The recorded
            // stamps are kept then, so the market's own socket histograms are meaningless and
            // the latency is read from BENCH_EVENTS (wall time at the event's due time ->
            // ingest done), which is the same measure.
            if pace_from.is_none() {
                let r = Some(UnixNanos(due));
                match &mut e {
                    MarketEvent::Trade(x) => x.receive_ts = r,
                    MarketEvent::Quote(x) => x.receive_ts = r,
                    MarketEvent::Correction(x) => x.receive_ts = r,
                    MarketEvent::Cancel(x) => x.receive_ts = r,
                    MarketEvent::Status(x) => x.receive_ts = r,
                }
            }
        }
        if let Some(p) = pause_at
            && at >= p
        {
            pause_at = None;
            if let Some(f) = &paused {
                let _ = std::fs::write(f, "paused");
            }
            eprintln!("bench: paused before {at}");
            while resume
                .as_ref()
                .is_some_and(|r| !std::path::Path::new(r).exists())
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            eprintln!("bench: resumed");
        }
        let s = at.div_euclid(SEC);
        if s != cur_sec {
            if cur_sec != i64::MIN {
                // The second `cur_sec` is over: what the background tasks do at its end.
                let row = secs.entry(cur_sec).or_default();
                market.apply(FeedItem::Clock(clock_at((cur_sec + 1) * SEC, n)));
                let t = Instant::now();
                market.decide_rocket();
                row.decide_us += ms(t.elapsed());
                let t = Instant::now();
                market.publish_quotes();
                market.flush_chart_zones();
                market.publish_pressure();
                market.broadcast_rocket();
                market.drain_context();
                market.publish_context();
                market.publish_favorites();
                // The movers' throttle runs on wall time; production ticks once a wall second,
                // which a live day's feed second is. On feed time, a bench that plays faster than
                // real time ranks as often as production would, and two runs rank alike.
                market.publish_movers_at(
                    feed_wall + Duration::from_secs((cur_sec - first_sec) as u64),
                );
                market.publish_symbols(tick_n);
                tick_n += 1;
                row.tick_us += ms(t.elapsed());
                let t = Instant::now();
                market.publish_detection();
                row.detect_us += ms(t.elapsed());
                if let Some(d) = digest.as_mut() {
                    d.drain_alerts();
                }
            }
            cur_sec = s;
        }
        let row = secs.entry(s).or_default();
        let t = Instant::now();
        let m = at.div_euclid(SEC) * SEC;
        if m > last_mark {
            last_mark = m;
            market.apply(FeedItem::Advance(UnixNanos(m)));
        }
        market.apply(FeedItem::Event(e));
        let us = ms(t.elapsed());
        if let Some(due) = due_at {
            // The event's receive stamp -> the ingest done with it: what `socket_to_done` records,
            // kept per event so a window (the open, the minutes around a clock job) can be read
            // on its own (`BENCH_EVENTS`).
            let done = (crate::observe::wall_now() - due).max(0) / 1_000;
            per_event.push((at.div_euclid(SEC) as u32, done.min(u32::MAX as i64) as u32));
        }
        row.events += 1;
        row.apply_us += us;
        row.apply_max_us = row.apply_max_us.max(us);
        n += 1;
    }
    // With lanes, the last items may still be on a lane: a reader's hold waits for them.
    let _ = market.0.core().seq;
    let played = play.elapsed().as_secs_f64();
    eprintln!(
        "bench: played {n} events in {played:.1}s ({:.0} events/s, everything included)",
        n as f64 / played
    );
    eprintln!(
        "bench: per-event apply {}; clock advance {}; decide {}",
        market.0.latency.apply.take(),
        market.0.latency.advance.take(),
        market.0.latency.decide.take()
    );
    if pace {
        eprintln!(
            "bench: paced 1x: socket -> ingest start {}; socket -> ingest done {}",
            market.0.latency.socket_to_apply.take(),
            market.0.latency.socket_to_done.take()
        );
    }
    if let Some(l) = market.0.lanes.get() {
        let holds = l.holds.load(std::sync::atomic::Ordering::Relaxed);
        let wait = l.hold_wait_ns.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6;
        eprintln!(
            "bench: lanes: {} -> board lane done {}; -> context lane done {}; {holds} holds, {wait:.0} ms waiting to park ({:.3} ms each)",
            if pace { "socket" } else { "ingest start" },
            market.0.latency.board_lane.take(),
            market.0.latency.context_lane.take(),
            wait / holds.max(1) as f64
        );
    }
    if let Some(l) = market.0.lanes.get() {
        eprintln!("bench: holds by call site (costliest first):");
        for (at, st) in l.take_sites() {
            eprintln!("  {}", crate::lanes::site_summary(&[(at, st)], 1));
        }
    }
    if let Some(path) = events_out {
        let mut buf = Vec::with_capacity(per_event.len() * 8);
        for (s, us) in &per_event {
            buf.extend_from_slice(&s.to_le_bytes());
            buf.extend_from_slice(&us.to_le_bytes());
        }
        std::fs::write(&path, buf).expect("BENCH_EVENTS");
    }
    if let Some(d) = digest.take() {
        d.finish(&market);
    }

    let mut f = std::fs::File::create(&out).expect("csv");
    writeln!(
        f,
        "et,events,apply_ms,apply_max_ms,decide_ms,tick_ms,detect_ms,busy_ms"
    )
    .unwrap();
    let mut worst: Vec<(u64, String)> = Vec::new();
    for (s, r) in &secs {
        let t = chrono::DateTime::from_timestamp(*s, 0)
            .unwrap()
            .with_timezone(&New_York)
            .format("%H:%M:%S")
            .to_string();
        let busy = r.apply_us + r.decide_us + r.tick_us + r.detect_us;
        let line = format!(
            "{t},{},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1}",
            r.events,
            r.apply_us as f64 / 1e3,
            r.apply_max_us as f64 / 1e3,
            r.decide_us as f64 / 1e3,
            r.tick_us as f64 / 1e3,
            r.detect_us as f64 / 1e3,
            busy as f64 / 1e3
        );
        writeln!(f, "{line}").unwrap();
        worst.push((busy, line));
    }
    worst.sort_by_key(|a| std::cmp::Reverse(a.0));
    eprintln!("bench: worst seconds (et,events,apply,apply_max,decide,tick,detect,busy ms):");
    for (_, l) in worst.iter().take(25) {
        eprintln!("  {l}");
    }
}

/// Exchange → our socket, from a recording (manual): every recorded event carries its SIP
/// timestamp (`event_ts`, the trade's own `t`) and the wall time our reader read its frame
/// (`receive_ts`). Their difference is SIP → Alpaca → network → our socket, plus the VPS clock's
/// NTP error (timesyncd, low ms). Reported per ET window and event kind as p50/p95/p99/max ms.
///
/// ```text
/// BENCH_FEED=<root holding <day>/live/*.swa> BENCH_DAY=2026-12-01
/// cargo test -p stockwatcher-server --release receive_latency -- --ignored --nocapture
/// ```
#[cfg(test)]
#[test]
#[ignore = "manual: reads a recorded day; see the docs"]
fn receive_latency() {
    let (Some(feed_root), Some(day)) = (env("BENCH_FEED"), env("BENCH_DAY")) else {
        eprintln!("set BENCH_FEED and BENCH_DAY");
        return;
    };
    let day: NaiveDate = day.parse().expect("BENCH_DAY");
    let feed = Archive::new(ArchiveConfig {
        root: feed_root.into(),
        ..ArchiveConfig::default()
    });
    let windows: [(&str, &str, &str); 6] = [
        ("pre 04:00-09:30", "04:00", "09:30"),
        ("open 09:30-09:35", "09:30", "09:35"),
        ("mid 11:00-14:00", "11:00", "14:00"),
        ("close 15:55-16:01", "15:55", "16:01"),
        ("close 15:59-16:00", "15:59", "16:00"),
        ("post 16:01-20:00", "16:01", "20:00"),
    ];
    let bounds: Vec<(i64, i64)> = windows
        .iter()
        .map(|(_, a, b)| (et_ns(day, a), et_ns(day, b)))
        .collect();
    // [window][kind] → sampled latencies in µs (every event; a full day is ~10^8, kept as i32).
    let mut lat: Vec<[Vec<i32>; 4]> = (0..windows.len()).map(|_| Default::default()).collect();
    let (dir, live) = day_dir(&feed, day);
    let mut n = 0u64;
    for e in std::fs::read_dir(&dir).expect("feed live dir").flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(sym) = name.strip_suffix(".swa") else {
            continue;
        };
        let Ok(r) = day_reader(&feed, day, sym, live) else {
            continue;
        };
        for ev in r {
            let Ok(ev) = ev else { break };
            let ev = ev.event;
            let (kind, recv) = match &ev {
                // FINRA TRF prints (venue D) are reported up to 10 s after the trade by rule;
                // the lit venues' prints show the transport.
                MarketEvent::Trade(t) if t.exchange == "D" => (3, t.receive_ts),
                MarketEvent::Trade(t) => (0, t.receive_ts),
                MarketEvent::Quote(q) => (1, q.receive_ts),
                MarketEvent::Status(s) => (2, s.receive_ts),
                _ => continue,
            };
            let Some(recv) = recv else { continue };
            let at = recv.0;
            let us = ((at - ev.event_ts().0) / 1_000).clamp(i32::MIN as i64, i32::MAX as i64);
            for (w, (a, b)) in bounds.iter().enumerate() {
                if at >= *a && at < *b {
                    lat[w][kind].push(us as i32);
                }
            }
            n += 1;
        }
    }
    eprintln!("receive latency {day}: {n} events (SIP t → our socket read, ms)");
    for (w, (name, _, _)) in windows.iter().enumerate() {
        for (k, kname) in ["lit", "quote", "status", "trf"].iter().enumerate() {
            let v = &mut lat[w][k];
            if v.is_empty() {
                continue;
            }
            v.sort_unstable();
            let p = |q: f64| v[((v.len() as f64 * q) as usize).min(v.len() - 1)] as f64 / 1e3;
            eprintln!(
                "  {name:18} {kname:6} n={:>9} p50={:>8.1} p95={:>8.1} p99={:>8.1} max={:>9.1}",
                v.len(),
                p(0.5),
                p(0.95),
                p(0.99),
                *v.last().unwrap() as f64 / 1e3
            );
        }
    }
}
