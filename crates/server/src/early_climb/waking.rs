//! wk-1's rule ("waking up", owner 2026-12-28): a stock that was flat for a long stretch and is
//! now climbing GRADUALLY, with its volume building under the climb. No dependency on the
//! server. Fixed rules, no model: every number was chosen on 84 sessions of 2021-10..2024-06.
//!
//! Its sudden twin is fb-1 ([`Sym::burst`], owner the same day): a VERY flat stretch, then a burst
//! whose green candles keep coming on growing volume.
//!
//! fl-1 ([`Sym::flag`], owner the same day) is another shape on the same bars: a fast climb (the
//! pole), a short rest that gives back little of it (the flag), then the first close over the
//! rest's high, on volume above the rest's.
//!
//! eb-1 ([`Sym::thin`], owner 2026-12-28 after JEM) is fb-1's shape BEFORE the money: three or more
//! green minutes on a few thousand dollars. fb-1 waits for [`BURST_DOLLARS`], and JEM was up 34 % by
//! then. The flat stretch is measured by its MEDIAN traded minute, because one block in it hides a
//! small burst from the mean. It ends where fb-1 begins, so the two never ring for one minute.
//!
//! Decided once a minute, on one-minute bars (a quiet minute keeps the last price):
//! - **flat**: for some climb length `f` in [`CLIMBS`], the [`FLAT`] minutes before it closed
//!   within [`WIDTH`] (5th to 95th percentile, so one odd print does not matter) and traded in at
//!   least [`ACTIVE`] of them;
//! - **climbing**: now [`RISE`] above the flat range's top and near its 15-minute high;
//! - **gradually**: no 3 minutes hold more than [`STEP`] of the climb;
//! - **on volume**: at least [`VOLUME`] times the flat stretch's dollars a minute, and the climb's
//!   second half at least [`BUILD`] times its first, its last [`TAIL`] minutes at least its
//!   average (volume that came and went is not support), rising steadily rather than in one
//!   spike ([`STEADY`]).

/// fb-1: the flat stretch's width, and in how many of its minutes it traded.
const BURST_WIDTH: f64 = 1.04;
const BURST_ACTIVE: usize = 15;
/// Minutes since it left the range (1 % over its top), at most, and how far above it is now.
const BURST_MINUTES: usize = 10;
const BURST_RISE: std::ops::RangeInclusive<f64> = 0.04..=0.15;
const LEFT: f64 = 1.01;
/// Green minutes: at least this many, and this share of them.
const GREEN: usize = 2;
const GREEN_SHARE: f64 = 0.6;
const BURST_VOLUME: f64 = 5.0;
const BURST_DOLLARS: f64 = 30_000.0;
/// The close is at most this far under the burst's high.
const HOLDS: f64 = 0.985;
const BURST_REFRACTORY: i64 = 60;

/// eb-1: the climb, the green minutes, the dollars so far (at least; [`BURST_DOLLARS`] and over is
/// fb-1's) and each minute's average over the flat stretch's median traded minute.
const THIN_RISE: std::ops::RangeInclusive<f64> = 0.05..=0.15;
const THIN_GREEN: usize = 3;
const THIN_DOLLARS: f64 = 2_000.0;
const THIN_VOLUME: f64 = 3.0;
const THIN_REFRACTORY: i64 = 60;

/// fl-1: the pole's top is the highest high of this many minutes, its bottom the lowest low of the
/// [`POLE_MINUTES`] before the top.
const FLAG_BACK: usize = 30;
const POLE_MINUTES: usize = 10;
const POLE: f64 = 0.15;
const POLE_DOLLARS: f64 = 50_000.0;
/// The flag's minutes, and how much of the pole it gives back at most.
const FLAG_MINUTES: std::ops::RangeInclusive<usize> = 3..=15;
const DIP: f64 = 0.4;
/// The breaking minute's dollars over the flag's average minute: volume confirms the break. (That
/// the flag's own volume dries up was tried too, and scored worse.)
const BREAK_VOLUME: f64 = 1.5;
const FLAG_REFRACTORY: i64 = 30;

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
/// How steadily the volume must rise with the climb ([`rising`]): the owner's condition, volume
/// confirms the candles or there is no alert. A burst has few minutes, so it is asked for less.
const STEADY: f64 = 0.7;
const BURST_STEADY: f64 = 0.3;
/// One minute holds at most this share of a gradual climb's dollars.
const SPIKE: f64 = 0.5;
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
    /// Close, high and low; 0: no print moved the price.
    c: f64,
    h: f64,
    l: f64,
    d: f64,
    n: u32,
    last: i64,
}

