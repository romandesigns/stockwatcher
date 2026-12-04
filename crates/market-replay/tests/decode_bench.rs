//! Manual bench: how long the replay's own half of a day switch takes (open every symbol file,
//! decode, k-way merge) up to the configured start, with no consumer. The rest of a rebuild is the
//! market applying the events (crates/server).
//!
//! ```text
//! BENCH_ARCHIVE=<archive root> BENCH_DAY=2026-11-25 BENCH_TO=09:30
//! cargo test -p market-replay --release --test decode_bench -- --ignored --nocapture
//! ```

use market_archive::{Archive, ArchiveConfig};
use market_replay::source::{ArchiveDaySource, EventSource};
use market_replay::{FeedItem, ReplayCore};
use std::sync::Arc;
use std::time::Instant;

#[test]
#[ignore = "manual bench on a real archive"]
fn decode_to_start() {
    let root = std::env::var("BENCH_ARCHIVE").expect("BENCH_ARCHIVE");
    let day: chrono::NaiveDate = std::env::var("BENCH_DAY")
        .expect("BENCH_DAY")
        .parse()
        .unwrap();
    let to = std::env::var("BENCH_TO").unwrap_or_else(|_| "09:30".into());
    let (h, m) = to.split_once(':').unwrap();
    let until =
        market_events::session::et(day, h.parse().unwrap(), m.parse().unwrap(), 0, 0).unwrap();
    let a = Archive::new(ArchiveConfig {
        root: root.into(),
        retention_days: 0,
        min_free_bytes: 0,
    });
    let t0 = Instant::now();
    let src: Arc<dyn EventSource> = Arc::new(ArchiveDaySource::new(a, day).unwrap());
    let mut core = ReplayCore::new(src, market_replay::marks::DEFAULT_MARK_STEP_NS).unwrap();
    let opened = t0.elapsed();
    let mut out = Vec::with_capacity(4096);
    let mut events = 0u64;
    loop {
        out.clear();
        let reached = core.advance(until, 2048, &mut out).unwrap();
        events += out
            .iter()
            .filter(|i| matches!(i, FeedItem::Event(_)))
            .count() as u64;
        if reached {
            break;
        }
    }
    let total = t0.elapsed();
    eprintln!(
        "day {day} to {to}: open {} ms, {events} events, total {} ms, {:.0} ev/s",
        opened.as_millis(),
        total.as_millis(),
        events as f64 / total.as_secs_f64()
    );
}
