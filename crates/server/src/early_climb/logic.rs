//! ec-1's rule, with no dependency on the server: the live market, the replay market and the
//! offline evaluation (`research/early-climb`) all compile this one file, so what was measured is
//! what runs.
//!
//! Per stock, 15-second bars: prices from the prints that move OHLC, volume / dollars / count from
//! the prints that count for volume (the training cache's definition). When a bar is over, the
//! stock is a **candidate** if it closed 5-20 % above its 60-minute low, made a new 5-minute high,
//! and traded at least $20k in 20 prints in 5 minutes. The model scores a candidate from
//! [`FEATS`] facts, all known at the bar's end; at or over the threshold it fires, once an hour a
//! stock.

use std::collections::VecDeque;

/// Bar length, seconds.
pub const BAR: i64 = 15;
/// The window every feature looks back over, seconds.
pub const WINDOW: i64 = 3600;
/// A stock fires at most once in this many seconds.
pub const REFRACTORY: i64 = 3600;
/// Candidates of one stock are at least this far apart, seconds.
const CAND_GAP: i64 = 60;
/// Seconds after 04:00 ET: the day's end (20:00) and the last bar a candidate may start at (19:30).
pub const DAY_LEN: i64 = 16 * 3600;
const LAST_CAND: i64 = 15 * 3600 + 1800;
pub const NF: usize = 32;
/// The model's columns, in order.
pub const FEATS: [&str; NF] = [
    "g60",
    "g15",
    "g5",
    "r1",
    "r3",
    "r5",
    "r15",
    "min_since_low",
    "v_hi60",
    "v_dayhi",
    "v_vwap",
    "v_c1",
    "ld1",
    "ld5",
    "ld15",
    "ld60",
    "accel5",
    "accel1",
    "ln1",
    "ln5",
    "lsize",
    "rv_day",
    "tod",
    "lpx",
    "up5",
    "up15",
    "pullback",
    "v_daylow",
    "nprev",
    "min_since_dh",
    "act5",
    "rv5",
];

/// One 15-second bar. `t` is its start in epoch seconds; `c == 0`: no print moved the price.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub t: i64,
    pub o: f32,
    pub h: f32,
    pub l: f32,
    pub c: f32,
    pub v: f64,
    pub d: f64,
    pub n: u32,
    /// Event time of the open and close prints, so a late print lands where it belongs.
    first: i64,
    last: i64,
}

impl Bar {
    fn add(&mut self, ns: i64, px: f64, size: f64, ohlc: bool, vol: bool) {
        let p = px as f32;
        if ohlc {
            if self.c == 0.0 {
                (self.o, self.h, self.l, self.c) = (p, p, p, p);
                (self.first, self.last) = (ns, ns);
            } else {
                self.h = self.h.max(p);
                self.l = self.l.min(p);
                if ns < self.first {
                    (self.first, self.o) = (ns, p);
                }
                if ns >= self.last {
                    (self.last, self.c) = (ns, p);
                }
            }
        }
        if vol && size > 0.0 {
            self.v += size;
            self.d += px * size;
            self.n += 1;
        }
    }
}

/// What is known about a stock before the day: the previous close and the 20-day mean volume.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub c1: f64,
    pub adv: f64,
}

/// A candidate moment: the bar it ended on and the model's row.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    /// The bar's end, epoch seconds: the decision instant.
    pub end: i64,
    pub price: f64,
    /// Above the 60-minute low (0.11 = +11 %) and minutes since that low.
    pub gain: f64,
    pub minutes: f64,
    pub dollars5: f64,
    pub x: [f32; NF],
}

/// One stock's day.
#[derive(Debug, Default)]
pub struct Sym {
    bars: VecDeque<Bar>,
    /// Bars at the front of `bars` that are already decided.
    done: usize,
    /// Decided bars of the day, also those dropped from `bars`.
    seen: usize,
    dh: f32,
    dl: f32,
    dv: f64,
    dd: f64,
    dh_t: i64,
    last_cand: Option<i64>,
    ncand: u32,
    pub last_fire: Option<i64>,
}

fn ln(x: f64) -> f32 {
    x.max(1e-6).ln() as f32
}

impl Sym {
    /// One print, in arrival order. A print for a bar that is already decided is dropped.
    pub fn apply(&mut self, ns: i64, px: f64, size: f64, ohlc: bool, vol: bool) {
        let t = ns.div_euclid(1_000_000_000).div_euclid(BAR) * BAR;
        let mut i = self.bars.len();
        while i > self.done && self.bars[i - 1].t > t {
            i -= 1;
        }
        if i > 0 && self.bars[i - 1].t == t {
            if i > self.done {
                self.bars[i - 1].add(ns, px, size, ohlc, vol);
            }
            return;
        }
        if i == self.done && i > 0 && self.bars[i - 1].t > t {
            return;
        }
        let mut b = Bar {
            t,
            ..Bar::default()
        };
        b.add(ns, px, size, ohlc, vol);
        self.bars.insert(i, b);
    }

    /// Whether a bar still waits for its decision.
    pub fn pending(&self) -> bool {
        self.done < self.bars.len()
    }

