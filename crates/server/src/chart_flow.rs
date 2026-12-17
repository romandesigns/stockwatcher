//! Coalesced chart frames and the tape opt-in (`chart.coalesce.v1`), per connection.
//!
//! **Why.** The market broadcasts one `tape.trade`, one `chart.update` and one `chart.indicator`
//! per print. At a busy open that is hundreds to thousands of frames a second to a phone with
//! four charts, each one parsed and folded into its store on the JS thread, while the screen
//! draws at most once a display frame. Measured with tools/latency/ws-traffic.ts, four charts on
//! the four busiest in-band movers, the first 5 minutes at 1x: 2,074 frames/s and 528 KB/s on
//! average on 2025-01-08 (the busiest open on record), 1,471 and 371 on 2024-05-14. With
//! `coalesce: 150` and the trade rows off: 52 and 17 KB, 46 and 14 KB.
//!
//! **What a client asks for** (only after `welcome.features` lists [`FEATURE`]):
//!
//! - `coalesce: <ms>` on `chart.subscribe`: the slot's candle, indicator and levels frames are
//!   held for at most that long and go out merged. Absent or 0 = one frame per change, exactly as
//!   before the feature: such a slot never reaches this module.
//! - `tape: false` on `chart.subscribe`: no trade rows for the slot. `chart.tape.set {id?, tape}`
//!   switches them; turning them on answers with the recent rows. Absent = rows, as before. A
//!   coalesced slot with rows gets them as `tape.batch {symbol, recent?, rows: [tape.trade]}`:
//!   every row, in order, each exactly the `tape.trade` it replaces; `recent: true` marks the
//!   rows of a snapshot (they replace the client's list instead of adding to it).
//!
//! **What is merged, and why the state at each flush is the per-print state.** A client's
//! [`ChartStore`](../../../packages/chart-core/src/store.ts) folds these frames:
//!
//! - candles upsert by `t`, so only the last `chart.update` of a bar counts, *as long as no
//!   `chart.remove` or `chart.gap` came between two of them* (a candle also splits a gap that
//!   covers it, so reordering it past one is not the same). [`Coalescer::chart`] therefore
//!   replaces a held candle only when nothing but candles followed it, and otherwise appends;
//! - profile rows are absolute bin totals. The bins touched by every merged frame are collected
//!   per session and read from the engine once, at the flush, with the profile's total, POC and
//!   value area ([`crate::profile_frames`]: the same read the per-print frames get, which is
//!   likewise taken on the way out). They ride on the session's last frame;
//! - indicator points upsert per bar and key and are dropped by `removed`
//!   ([`crate::indicators::Increment::merge`]);
//! - `chart.levels` is a whole state: the last one wins.
//!
//! Halts, LULD points, zones (at most one a second), snapshots and every non-chart frame are
//! never held. Nothing here is upstream of a decision: alerts are computed in the market before
//! the broadcast this module reads from.
//!
//! **Timing.** A frame that arrives when nothing was sent for a whole interval goes out after
//! [`SETTLE`] (its print's other frames are right behind it), so a quiet stock's price is as
//! prompt as without the feature; under load there is one flush per interval.

use std::time::Duration;

use chart_engine::Timeframe;
use chart_engine::wire::{ChartUpdate, ProfileRow};
use market_events::Price;
use tokio::time::Instant;

use crate::chart_context::LevelsKey;
use crate::indicators::{ChartKey, Increment};
use crate::market::Market;

/// The `welcome.features` entry: a client sends `coalesce`, `tape` and `chart.tape.set` only when
/// it sees it. An older server ignores the two fields (per print, with rows) and would refuse the
/// message.
pub const FEATURE: &str = "chart.coalesce.v1";

/// The bounds of `coalesce` (ms). Below the first the timer would cost more than it saves; past
/// the second a chart visibly lags.
pub const MIN_MS: u32 = 50;
pub const MAX_MS: u32 = 1000;

/// How long the first frame after a quiet spell waits for the rest of its print.
const SETTLE: Duration = Duration::from_millis(10);

/// `coalesce` as a client sent it: `None` = per print.
pub fn interval(ms: Option<u32>) -> Option<Duration> {
    ms.filter(|&n| n > 0)
        .map(|n| Duration::from_millis(n.clamp(MIN_MS, MAX_MS) as u64))
}

