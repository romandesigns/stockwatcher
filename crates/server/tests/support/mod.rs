//! What the whole-fixture-day tests share (`restart_restore.rs`, `live_history.rs`): the fixture
//! day, generated once per test process, and waits that fail on a stall rather than on a total
//! time.
//!
//! Why the waits are stall-based (2026-11-27): each of these tests plays a ~73,570-event fixture
//! day through a live market. That is CPU work: about 8 s of it for one run in a debug build on a
//! fast desktop, several times that on a two-core CI runner sharing its cores with the other tests
//! of the file. A total-time budget on CPU-bound work is a claim about the machine, not about the
//! code: 30 s failed twice in a row on CI, and 120 s only moved the line. A stall is a claim about
//! the code: if the market stops making progress (no event taken, no history load finished, no
//! event recorded) for [`STALL`], something is stuck, on any machine. A starved run keeps making
//! progress, only slowly, so it never fails for being slow. [`CEILING`] keeps a livelock from
//! running into the CI job's own 20-minute limit without a message.
//!
//! Each test binary includes this module with `mod support;` and uses only part of it.
#![allow(dead_code)]

use std::fmt::Debug;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use market_archive::{Archive, ArchiveConfig};
use market_events::{MarketEvent, UnixNanos};
use market_replay::{ArchiveDaySource, EventSource as _, Merger};
use stockwatcher_server::Market;

/// No progress for this long fails a wait.
pub const STALL: Duration = Duration::from_secs(60);
/// No wait takes longer than this, progress or not.
pub const CEILING: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(10);

/// The fixture's trading day.
pub fn day() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 10, 15).expect("valid")
}

pub fn et(h: u32, m: u32) -> UnixNanos {
    market_events::session::et(day(), h, m, 0, 0).expect("valid")
}

/// The fixture's symbols (seed 7).
pub const SYMS: [&str; 2] = ["SMPL", "FXMD"];

pub fn archive(root: &Path) -> Archive {
    Archive::new(ArchiveConfig {
        root: root.to_path_buf(),
        retention_days: 0,
        min_free_bytes: 0,
    })
}

/// The fixture day in delivery order, stamped with the delivery time as the receive time, as the
/// live provider stamps them. Built once per process (it is deterministic, and building it was
/// about 2 s of each test's CPU in a debug build) and copied to each caller.
pub fn fixture_events() -> Vec<MarketEvent> {
    static EVENTS: OnceLock<Vec<MarketEvent>> = OnceLock::new();
    EVENTS
        .get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let a = archive(tmp.path());
            let syms: Vec<String> = SYMS.iter().map(|s| s.to_string()).collect();
            market_archive::fixture::write_fixture_day(&a, day(), &syms, 7).expect("fixture");
            let source = ArchiveDaySource::new(a, day()).expect("source");
            let mut m = Merger::new(source.open().expect("open"));
            let mut out = Vec::new();
            while let Some((d, mut e)) = m.pop() {
                let r = Some(UnixNanos(d));
                match &mut e {
                    MarketEvent::Trade(t) => t.receive_ts = r,
                    MarketEvent::Quote(q) => q.receive_ts = r,
                    MarketEvent::Correction(c) => c.receive_ts = r,
                    MarketEvent::Cancel(c) => c.receive_ts = r,
                    MarketEvent::Status(s) => s.receive_ts = r,
                }
                out.push(e);
            }
            out
        })
        .clone()
}

/// A stall watchdog: [`Stall::check`] fails once the progress value has not changed for
/// [`STALL`], or once [`CEILING`] has passed.
pub struct Stall<P> {
    what: String,
    started: Instant,
    moved: Instant,
    last: Option<P>,
}

impl<P: PartialEq + Debug> Stall<P> {
    pub fn new(what: &str) -> Self {
        let now = Instant::now();
        Stall {
            what: what.to_string(),
            started: now,
            moved: now,
            last: None,
        }
    }

    pub fn check(&mut self, progress: P) {
        let now = Instant::now();
        if self.last.as_ref() != Some(&progress) {
            self.last = Some(progress);
            self.moved = now;
        }
        assert!(
            now.duration_since(self.moved) < STALL,
            "never: {} (no progress for {STALL:?}, stuck at {:?})",
            self.what,
            self.last
        );
        assert!(
            now.duration_since(self.started) < CEILING,
            "never: {} (still moving after {CEILING:?}, at {:?})",
            self.what,
            self.last
        );
    }
}

/// Waits for `done`, failing only when `progress` stops moving ([`Stall`]).
pub async fn wait_for<P: PartialEq + Debug>(
    what: &str,
    progress: impl Fn() -> P,
    done: impl Fn() -> bool,
) {
    let mut stall = Stall::new(what);
    while !done() {
        stall.check(progress());
        tokio::time::sleep(POLL).await;
    }
}

/// What a live market's progress is made of: events taken, its run state, symbols whose history
/// is still to load.
pub fn progress(m: &Market) -> (u64, String, u64) {
    let s = m.state_json();
    (
        s["seq"].as_u64().unwrap_or(0),
        s["status"]["state"].to_string(),
        s["history"]["pending"].as_u64().unwrap_or(0),
    )
}

/// Waits for `done` while `m` makes progress.
pub async fn until(what: &str, m: &Market, done: impl Fn() -> bool) {
    wait_for(what, || progress(m), done).await;
}

/// The events of [`SYMS`] the recording under `root` holds.
pub fn recorded_count(root: &Path) -> usize {
    let a = archive(root);
    SYMS.iter()
        .map(|s| {
            a.live_reader(day(), s, None)
                .map(|r| r.map_while(Result::ok).count())
                .unwrap_or(0)
        })
        .sum()
}

/// Waits until `root`'s recording holds at least `n` events of the symbols, while it grows.
/// Each poll decodes the whole recording, so it polls ten times less often than [`until`].
pub async fn recorded_in(root: &Path, n: usize) -> usize {
    let mut stall = Stall::new(&format!(
        "the recording reached {n} events (did the recorder drop?)"
    ));
    loop {
        let have = recorded_count(root);
        if have >= n {
            return have;
        }
        stall.check(have);
        tokio::time::sleep(POLL * 10).await;
    }
}