    /// Decides every bar that ended at or before `now` (epoch seconds), oldest first. `t4` is
    /// 04:00 ET of the day.
    pub fn decide(
        &mut self,
        now: i64,
        t4: i64,
        f: Option<Facts>,
        mut on: impl FnMut(&mut Self, Cand),
    ) {
        while self.done < self.bars.len() && self.bars[self.done].t + BAR <= now {
            let i = self.done;
            self.done += 1;
            let x = self.bars[i];
            if x.t >= t4 && x.t < t4 + DAY_LEN {
                self.dv += x.v;
                self.dd += x.d;
                if x.c > 0.0 {
                    if x.h > self.dh {
                        self.dh = x.h;
                        self.dh_t = x.t;
                    }
                    self.dl = if self.dl == 0.0 {
                        x.l
                    } else {
                        self.dl.min(x.l)
                    };
                }
                self.seen += 1;
                if let Some(c) = self.candidate(i, t4, f) {
                    self.last_cand = Some(x.t);
                    self.ncand += 1;
                    on(self, c);
                }
            }
            while self.done > 0 && self.bars[0].t <= x.t - WINDOW {
                self.bars.pop_front();
                self.done -= 1;
            }
        }
    }

    fn candidate(&self, i: usize, t4: i64, facts: Option<Facts>) -> Option<Cand> {
        let x = self.bars[i];
        if !(0.1..=25.0).contains(&x.c)
            || self.last_cand.is_some_and(|l| x.t < l + CAND_GAP)
            || self.seen <= 8
            || x.t > t4 + LAST_CAND
        {
            return None;
        }
        let c = x.c as f64;
        let (mut lo60, mut tl, mut hi60) = (f64::MAX, 0i64, 0f64);
        let (mut lo15, mut lo5, mut hi5p) = (f64::MAX, f64::MAX, 0f64);
        let (mut d1, mut d5, mut d15, mut d60, mut v5) = (0f64, 0f64, 0f64, 0f64, 0f64);
        let (mut n1, mut n5, mut up5, mut up15) = (0f64, 0f64, 0f64, 0f64);
        let (mut c1m, mut c3m, mut c5m, mut c15m) = (0f64, 0f64, 0f64, 0f64);
        let mut act5 = 0f32;
        for z in self.bars.range(..=i).rev() {
            let a = x.t - z.t;
            if a >= WINDOW || z.t < t4 {
                break;
            }
            let up = z.c >= z.o && z.c > 0.0;
            d60 += z.d;
            if a < 60 {
                d1 += z.d;
                n1 += z.n as f64;
            }
            if a < 300 {
                d5 += z.d;
                v5 += z.v;
                n5 += z.n as f64;
                act5 += 1.0;
                if up {
                    up5 += z.d;
                }
            }
            if a < 900 {
                d15 += z.d;
                if up {
                    up15 += z.d;
                }
            }
            if z.c > 0.0 {
                let (h, l, cc) = (z.h as f64, z.l as f64, z.c as f64);
                if l < lo60 {
                    (lo60, tl) = (l, z.t);
                }
                hi60 = hi60.max(h);
                if a < 900 {
                    lo15 = lo15.min(l);
                }
                if a < 300 {
                    lo5 = lo5.min(l);
                    if a > 0 {
                        hi5p = hi5p.max(h);
                    }
                }
                for (m, at) in [
                    (60, &mut c1m),
                    (180, &mut c3m),
                    (300, &mut c5m),
                    (900, &mut c15m),
                ] {
                    if a >= m && *at == 0.0 {
                        *at = cc;
                    }
                }
            }
        }
        let g = c / lo60 - 1.0;
        if !(0.05..0.20).contains(&g) || d5 < 20_000.0 || n5 < 20.0 || x.h as f64 <= hi5p {
            return None;
        }
        // How smooth the climb is: its deepest dip from a running high since the low.
        let (mut rh, mut dip) = (0f64, 0f64);
        for z in self.bars.range(..=i).filter(|z| z.t >= tl && z.c > 0.0) {
            rh = rh.max(z.h as f64);
            dip = dip.max(1.0 - z.l as f64 / rh);
        }
        let r = |q: f64| {
            if q > 0.0 {
                (c / q - 1.0) as f32
            } else {
                f32::NAN
            }
        };
        let vwap = if self.dv > 0.0 {
            self.dd / self.dv
        } else {
            0.0
        };
        let Facts { c1, adv } = facts.unwrap_or_default();
        let minutes = (x.t - tl) as f64 / 60.0;
        let row = [
            g as f32,
            r(lo15),
            r(lo5),
            r(c1m),
            r(c3m),
            r(c5m),
            r(c15m),
            minutes as f32,
            r(hi60),
            r(self.dh as f64),
            r(vwap),
            r(c1),
            ln(d1),
            ln(d5),
            ln(d15),
            ln(d60),
            ln(d5 / (d60 / 12.0)),
            ln(d1 / (d5 / 5.0)),
            ln(n1),
            ln(n5),
            ln(d5 / n5),
            if adv > 0.0 {
                ln(self.dv / adv)
            } else {
                f32::NAN
            },
            ((x.t - t4) as f64 / 60.0) as f32,
            ln(c),
            (up5 / d5) as f32,
            (up15 / d15.max(1.0)) as f32,
            dip as f32,
            r(self.dl as f64),
            self.ncand as f32,
            ((x.t - self.dh_t) as f64 / 60.0) as f32,
            act5 / 20.0,
            if adv > 0.0 {
                ln(v5 / adv * 78.0)
            } else {
                f32::NAN
            },
        ];
        Some(Cand {
            end: x.t + BAR,
            price: c,
            gain: g,
            minutes,
            dollars5: d5,
            x: row,
        })
    }
}
