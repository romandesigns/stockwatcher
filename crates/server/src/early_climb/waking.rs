//! wk-1's rule ("waking up", owner 2026-12-28): a stock that was flat for a long stretch and is
//! now climbing GRADUALLY, with its volume building under the climb. No dependency on the
//! server. Fixed rules, no model: every number was chosen on 84 sessions of 2021-10..2024-06.
//!
//! Decided once a minute, on one-minute bars (a quiet minute keeps the last price):
//! - **flat**: for some climb length `f` in [`CLIMBS`], the [`FLAT`] minutes before it closed
//!   within [`WIDTH`] (5th to 95th percentile, so one odd print does not matter) and traded in at
//!   least [`ACTIVE`] of them;
//! - **climbing**: now [`RISE`] above the flat range's top and near its 15-minute high;
//! - **gradually**: no 3 minutes hold more than [`STEP`] of the climb;
//! - **on volume**: at least [`VOLUME`] times the flat stretch's dollars a minute, and the climb's
//!   second half at least [`BUILD`] times its first, its last [`TAIL`] minutes at least its
//!   average (volume that came and went is not support).

use std::collections::VecDeque;
use std::ops::Range;

/// Minutes the stock must have been flat, and how tight.
pub const FLAT: usize = 90;
const WIDTH: f64 = 1.06;
const ACTIVE: usize = 30;
/// The climb lengths tried, minutes, shortest first.
const CLIMBS: [usize; 5] = [20, 30, 45, 60, 90];
const RISE: Range<f64> = 0.05..0.15;
const STEP: f64 = 0.5;
const VOLUME: f64 = 3.0;
const BUILD: f64 = 1.25;
const TAIL: usize = 10;
/// Dollars in the climb, and in the last 15 minutes.
const CLIMB_DOLLARS: f64 = 50_000.0;
const NOW_DOLLARS: f64 = 30_000.0;
/// A stock fires at most once in this many minutes.
const REFRACTORY: i64 = 180;
/// Minutes after 04:00 ET a fire may happen until (19:30).
const LAST: i64 = 930;
/// Minutes looked back over, the current one included.
const SPAN: usize = FLAT + 90 + 1;

#[derive(Clone, Copy, Debug, Default)]
struct Minute {
    /// Minutes since 04:00 ET.
    m: i64,
    /// Close and high; 0: no print moved the price.
    c: f64,
    h: f64,
    d: f64,
    n: u32,
    last: i64,
}

/// A moment the rule fires.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wake {
    /// The minute's end, in minutes since 04:00 ET.
    pub end: i64,
    pub price: f64,
    /// Above the flat range's top (0.06 = +6 %), over how many minutes.
    pub rise: f64,
    pub minutes: usize,
    /// Dollars a minute in the climb over the flat stretch's.
    pub volume: f64,
    pub dollars: f64,
}

/// One stock's day.
#[derive(Debug, Default)]
pub struct Sym {
    bars: VecDeque<Minute>,
    /// Bars at the front that are already decided.
    done: usize,
    /// The first minute with a price.
    first: Option<i64>,
    last_fire: Option<i64>,
}

impl Sym {
    /// One print, `s` seconds after 04:00 ET. A print for a decided minute is dropped.
    pub fn apply(&mut self, s: i64, ns: i64, px: f64, size: f64, ohlc: bool, vol: bool) {
        let m = s.div_euclid(60);
        let mut i = self.bars.len();
        while i > self.done && self.bars[i - 1].m > m {
            i -= 1;
        }
        if i > 0 && self.bars[i - 1].m >= m {
            if i <= self.done {
                return;
            }
            i -= 1;
        } else {
            self.bars.insert(
                i,
                Minute {
                    m,
                    ..Minute::default()
                },
            );
        }
        let b = &mut self.bars[i];
        if ohlc {
            b.h = b.h.max(px);
            if b.c == 0.0 || ns >= b.last {
                (b.c, b.last) = (px, ns);
            }
        }
        if vol && size > 0.0 {
            b.d += px * size;
            b.n += 1;
        }
    }

