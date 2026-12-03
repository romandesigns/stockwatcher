//! The live latency budget (low-latency program, 2026-12-01): lock-free histograms of the
//! stages between our socket and a decision, summarised to the log once a minute.
//!
//! The owner's requirement is a reaction time as close to the market's as physically possible.
//! Before this, the only per-stage figures were the push ledger (`alerts::ledger`, `pushed`:
//! decided → queued → Expo) and the recorder's receive stamps; nothing measured the ingest
//! itself, so the open's and the close's backlogs (2026-11-27, 11-30, 12-01) showed up only as
//! alerts arriving 10-30 s late. These stages fill that gap:
//!
//! - `socket_to_apply`: the reader's receive stamp of the frame → the moment the ingest starts
//!   applying the event (reader queue + parser + the event channel: the backlog);
//! - `apply`: one event's apply, core lock wait included (the ingest's own cost);
//! - `advance`: one clock advance under the core lock;
//! - `decide`: one Runners decision pass (`Market::decide_rocket`).
//!
//! **Cost on the hot path:** one `Instant`/wall read already taken by the ingest, a
//! `leading_zeros`, and two relaxed atomic adds into a fixed array. No allocation, no lock.
//! The minute's summary is computed off the ingest (a background task) by swapping every bucket
//! to zero, so the log line is the distribution of that minute only.
//!
//! Buckets are log-linear: 4 per power of two of nanoseconds, so a percentile is reported with
//! at most ~19 % relative error (the bucket's upper bound is printed). That is plenty to tell
//! 30 µs from 3 ms from 3 s, which is the question.

use std::sync::atomic::{AtomicU64, Ordering};

const SUB: u32 = 2; // 2 bits = 4 sub-buckets per octave
const BUCKETS: usize = 64 << SUB;

/// One stage's histogram (nanoseconds).
pub struct Hist {
    b: [AtomicU64; BUCKETS],
    max: AtomicU64,
}

impl Default for Hist {
    fn default() -> Self {
        Hist {
            b: std::array::from_fn(|_| AtomicU64::new(0)),
            max: AtomicU64::new(0),
        }
    }
}

fn index(v: u64) -> usize {
    if v < (1 << SUB) {
        return v as usize;
    }
    let top = 63 - v.leading_zeros(); // >= SUB
    let sub = (v >> (top - SUB)) & ((1 << SUB) - 1);
    (((top - SUB + 1) << SUB) as u64 + sub) as usize
}

/// The largest value bucket `i` holds (inclusive).
fn upper(i: usize) -> u64 {
    if i < (1 << SUB) {
        return i as u64;
    }
    let octave = (i >> SUB) as u32 + SUB - 1;
    let sub = (i & ((1 << SUB) - 1)) as u64;
    let base = 1u64 << octave;
    let step = base >> SUB;
    base + (sub + 1) * step - 1
}

/// A minute's distribution, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub n: u64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "n={} p50={:.3} p95={:.3} p99={:.3} max={:.3}",
            self.n, self.p50_ms, self.p95_ms, self.p99_ms, self.max_ms
        )
    }
}

impl Hist {
    /// Records one sample. Negative values (a clock step) count as zero.
    #[inline]
    pub fn record(&self, ns: i64) {
        let v = ns.max(0) as u64;
        self.b[index(v).min(BUCKETS - 1)].fetch_add(1, Ordering::Relaxed);
        self.max.fetch_max(v, Ordering::Relaxed);
    }

    /// The distribution since the last take, and starts a new one.
    pub fn take(&self) -> Summary {
        let counts: Vec<u64> = self
            .b
            .iter()
            .map(|c| c.swap(0, Ordering::Relaxed))
            .collect();
        let max = self.max.swap(0, Ordering::Relaxed);
        let n: u64 = counts.iter().sum();
        if n == 0 {
            return Summary::default();
        }
        let at = |q: f64| {
            let want = ((n as f64) * q).ceil().max(1.0) as u64;
            let mut seen = 0;
            for (i, c) in counts.iter().enumerate() {
                seen += c;
                if seen >= want {
                    return upper(i).min(max);
                }
            }
            max
        };
        let ms = |v: u64| v as f64 / 1e6;
        Summary {
            n,
            p50_ms: ms(at(0.50)),
            p95_ms: ms(at(0.95)),
            p99_ms: ms(at(0.99)),
            max_ms: ms(max),
        }
    }
}

/// Every live stage (module docs).
#[derive(Default)]
pub struct Budget {
    pub socket_to_apply: Hist,
    pub apply: Hist,
    pub advance: Hist,
    pub decide: Hist,
    /// The reader's receive stamp → the ingest done with the event (its charts, quotes and alert
    /// inputs are out): `socket_to_apply` plus `apply`, per event. Single-threaded this is when
    /// every board has the event too.
    pub socket_to_done: Hist,
    /// With `INGEST_LANES` (`crate::lanes`): the reader's receive stamp (or, without one, the
    /// ingest starting the event) → the board lane done with the print: when the Runners board,
    /// the Halt watcher, the shelves, rw-mp5-1 and HOD have it.
    pub board_lane: Hist,
    /// With `INGEST_LANES`: the same, to the context lane done with it, its detection capture
    /// included (the Ross and Detection Panels have it).
    pub context_lane: Hist,
}

impl Budget {
    /// Logs the minute's distributions (`latency budget`), skipping a minute with no events.
    pub fn log_minute(&self) {
        let (s, a, adv, d) = (
            self.socket_to_apply.take(),
            self.apply.take(),
            self.advance.take(),
            self.decide.take(),
        );
        if s.n == 0 && a.n == 0 {
            return;
        }
        let done = self.socket_to_done.take();
        let (bl, cl) = (self.board_lane.take(), self.context_lane.take());
        if bl.n > 0 || cl.n > 0 {
            tracing::info!(
                socket_to_done = %done,
                board_lane = %bl,
                context_lane = %cl,
                board_lane_p99_ms = bl.p99_ms,
                context_lane_p99_ms = cl.p99_ms,
                "ingest lanes latency (last minute, ms)"
            );
        }
        tracing::info!(
            socket_to_apply = %s,
            apply = %a,
            advance = %adv,
            decide = %d,
            socket_to_apply_p99_ms = s.p99_ms,
            apply_p99_ms = a.p99_ms,
            "latency budget (last minute, ms)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_are_monotonic_and_bound_their_values() {
        let mut last = 0;
        for i in 0..BUCKETS - 8 {
            let u = upper(i);
            assert!(u >= last, "bucket {i}");
            last = u;
        }
        for v in [0u64, 1, 3, 4, 5, 7, 8, 1000, 33_000, 1 << 40, u64::MAX >> 2] {
            let i = index(v);
            assert!(upper(i) >= v, "{v} above its bucket {i}");
            if i > 0 {
                assert!(upper(i - 1) < v, "{v} belongs lower than {i}");
            }
        }
    }

    #[test]
    fn percentiles_within_a_bucket_and_reset() {
        let h = Hist::default();
        for us in 1..=1000 {
            h.record(us * 1000);
        }
        let s = h.take();
        assert_eq!(s.n, 1000);
        assert!((s.p50_ms - 0.5).abs() / 0.5 < 0.2, "{s}");
        assert!((s.p99_ms - 0.99).abs() / 0.99 < 0.2, "{s}");
        assert_eq!(s.max_ms, 1.0);
        assert_eq!(h.take().n, 0, "take resets");
        h.record(-5);
        assert_eq!(h.take().max_ms, 0.0);
    }
}