/// Which of the four rules fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// wk-1, fb-1, fl-1 and eb-1.
    Wake,
    Burst,
    Flag,
    Thin,
}

/// A moment a rule fires.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wake {
    pub rule: Rule,
    /// The minute's end, in minutes since 04:00 ET.
    pub end: i64,
    pub price: f64,
    /// Above the flat range's top (0.06 = +6 %), over how many minutes. A flag's: the pole's
    /// climb, and the flag's minutes.
    pub rise: f64,
    pub minutes: usize,
    /// Dollars a minute in the climb over the flat stretch's (a flag's: the break over the flag).
    pub volume: f64,
    pub dollars: f64,
    /// The share of the pole a flag gave back; 0 for the others.
    pub dip: f64,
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
    last_burst: Option<i64>,
    last_flag: Option<i64>,
    last_thin: Option<i64>,
}

/// A move out of a very flat stretch, still climbing: what fb-1 and eb-1 both ask for.
struct Shape {
    /// Above the range's top, and the minutes since it left.
    rise: f64,
    minutes: usize,
    green: usize,
    dollars: f64,
    /// Dollars a minute over the flat stretch's mean minute, and over its median traded one.
    over_mean: f64,
    over_median: f64,
}

/// The last [`SPAN`] minutes, the deciding one last: price carried over quiet minutes, highs,
/// lows (a quiet minute's: 0), dollars and whether it traded. `start` is the first one's minute.
struct Dense {
    start: i64,
    px: [f64; SPAN],
    hi: [f64; SPAN],
    lo: [f64; SPAN],
    d: [f64; SPAN],
    on: [bool; SPAN],
}