    pub fn pending(&self) -> bool {
        self.done < self.bars.len()
    }

    /// Decides every minute that ended at or before `now` (seconds after 04:00 ET), in order.
    pub fn decide(&mut self, now: i64, mut on: impl FnMut(Wake)) {
        while self.done < self.bars.len() && (self.bars[self.done].m + 1) * 60 <= now {
            let i = self.done;
            self.done += 1;
            let m = self.bars[i].m;
            if self.bars[i].c > 0.0 {
                self.first.get_or_insert(m);
            }
            if let Some(w) = self.wake(i) {
                self.last_fire = Some(m);
                on(w);
            }
            // One bar at or before the window's start stays: its price carries into the window.
            while self.done > 1 && self.bars[1].m <= m + 1 - SPAN as i64 && self.bars[1].c > 0.0 {
                self.bars.pop_front();
                self.done -= 1;
            }
        }
    }

    fn wake(&self, i: usize) -> Option<Wake> {
        let x = self.bars[i];
        let first = self.first?;
        if x.n == 0
            || x.m >= LAST
            || x.m < first + (FLAT + CLIMBS[0]) as i64
            || self.last_fire.is_some_and(|l| x.m - l < REFRACTORY)
        {
            return None;
        }
        // Cheap first: near the 15-minute high, on real money.
        let (mut hi, mut d15, mut c, mut edge) = (0f64, 0f64, x.c, false);
        for z in self.bars.range(..=i).rev() {
            if c == 0.0 {
                c = z.c;
            }
            if x.m - z.m > 15 {
                // The last price before the window stands for a quiet first minute.
                if z.c > 0.0 {
                    if !edge {
                        hi = hi.max(z.c);
                    }
                    break;
                }
                continue;
            }
            edge |= x.m - z.m == 15 && z.c > 0.0;
            if z.m < x.m {
                hi = hi.max(z.h);
            }
            if x.m - z.m < 15 {
                d15 += z.d;
            }
        }
        if !(0.1..=25.0).contains(&c) || d15 < NOW_DOLLARS || c < 0.995 * hi {
            return None;
        }
        // Dense minutes, `x` last: price carried over quiet minutes, dollars, whether it traded.
        let start = x.m + 1 - SPAN as i64;
        let (mut px, mut d, mut on) = ([0f64; SPAN], [0f64; SPAN], [false; SPAN]);
        let mut before = 0.0;
        for z in self.bars.range(..=i) {
            if z.m < start {
                if z.c > 0.0 {
                    before = z.c;
                }
                continue;
            }
            let k = (z.m - start) as usize;
            (px[k], d[k], on[k]) = (z.c, z.d, z.n > 0);
        }
        for p in &mut px {
            if *p == 0.0 {
                *p = before;
            }
            before = *p;
        }
        let t = SPAN - 1;
        for f in CLIMBS {
            let e = t - f;
            let flat = e - FLAT..e;
            if start + (flat.start as i64) < first {
                break;
            }
            if on[flat.clone()].iter().filter(|a| **a).count() < ACTIVE {
                continue;
            }
            let mut w = [0f64; FLAT];
            w.copy_from_slice(&px[flat.clone()]);
            w.sort_unstable_by(f64::total_cmp);
            let (lo, top) = (w[4], w[85]);
            let rise = c / top - 1.0;
            if lo <= 0.0 || top / lo > WIDTH || !RISE.contains(&rise) {
                continue;
            }
            let dollars: f64 = d[e..=t].iter().sum();
            let half: f64 = d[(t + e).div_ceil(2)..=t].iter().sum();
            let volume = dollars / f as f64 / (d[flat].iter().sum::<f64>() / FLAT as f64).max(1.0);
            if dollars < CLIMB_DOLLARS
                || volume < VOLUME
                || half < BUILD * (dollars - half).max(1.0)
                || d[t + 1 - TAIL..=t].iter().sum::<f64>() / (TAIL as f64) < dollars / f as f64
            {
                continue;
            }
            // From the flat stretch's last minutes on: a jump that starts the climb counts too.
            let step = (e..=t).map(|k| px[k] - px[k - 3]).fold(0.0, f64::max);
            if step > STEP * (c - top) {
                continue;
            }
            return Some(Wake {
                end: x.m + 1,
                price: c,
                rise,
                minutes: f,
                volume,
                dollars,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `(price, dollars)` a minute from 04:00, one print each; the fires.
    fn run(day: &[(f64, f64)]) -> Vec<Wake> {
        let (mut s, mut out) = (Sym::default(), Vec::new());
        for (m, &(p, d)) in day.iter().enumerate() {
            if d > 0.0 {
                let at = m as i64 * 60 + 30;
                s.apply(at, at, p, d / p, true, true);
            }
            s.decide((m as i64 + 1) * 60, |w| out.push(w));
        }
        out
    }

    /// `flat` minutes at $2.00-2.02, then `up` minutes rising to +8 %, volume from `v0` to `v1`.
    fn day(flat: usize, up: usize, v0: f64, v1: f64) -> Vec<(f64, f64)> {
        let mut v: Vec<_> = (0..flat)
            .map(|k| (2.0 + 0.02 * (k % 2) as f64, 800.0))
            .collect();
        v.extend((1..=up).map(|k| {
            let q = k as f64 / up as f64;
            (2.02 * (1.0 + 0.08 * q), v0 + (v1 - v0) * q)
        }));
        v
    }

    #[test]
    fn a_long_flat_stretch_then_a_gradual_climb_on_building_volume_fires_once() {
        let w = run(&day(150, 60, 2_000.0, 9_000.0));
        assert_eq!(w.len(), 1, "{w:?}");
        assert!((0.05..0.07).contains(&w[0].rise) && w[0].volume >= VOLUME);
    }

    #[test]
    fn what_is_missing_keeps_it_silent() {
        assert!(
            run(&day(60, 60, 2_000.0, 9_000.0)).is_empty(),
            "not flat for long"
        );
        assert!(run(&day(150, 60, 900.0, 1_500.0)).is_empty(), "no volume");
        let mut spent = day(150, 60, 20_000.0, 20_000.0);
        spent[165..].iter_mut().for_each(|x| x.1 = 800.0);
        assert!(run(&spent).is_empty(), "volume came and went");
        let mut jump = day(150, 0, 0.0, 0.0);
        jump.extend((0..40).map(|k| {
            (
                2.02 * if k < 20 { 1.0 } else { 1.08 },
                3_000.0 + 400.0 * k as f64,
            )
        }));
        assert!(run(&jump).is_empty(), "one jump is not gradual");
        let wide: Vec<_> = day(150, 60, 2_000.0, 9_000.0)
            .into_iter()
            .enumerate()
            .map(|(k, (p, d))| (if k < 150 && k % 20 < 10 { p * 0.92 } else { p }, d))
            .collect();
        assert!(run(&wide).is_empty(), "not flat");
    }

    #[test]
    fn a_whole_day_at_once_decides_the_same_as_minute_by_minute() {
        let v = day(200, 60, 2_000.0, 9_000.0);
        let mut s = Sym::default();
        for (m, &(p, d)) in v.iter().enumerate() {
            let at = m as i64 * 60 + 30;
            s.apply(at, at, p, d / p, true, true);
        }
        let mut out = Vec::new();
        s.decide(v.len() as i64 * 60, |w| out.push(w));
        assert_eq!(out, run(&v));
        assert_eq!(out.len(), 1);
        assert!(s.bars.len() <= SPAN + 1, "old minutes are dropped");
    }
}