/// `tape.batch` (module docs). `rows` are finished `tape.trade` frames.
pub fn tape_batch(symbol: &str, recent: bool, rows: &[String]) -> String {
    let mut out = String::with_capacity(64 + rows.iter().map(|r| r.len() + 1).sum::<usize>());
    out.push_str(r#"{"type":"tape.batch","symbol":"#);
    out.push_str(&serde_json::to_string(symbol).expect("a string serializes"));
    if recent {
        out.push_str(r#","recent":true"#);
    }
    out.push_str(r#","rows":["#);
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r);
    }
    out.push_str("]}");
    out
}

/// The held candle frames of one (symbol, timeframe, bin).
#[derive(Debug)]
struct Chart {
    symbol: String,
    timeframe: Timeframe,
    bin: Price,
    /// The newest held change's engine seq: the flush's profile read must be at least as new.
    seq: u64,
    frames: Vec<ChartUpdate>,
    /// Per session, the bins (at the server's default bin) the merged frames touched.
    touched: Vec<(String, Vec<f64>)>,
}

impl Chart {
    fn push(&mut self, update: &ChartUpdate, seq: u64) {
        self.seq = self.seq.max(seq);
        if let Some((session, rows)) = crate::profile_frames::profile_of(update)
            && !rows.is_empty()
        {
            let i = match self.touched.iter().position(|(s, _)| s == session) {
                Some(i) => i,
                None => {
                    self.touched.push((session.to_string(), Vec::new()));
                    self.touched.len() - 1
                }
            };
            let bins = &mut self.touched[i].1;
            for r in rows {
                if !bins.contains(&r.p) {
                    bins.push(r.p);
                }
            }
        }
        let mut u = update.clone();
        // The rows are kept in `touched`; the frames are only their bars until the flush.
        if let Some(rows) = rows_mut(&mut u) {
            rows.clear();
        }
        if let ChartUpdate::Candle(new) = &u {
            // Back over the candles at the end only: past a remove or a gap, the order matters.
            let held = self
                .frames
                .iter_mut()
                .rev()
                .map_while(|f| match f {
                    ChartUpdate::Candle(c) => Some(c),
                    _ => None,
                })
                .find(|c| c.candle.t == new.candle.t);
            if let Some(held) = held {
                *held = new.clone();
                return;
            }
        }
        self.frames.push(u);
    }

    /// The merged frames, with each session's touched bins on its last frame.
    fn frames(mut self) -> (u64, Vec<ChartUpdate>) {
        for (session, bins) in &self.touched {
            let last =
                self.frames.iter_mut().rev().find(|f| {
                    crate::profile_frames::profile_of(f).is_some_and(|(s, _)| s == session)
                });
            if let Some(rows) = last.and_then(rows_mut) {
                // `profile_frames::build` reads the totals itself; only the bins matter here.
                rows.extend(bins.iter().map(|&p| ProfileRow { p, v: 0 }));
            }
        }
        (self.seq, self.frames)
    }
}

fn rows_mut(u: &mut ChartUpdate) -> Option<&mut Vec<ProfileRow>> {
    match u {
        ChartUpdate::Candle(c) => Some(&mut c.profile),
        ChartUpdate::Remove(c) => Some(&mut c.profile),
        ChartUpdate::Gap(c) => Some(&mut c.profile),
        ChartUpdate::Tape(_) | ChartUpdate::Halt(_) | ChartUpdate::Luld(_) => None,
    }
}

/// One connection's held frames (module docs). Empty, and untouched, on a connection that never
/// asked for `coalesce`.
#[derive(Debug, Default)]
pub struct Coalescer {
    charts: Vec<Chart>,
    indicators: Vec<(ChartKey, Increment)>,
    levels: Vec<(LevelsKey, String)>,
    tape: Vec<(String, Vec<String>)>,
    /// When the held frames go out; `None` while nothing is held.
    due: Option<Instant>,
    last: Option<Instant>,
}

impl Coalescer {
    /// When to call [`Coalescer::take`]; `None` while nothing is held.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    pub fn is_empty(&self) -> bool {
        self.due.is_none()
    }

    fn hold(&mut self, every: Duration) {
        self.hold_at(every, Instant::now());
    }

    fn hold_at(&mut self, every: Duration, now: Instant) {
        let at = self
            .last
            .map_or(now, |l| l + every)
            .max(now + SETTLE.min(every));
        self.due = Some(self.due.map_or(at, |d| d.min(at)));
    }

    /// Holds a candle, remove or gap frame of (`symbol`, `timeframe`) for `bin`.
    pub fn chart(
        &mut self,
        symbol: &str,
        timeframe: Timeframe,
        bin: Price,
        seq: u64,
        update: &ChartUpdate,
        every: Duration,
    ) {
        let i = match self
            .charts
            .iter()
            .position(|c| c.symbol == symbol && c.timeframe == timeframe && c.bin == bin)
        {
            Some(i) => i,
            None => {
                self.charts.push(Chart {
                    symbol: symbol.to_string(),
                    timeframe,
                    bin,
                    seq,
                    frames: Vec::new(),
                    touched: Vec::new(),
                });
                self.charts.len() - 1
            }
        };
        self.charts[i].push(update, seq);
        self.hold(every);
    }

    pub fn indicator(&mut self, key: &ChartKey, inc: &Increment, every: Duration) {
        match self.indicators.iter_mut().find(|(k, _)| k == key) {
            Some((_, held)) => held.merge(inc),
            None => self.indicators.push((key.clone(), inc.clone())),
        }
        self.hold(every);
    }

    pub fn levels(&mut self, key: &LevelsKey, json: &str, every: Duration) {
        match self.levels.iter_mut().find(|(k, _)| k == key) {
            Some((_, held)) => *held = json.to_string(),
            None => self.levels.push((key.clone(), json.to_string())),
        }
        self.hold(every);
    }

    /// Holds a trade row (a finished `tape.trade`).
    pub fn tape(&mut self, symbol: &str, row: &str, every: Duration) {
        match self.tape.iter_mut().find(|(s, _)| s == symbol) {
            Some((_, rows)) => rows.push(row.to_string()),
            None => self.tape.push((symbol.to_string(), vec![row.to_string()])),
        }
        self.hold(every);
    }

    /// Everything held, as frames to send in this order: candles, then the values over them, then
    /// the levels and the tape. The candles go first so a client has a bar before its values.
    pub fn take(&mut self, market: &Market) -> Vec<String> {
        if self.due.take().is_none() {
            return Vec::new();
        }
        self.last = Some(Instant::now());
        let mut out = Vec::new();
        for c in std::mem::take(&mut self.charts) {
            let (bin, (seq, frames)) = (c.bin, c.frames());
            for f in &frames {
                out.push(market.chart_frame_at(f, seq, bin));
            }
        }
        for (_, inc) in self.indicators.drain(..) {
            out.push(inc.json());
        }
        out.extend(self.levels.drain(..).map(|(_, json)| json));
        for (symbol, rows) in self.tape.drain(..) {
            out.push(tape_batch(&symbol, false, &rows));
        }
        out
    }

    /// Drops everything held: a fresh snapshot of every chart is about to replace it.
    pub fn clear(&mut self) {
        *self = Coalescer {
            last: self.last,
            ..Coalescer::default()
        };
    }

    /// Drops what is held of one symbol (its charts are about to be resent, or are gone).
    pub fn drop_symbol(&mut self, symbol: &str) {
        self.charts.retain(|c| c.symbol != symbol);
        self.indicators.retain(|(k, _)| k.symbol != symbol);
        self.levels.retain(|(k, _)| k.symbol != symbol);
        self.tape.retain(|(s, _)| s != symbol);
        if self.charts.is_empty()
            && self.indicators.is_empty()
            && self.levels.is_empty()
            && self.tape.is_empty()
        {
            self.due = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chart_engine::wire::{CandleRemove, CandleUpdate, CandleWire};

    const S: &str = "2026-10-15/regular";

    fn candle(t: i64, c: f64, bins: &[f64]) -> ChartUpdate {
        ChartUpdate::Candle(CandleUpdate {
            symbol: "SMPL".into(),
            timeframe: Timeframe::M1,
            session: S.into(),
            candle: CandleWire {
                t,
                t_ns: t * 1_000_000,
                o: 1.0,
                h: 2.0,
                l: 1.0,
                c,
                v: 1,
                n: 1,
                is_final: false,
            },
            profile_bin: 0.01,
            profile: bins.iter().map(|&p| ProfileRow { p, v: 5 }).collect(),
            derived: None,
        })
    }

    fn remove(t: i64) -> ChartUpdate {
        ChartUpdate::Remove(CandleRemove {
            symbol: "SMPL".into(),
            timeframe: Timeframe::M1,
            session: S.into(),
            t,
            t_ns: t * 1_000_000,
            profile_bin: 0.01,
            profile: vec![],
            derived: None,
        })
    }

    fn chart() -> Chart {
        Chart {
            symbol: "SMPL".into(),
            timeframe: Timeframe::M1,
            bin: Price::from_cents(1),
            seq: 0,
            frames: vec![],
            touched: vec![],
        }
    }

    #[test]
    fn the_last_candle_of_a_bar_wins_and_carries_every_touched_bin() {
        let mut c = chart();
        c.push(&candle(0, 1.0, &[1.0]), 1);
        c.push(&candle(0, 1.2, &[1.2, 1.0]), 2);
        c.push(&candle(60_000, 1.3, &[1.3]), 3);
        c.push(&candle(0, 1.1, &[1.1]), 4);
        let (seq, f) = c.frames();
        assert_eq!(seq, 4);
        assert_eq!(f.len(), 2);
        let (ChartUpdate::Candle(a), ChartUpdate::Candle(b)) = (&f[0], &f[1]) else {
            panic!()
        };
        assert_eq!((a.candle.t, a.candle.c), (0, 1.1));
        assert!(a.profile.is_empty());
        assert_eq!((b.candle.t, b.candle.c), (60_000, 1.3));
        let bins: Vec<f64> = b.profile.iter().map(|r| r.p).collect();
        assert_eq!(bins, [1.0, 1.2, 1.3, 1.1]);
    }

    #[test]
    fn a_candle_is_never_merged_across_a_remove() {
        let mut c = chart();
        c.push(&candle(0, 1.0, &[]), 1);
        c.push(&remove(0), 2);
        c.push(&candle(0, 1.5, &[]), 3);
        c.push(&candle(0, 1.6, &[]), 4);
        let (_, f) = c.frames();
        assert_eq!(f.len(), 3, "candle, remove, the last candle");
        assert!(matches!(f[1], ChartUpdate::Remove(_)));
        assert!(matches!(&f[2], ChartUpdate::Candle(c) if c.candle.c == 1.6));
    }

    #[test]
    fn a_tape_batch_holds_the_rows_as_they_were() {
        let rows = [
            r#"{"type":"tape.trade","p":1.0}"#.to_string(),
            r#"{"type":"tape.trade","p":2.0}"#.to_string(),
        ];
        assert_eq!(
            tape_batch("SMPL", false, &rows),
            r#"{"type":"tape.batch","symbol":"SMPL","rows":[{"type":"tape.trade","p":1.0},{"type":"tape.trade","p":2.0}]}"#
        );
        assert_eq!(
            tape_batch("SMPL", true, &[]),
            r#"{"type":"tape.batch","symbol":"SMPL","recent":true,"rows":[]}"#
        );
    }

    #[test]
    fn the_first_frame_is_prompt_and_the_rest_wait_for_the_interval() {
        let every = interval(Some(150)).unwrap();
        let mut c = Coalescer::default();
        assert!(c.is_empty());
        let t0 = Instant::now();
        c.hold_at(every, t0);
        assert_eq!(c.due(), Some(t0 + SETTLE));
        // As `take` leaves it: the next flush is an interval after the last.
        c.due = None;
        c.last = Some(t0);
        c.hold_at(every, t0 + Duration::from_millis(1));
        assert_eq!(c.due(), Some(t0 + every));
        c.hold_at(every, t0 + Duration::from_millis(145));
        assert_eq!(c.due(), Some(t0 + every), "a held flush is never put off");
        c.drop_symbol("SMPL");
        assert!(c.is_empty(), "nothing held, nothing due");
    }

    #[test]
    fn zero_and_absent_mean_per_print() {
        assert_eq!(interval(None), None);
        assert_eq!(interval(Some(0)), None);
        assert_eq!(interval(Some(1)), Some(Duration::from_millis(50)));
        assert_eq!(interval(Some(150)), Some(Duration::from_millis(150)));
        assert_eq!(interval(Some(60_000)), Some(Duration::from_millis(1000)));
    }
}