/// How steadily `v` rises over `parts` equal stretches: the rank correlation of a stretch's volume
/// with its place, 1 when each is larger than the one before, near 0 for one spike or no trend.
fn rising(v: &[f64], parts: usize) -> f64 {
    let k = parts.min(v.len());
    if k < 2 {
        return 0.0;
    }
    let (size, longer) = (v.len() / k, v.len() % k);
    let mut at = 0;
    let mean: Vec<f64> = (0..k)
        .map(|i| {
            let n = size + usize::from(i < longer);
            let m = v[at..at + n].iter().sum::<f64>() / n as f64;
            at += n;
            m
        })
        .collect();
    // Equal stretches share a rank: a quiet stock's many empty minutes are not a trend.
    let mid = (k - 1) as f64 / 2.0;
    let (mut both, mut ranks, mut places) = (0.0, 0.0, 0.0);
    for (i, m) in mean.iter().enumerate() {
        let under = mean.iter().filter(|o| *o < m).count() as f64;
        let same = mean.iter().filter(|o| *o == m).count() as f64 - 1.0;
        let (rank, place) = (under + same / 2.0 - mid, i as f64 - mid);
        both += rank * place;
        ranks += rank * rank;
        places += place * place;
    }
    if ranks > 0.0 {
        both / (ranks * places).sqrt()
    } else {
        0.0
    }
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
            b.l = if b.l == 0.0 { px } else { b.l.min(px) };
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
            if let Some(w) = self.burst(i) {
                self.last_burst = Some(m);
                on(w);
            }
            if let Some(w) = self.thin(i) {
                self.last_thin = Some(m);
                on(w);
            }
            if let Some(w) = self.flag(i) {
                self.last_flag = Some(m);
                on(w);
            }
            // One bar at or before the window's start stays: its price carries into the window.
            while self.done > 1 && self.bars[1].m <= m + 1 - SPAN as i64 && self.bars[1].c > 0.0 {
                self.bars.pop_front();
                self.done -= 1;
            }
        }
    }

    fn dense(&self, i: usize) -> Dense {
        let start = self.bars[i].m + 1 - SPAN as i64;
        let mut z = Dense {
            start,
            px: [0.0; SPAN],
            hi: [0.0; SPAN],
            lo: [0.0; SPAN],
            d: [0.0; SPAN],
            on: [false; SPAN],
        };
        let mut before = 0.0;
        for b in self.bars.range(..=i) {
            if b.m < start {
                if b.c > 0.0 {
                    before = b.c;
                }
                continue;
            }
            let k = (b.m - start) as usize;
            (z.px[k], z.hi[k], z.lo[k]) = (b.c, b.h, b.l);
            (z.d[k], z.on[k]) = (b.d, b.n > 0);
        }
        for p in &mut z.px {
            if *p == 0.0 {
                *p = before;
            }
            before = *p;
        }
        z
    }

    /// fb-1: very flat, then a burst that continues on growing volume.
    fn burst(&self, i: usize) -> Option<Wake> {
        let m = self.bars[i].m;
        if self.last_burst.is_some_and(|l| m - l < BURST_REFRACTORY) {
            return None;
        }
        let s = self.shape(i)?;
        let fires = BURST_RISE.contains(&s.rise)
            && s.dollars >= BURST_DOLLARS
            && s.over_mean >= BURST_VOLUME
            && s.green >= GREEN;
        fires.then(|| self.left(i, Rule::Burst, s.over_mean, &s))
    }

    /// eb-1: the same shape on its first green minutes, before the money.
    fn thin(&self, i: usize) -> Option<Wake> {
        let m = self.bars[i].m;
        let recent = |l: Option<i64>, gap| l.is_some_and(|l| m - l < gap);
        // fb-1 rang: the money is there, and so is its notice.
        if recent(self.last_thin, THIN_REFRACTORY) || recent(self.last_burst, BURST_REFRACTORY) {
            return None;
        }
        let s = self.shape(i)?;
        let fires = THIN_RISE.contains(&s.rise)
            && (THIN_DOLLARS..BURST_DOLLARS).contains(&s.dollars)
            && s.over_median >= THIN_VOLUME
            && s.green >= THIN_GREEN;
        fires.then(|| self.left(i, Rule::Thin, s.over_median, &s))
    }

    fn left(&self, i: usize, rule: Rule, volume: f64, s: &Shape) -> Wake {
        Wake {
            rule,
            end: self.bars[i].m + 1,
            price: self.bars[i].c,
            rise: s.rise,
            minutes: s.minutes,
            volume,
            dollars: s.dollars,
            dip: 0.0,
        }
    }

    /// The move out of a very flat stretch that minute `i` is still carrying on, if there is one.
    fn shape(&self, i: usize) -> Option<Shape> {
        let x = self.bars[i];
        let first = self.first?;
        if x.n == 0 || !(0.1..=25.0).contains(&x.c) || x.m >= LAST || x.m < first + FLAT as i64 + 1
        {
            return None;
        }
        // Cheap first: well above the lowest close of the minutes just before.
        let mut low = f64::MAX;
        for z in self.bars.range(..i).rev().filter(|z| z.c > 0.0) {
            low = low.min(z.c);
            if x.m - z.m > BURST_MINUTES as i64 {
                break;
            }
        }
        if x.c < (1.0 + BURST_RISE.start()) * low {
            return None;
        }
        let z = self.dense(i);
        let t = SPAN - 1;
        let c = z.px[t];
        let low = z.px[t - BURST_MINUTES - 1..t]
            .iter()
            .fold(f64::MAX, |a, b| a.min(*b));
        if c <= z.px[t - 1] || c < (1.0 + BURST_RISE.start()) * low {
            return None;
        }
        for f in 1..=BURST_MINUTES {
            // `e` is the first minute out of the range.
            let e = t + 1 - f;
            let flat = e - FLAT..e;
            if z.start + (flat.start as i64) < first {
                break;
            }
            let mut w = [0f64; FLAT];
            w.copy_from_slice(&z.px[flat.clone()]);
            w.sort_unstable_by(f64::total_cmp);
            let (lo, top) = (w[4], w[85]);
            if lo <= 0.0
                || top / lo > BURST_WIDTH
                || z.px[e] <= LEFT * top
                || z.px[e - 1] > LEFT * top
                || z.on[flat.clone()].iter().filter(|a| **a).count() < BURST_ACTIVE
            {
                continue;
            }
            let rise = c / top - 1.0;
            let dollars: f64 = z.d[e..=t].iter().sum();
            let mean = z.d[flat.clone()].iter().sum::<f64>() / FLAT as f64;
            let mut traded: Vec<f64> = flat.filter(|&k| z.on[k]).map(|k| z.d[k]).collect();
            traded.sort_unstable_by(f64::total_cmp);
            let n = traded.len(); // at least BURST_ACTIVE
            let median = (traded[(n - 1) / 2] + traded[n / 2]) / 2.0;
            let green = (e..=t).filter(|&k| z.px[k] > z.px[k - 1]).count();
            let high = z.hi[e..=t].iter().fold(0.0, |a: f64, b| a.max(*b));
            let half = f.div_ceil(2);
            let (early, late): (f64, f64) = (
                z.d[e..e + half].iter().sum(),
                z.d[t + 1 - half..=t].iter().sum(),
            );
            let holds = green as f64 >= GREEN_SHARE * f as f64
                && c >= HOLDS * high
                && late >= early
                && rising(&z.d[e..=t], f) >= BURST_STEADY;
            return holds.then(|| Shape {
                rise,
                minutes: f,
                green,
                dollars,
                over_mean: dollars / f as f64 / mean.max(1.0),
                over_median: dollars / f as f64 / median.max(1.0),
            });
        }
        None
    }

    /// fl-1: the first close over a flag's high, after a pole, on more volume than the flag's.
    fn flag(&self, i: usize) -> Option<Wake> {
        let x = self.bars[i];
        let first = self.first?;
        if x.n == 0
            || !(0.1..=25.0).contains(&x.c)
            || x.m >= LAST
            || x.m < first + 15
            || self.last_flag.is_some_and(|l| x.m - l < FLAG_REFRACTORY)
        {
            return None;
        }
        // Cheap first: a pole needs highs well above the lows of the same 40 minutes.
        let (mut high, mut low) = (0f64, f64::MAX);
        for z in self.bars.range(..i).rev().filter(|z| z.c > 0.0) {
            (high, low) = (high.max(z.h), low.min(z.l));
            if x.m - z.m > (FLAG_BACK + POLE_MINUTES) as i64 {
                break;
            }
        }
        if high < (1.0 + POLE) * low {
            return None;
        }
        let mut z = self.dense(i);
        for k in 0..SPAN {
            if z.lo[k] == 0.0 {
                (z.hi[k], z.lo[k]) = (z.px[k], z.px[k]);
            }
        }
        let t = SPAN - 1;
        let c = z.px[t];
        if c <= z.px[t - 1] {
            return None;
        }
        // Nothing before the stock's first price.
        let from = |k: usize| k.max((first - z.start).max(0) as usize);
        let back = from(t - FLAG_BACK);
        let mut top = back;
        for k in back..t {
            if z.hi[k] > z.hi[top] {
                top = k;
            }
        }
        let minutes = t - top - 1;
        if top == back || !FLAG_MINUTES.contains(&minutes) {
            return None;
        }
        let start = from(top.saturating_sub(POLE_MINUTES));
        let mut foot = start;
        for k in start..=top {
            if z.lo[k] < z.lo[foot] {
                foot = k;
            }
        }
        let pole = z.hi[top] / z.lo[foot] - 1.0;
        let dollars: f64 = z.d[foot..=top].iter().sum();
        let flag = top + 1..t;
        let high = z.hi[flag.clone()].iter().fold(0.0, |a: f64, b| a.max(*b));
        let low = z.lo[flag.clone()].iter().fold(f64::MAX, |a, b| a.min(*b));
        let dip = (z.hi[top] - low) / (z.hi[top] - z.lo[foot]);
        let volume = z.d[t] / (z.d[flag].iter().sum::<f64>() / minutes as f64).max(1.0);
        let fires = pole >= POLE
            && dollars >= POLE_DOLLARS
            && dip <= DIP
            && c > high
            && z.px[t - 1] <= high
            && volume >= BREAK_VOLUME;
        fires.then_some(Wake {
            rule: Rule::Flag,
            end: x.m + 1,
            price: c,
            rise: pole,
            minutes,
            volume,
            dollars,
            dip,
        })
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
        let Dense {
            start, px, d, on, ..
        } = self.dense(i);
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
            let most = d[e..=t].iter().fold(0.0, |a: f64, b| a.max(*b));
            if most > SPIKE * dollars || rising(&d[e..=t], (f / 10).max(4)) < STEADY {
                continue;
            }
            // From the flat stretch's last minutes on: a jump that starts the climb counts too.
            let step = (e..=t).map(|k| px[k] - px[k - 3]).fold(0.0, f64::max);
            if step > STEP * (c - top) {
                continue;
            }
            return Some(Wake {
                rule: Rule::Wake,
                end: x.m + 1,
                price: c,
                rise,
                minutes: f,
                volume,
                dollars,
                dip: 0.0,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(day: &[(f64, f64)]) -> Vec<Wake> {
        only(day, Rule::Wake)
    }

    fn bursts(day: &[(f64, f64)]) -> Vec<Wake> {
        only(day, Rule::Burst)
    }

    fn only(day: &[(f64, f64)], rule: Rule) -> Vec<Wake> {
        all(day).into_iter().filter(|w| w.rule == rule).collect()
    }

    /// 20 quiet minutes at $2, a pole to $2.50 in 5, a flag down to `low` for `rest` minutes, then
    /// a close at $2.52 on `last` dollars.
    fn flag_day(low: f64, rest: usize, last: f64) -> Vec<(f64, f64)> {
        let mut v = vec![(2.0, 5_000.0); 20];
        v.extend((1..=5).map(|k| (2.0 + 0.1 * k as f64, 40_000.0)));
        v.extend((0..rest).map(|k| (if k == rest / 2 { low } else { 2.45 }, 10_000.0)));
        v.push((2.52, last));
        v
    }

    /// Runs `(price, dollars)` a minute from 04:00, one print each; the fires.
    fn all(day: &[(f64, f64)]) -> Vec<Wake> {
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
        assert_eq!(out, all(&v));
        assert_eq!(out.len(), 1);
        assert!(s.bars.len() <= SPAN + 1, "old minutes are dropped");
    }

    /// Flat for `flat` minutes, then one minute per `(rise, dollars)`.
    fn burst_day(flat: usize, up: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let mut v = day(flat, 0, 0.0, 0.0);
        v.extend(up.iter().map(|(r, d)| (2.02 * (1.0 + r), *d)));
        v
    }

    #[test]
    fn a_burst_out_of_a_very_flat_stretch_fires_once_it_continues() {
        let up = [(0.02, 9e3), (0.035, 14e3), (0.05, 20e3), (0.07, 30e3)];
        let w = bursts(&burst_day(120, &up));
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!((w[0].end, w[0].minutes), (123, 3));
    }

    /// JEM, 2026-12-28 17:18-17:22: its flat stretch (one $41k block in it), then $7,900 in five
    /// green minutes before the leg.
    #[test]
    fn jem_rings_on_its_third_green_minute_before_the_money() {
        let mut v: Vec<_> = (0..120)
            .map(|k| {
                (
                    0.2476 + 0.001 * (k % 2) as f64,
                    if k == 60 { 41_000.0 } else { 300.0 },
                )
            })
            .collect();
        v.extend([
            (0.2547, 155.0),
            (0.2599, 257.0),
            (0.263, 2_412.0),
            (0.272, 2_167.0),
            (0.29, 3_092.0),
        ]);
        v.push((0.3343, 52_345.0));
        assert!(
            bursts(&v).is_empty(),
            "past fb-1's 15 % by the time it has $30k"
        );
        let w = only(&v, Rule::Thin);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!((w[0].end, w[0].minutes, w[0].price), (123, 3, 0.263));
    }

    #[test]
    fn an_early_burst_needs_green_minutes_rising_dollars_and_less_than_fb_1s() {
        let thin = |up: &[(f64, f64)]| only(&burst_day(120, up), Rule::Thin).len();
        let up = [(0.02, 0.8e3), (0.04, 1.6e3), (0.06, 3e3)];
        assert_eq!(thin(&up), 0, "3x the flat stretch's $800 a minute");
        assert_eq!(thin(&up.map(|(r, d)| (r, d * 2.0))), 1);
        assert_eq!(thin(&[(0.02, 4e3), (0.06, 9e3)]), 0, "two green minutes");
        assert_eq!(thin(&[(0.02, 9e3), (0.04, 5e3), (0.06, 3e3)]), 0, "fading");
        assert_eq!(
            thin(&up.map(|(r, d)| (r, d * 9.0))),
            0,
            "the money is there: fb-1's"
        );
    }

    #[test]
    fn a_flag_fires_on_the_first_close_over_it_with_volume() {
        let w = only(&flag_day(2.40, 6, 20_000.0), Rule::Flag);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!((w[0].end, w[0].minutes), (32, 6));
        assert!((w[0].rise - 0.25).abs() < 1e-9 && (w[0].dip - 0.2).abs() < 1e-9);
        assert!((w[0].volume - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_flag_needs_the_volume_a_shallow_rest_and_a_few_minutes() {
        let silent = |v: Vec<(f64, f64)>| only(&v, Rule::Flag).is_empty();
        assert!(silent(flag_day(2.40, 6, 12_000.0)), "break on thin volume");
        assert!(silent(flag_day(2.25, 6, 20_000.0)), "gave half of it back");
        assert!(silent(flag_day(2.40, 2, 20_000.0)), "no rest yet");
        assert!(silent(flag_day(2.40, 16, 20_000.0)), "rested too long");
        let mut small = flag_day(2.40, 6, 20_000.0);
        small[..20].iter_mut().for_each(|x| x.0 = 2.25);
        small.drain(20..23);
        assert!(silent(small), "pole too small");
    }

    #[test]
    fn rising_is_one_for_steps_up_and_low_for_a_spike() {
        assert!(rising(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3) > 0.999);
        assert!(rising(&[4.0, 3.0, 2.0, 1.0], 4) < -0.999);
        assert_eq!(rising(&[2.0, 2.0, 2.0, 2.0], 4), 0.0, "level is not rising");
        assert!(rising(&[1.0, 1.1, 9.0, 1.05, 0.9], 5) < BURST_STEADY);
        assert_eq!(rising(&[5.0], 4), 0.0);
    }

    #[test]
    fn a_climb_on_one_volume_spike_stays_silent() {
        let mut v = day(150, 60, 800.0, 800.0);
        v[185].1 = 150_000.0;
        assert!(run(&v).is_empty());
    }

    #[test]
    fn a_burst_needs_the_flat_stretch_the_candles_and_the_volume() {
        let up = [(0.02, 9e3), (0.035, 14e3), (0.05, 20e3), (0.07, 30e3)];
        assert!(bursts(&burst_day(60, &up)).is_empty(), "not flat for long");
        let one = [(0.06, 60e3), (0.05, 60e3), (0.04, 60e3), (0.045, 60e3)];
        assert!(
            bursts(&burst_day(120, &one)).is_empty(),
            "one candle, then red"
        );
        let fading = [(0.02, 60e3), (0.035, 30e3), (0.05, 9e3), (0.07, 4e3)];
        assert!(bursts(&burst_day(120, &fading)).is_empty(), "volume fading");
        let thin = up.map(|(r, _)| (r, 900.0));
        assert!(bursts(&burst_day(120, &thin)).is_empty(), "no volume");
    }
}
