//! The one backtest (owner, 2026-12-26: "a scouting application that presents real and
//! back-tested, proven opportunities"). Every result StockWatcher shows as history, the nightly
//! scorecard's "after costs" and the `swbacktest` command alike, is priced and judged here, so
//! "it made money" means one thing everywhere. Before this each study had its own entry, exit and
//! cost rules, and the scorecard had no cost at all: its follow-through rate counts a +10 % move
//! that a 6 % spread would have eaten.
//!
//! # The trade ([`simulate`])
//!
//! - **Entry**: the first counted print more than [`Plan::delay_s`] (5 s) after the signal, at
//!   most [`ENTRY_MAX_WAIT_S`] later. Not the alert's own price: nobody can act on an alert before
//!   it arrives. No print in that time (a halt) = no trade, counted apart, never a zero.
//! - **Exit**: the target at its price once a print reaches it; the stop at the **print** that
//!   crossed it, so a gap through the stop costs what it cost; else the last print of the window.
//! - **Cost**: the whole bid-ask spread measured when the signal fired (half paid going in, half
//!   coming out), in points of the entry. No quote = no net result: counted apart, never guessed
//!   as free. The spread is assumed unchanged to the exit; in a fall it is usually wider, so a
//!   net figure here is, if anything, kind. Commissions and the size of the order are not modeled.
//!
//! # The verdict ([`evidence`])
//!
//! The interval on the mean resamples whole **days**, not trades: ten alerts on one runner are
//! one piece of luck, not ten. It is 99 %, not 95 %, because some fifteen alert kinds are judged
//! side by side and at 95 % one of them would look good by chance in most months.
//!
//! - `proven`: the whole interval is above zero, on at least [`PROOF_TRADES`] trades over
//!   [`PROOF_DAYS`] days **after** [`FORWARD_FROM`]. Earlier days chose the current alert rules and
//!   filters, so a profit on them proves nothing; only days nobody had seen can.
//! - `losing`: the whole interval is below zero, on all the days there are. Old days can refute a
//!   setup even though they cannot prove one.
//! - `unproven`: everything else, which is where every setup starts.
//!
//! A kind whose rule changes in a way that could change its result must have its forward count
//! started again: raise [`FORWARD_FROM`].

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

const S: i64 = 1_000_000_000;
/// An entry print later than this after the signal is another trade, not this one.
pub const ENTRY_MAX_WAIT_S: i64 = 120;
/// The first day no alert rule or filter in use had seen (module docs, "The verdict").
pub const FORWARD_FROM: NaiveDate = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
pub const PROOF_TRADES: u32 = 100;
pub const PROOF_DAYS: u32 = 20;
/// Days a `losing` verdict needs: resampling fewer says little about the next one.
pub const LOSING_DAYS: u32 = 10;
const RESAMPLES: usize = 2000;
/// Two-sided 99 %.
const TAIL: f64 = 0.005;

/// When to get in and out. The default is the house rule; a study that uses another says so,
/// since the report carries it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub delay_s: i64,
    pub target_pct: f64,
    pub stop_pct: f64,
    pub window_min: i64,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            delay_s: 5,
            target_pct: 10.0,
            stop_pct: 5.0,
            window_min: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    Target,
    Stop,
    Time,
}

/// One simulated trade, before cost.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Fill {
    pub entry_ns: i64,
    pub entry: f64,
    pub exit_ns: i64,
    pub exit: f64,
    pub how: Exit,
    pub gross_pct: f64,
}

/// The trade a signal at `t0` made over `prints`: (time ns, price), only prints that move the
/// price, sorted by time (module docs, "The trade"). `None` = no entry.
pub fn simulate(prints: &[(i64, f64)], t0: i64, plan: &Plan) -> Option<Fill> {
    let i = prints.partition_point(|p| p.0 <= t0 + plan.delay_s * S);
    let &(entry_ns, entry) = prints.get(i)?;
    if entry_ns > t0 + ENTRY_MAX_WAIT_S * S || entry.is_nan() || entry <= 0.0 {
        return None;
    }
    let up = entry * (1.0 + plan.target_pct / 100.0);
    let down = entry * (1.0 - plan.stop_pct / 100.0);
    let end = entry_ns + plan.window_min * 60 * S;
    let mut out = (entry_ns, entry, Exit::Time);
    for &(ns, price) in prints[i..].iter().take_while(|p| p.0 <= end) {
        out = (ns, price, Exit::Time);
        if price >= up {
            out = (ns, up, Exit::Target);
            break;
        }
        if price <= down {
            out.2 = Exit::Stop;
            break;
        }
    }
    let (exit_ns, exit, how) = out;
    Some(Fill {
        entry_ns,
        entry,
        exit_ns,
        exit,
        how,
        gross_pct: (exit / entry - 1.0) * 100.0,
    })
}

/// [`simulate`] one print at a time, for a trade that is still running (`crate::dip`'s list).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Running {
    t0: i64,
    plan: Plan,
    /// The entry and the newest print since, once there is one.
    open: Option<((i64, f64), (i64, f64))>,
}

/// Where a [`Running`] trade stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// Not bought yet.
    Waiting,
    Open {
        entry: f64,
        price: f64,
    },
    Done(Fill),
    /// Nothing traded in time to get in.
    NoEntry,
}

impl Running {
    pub fn new(t0: i64, plan: Plan) -> Self {
        Running {
            t0,
            plan,
            open: None,
        }
    }

    fn fill(&self, (exit_ns, exit): (i64, f64), how: Exit) -> Mark {
        let ((entry_ns, entry), _) = self.open.expect("only an open trade fills");
        Mark::Done(Fill {
            entry_ns,
            entry,
            exit_ns,
            exit,
            how,
            gross_pct: (exit / entry - 1.0) * 100.0,
        })
    }

    /// The clock moved to `now`: what ends without a print.
    pub fn at(&self, now: i64) -> Mark {
        match self.open {
            None if now > self.t0 + ENTRY_MAX_WAIT_S * S => Mark::NoEntry,
            None => Mark::Waiting,
            Some((e, last)) if now > e.0 + self.plan.window_min * 60 * S => {
                self.fill(last, Exit::Time)
            }
            Some((e, last)) => Mark::Open {
                entry: e.1,
                price: last.1,
            },
        }
    }

    /// The next print that moves the price, in time order.
    pub fn print(&mut self, ns: i64, price: f64) -> Mark {
        let before = self.at(ns);
        if matches!(before, Mark::NoEntry | Mark::Done(_))
            || ns <= self.t0 + self.plan.delay_s * S
            || price.is_nan()
            || price <= 0.0
        {
            return before;
        }
        let (e, _) = *self.open.get_or_insert(((ns, price), (ns, price)));
        self.open = Some((e, (ns, price)));
        let up = e.1 * (1.0 + self.plan.target_pct / 100.0);
        if price >= up {
            self.fill((ns, up), Exit::Target)
        } else if price <= e.1 * (1.0 - self.plan.stop_pct / 100.0) {
            self.fill((ns, price), Exit::Stop)
        } else {
            Mark::Open { entry: e.1, price }
        }
    }
}

/// The result after the spread, in percent of the entry.
pub fn net_pct(gross_pct: f64, spread_bp: f64) -> f64 {
    gross_pct - spread_bp / 100.0
}

/// One setup's trades on one day, as sums: all [`evidence`] needs, so a day's file stays small and
/// a year of them pools in no time.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DayResult {
    /// Trades with an entry and a quote: the ones with a result after costs.
    pub trades: u32,
    /// Of those, how many made money after costs.
    pub wins: u32,
    pub sum_net_pct: f64,
    pub sum_gross_pct: f64,
    /// Had an entry but no usable quote at the signal, so no cost and no result.
    pub no_quote: u32,
    /// Nothing traded in time to get in.
    pub no_entry: u32,
}

impl DayResult {
    /// Adds one signal's outcome.
    pub fn add(&mut self, fill: Option<&Fill>, spread_bp: Option<f64>) {
        let Some(f) = fill else {
            self.no_entry += 1;
            return;
        };
        let Some(bp) = spread_bp.filter(|b| b.is_finite() && *b >= 0.0) else {
            self.no_quote += 1;
            return;
        };
        let net = net_pct(f.gross_pct, bp);
        self.trades += 1;
        self.wins += u32::from(net > 0.0);
        self.sum_net_pct += net;
        self.sum_gross_pct += f.gross_pct;
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Proven,
    Unproven,
    Losing,
}

/// A setup's record over the days given.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Evidence {
    pub verdict: Verdict,
    pub trades: u32,
    pub days: u32,
    pub wins: u32,
    /// Average per trade, after and before the spread.
    pub net_pct: Option<f64>,
    pub gross_pct: Option<f64>,
    /// The 99 % interval on `net_pct`; `None` with fewer than two days of trades.
    pub low_pct: Option<f64>,
    pub high_pct: Option<f64>,
    pub no_quote: u32,
    pub no_entry: u32,
    /// Progress toward `proven`: only days from [`FORWARD_FROM`] on.
    pub forward_trades: u32,
    pub forward_days: u32,
    pub forward_net_pct: Option<f64>,
    pub need_trades: u32,
    pub need_days: u32,
}

/// The 99 % interval on the mean trade, resampling days. Seeded, so the same days always give
/// the same interval.
fn interval(days: &[(u32, f64)]) -> Option<(f64, f64)> {
    if days.len() < 2 {
        return None;
    }
    let mut x = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = || {
        // splitmix64
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut means: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            let (mut n, mut sum) = (0u32, 0.0);
            for _ in 0..days.len() {
                let d = days[(next() % days.len() as u64) as usize];
                n += d.0;
                sum += d.1;
            }
            sum / f64::from(n)
        })
        .collect();
    means.sort_by(f64::total_cmp);
    let at = |q: f64| means[((q * RESAMPLES as f64) as usize).min(RESAMPLES - 1)];
    Some((at(TAIL), at(1.0 - TAIL)))
}

/// Judges a setup on its days (module docs, "The verdict").
pub fn evidence(days: &BTreeMap<NaiveDate, DayResult>) -> Evidence {
    let pool = |from: Option<NaiveDate>| -> Vec<(u32, f64)> {
        days.iter()
            .filter(|(d, r)| r.trades > 0 && from.is_none_or(|f| **d >= f))
            .map(|(_, r)| (r.trades, r.sum_net_pct))
            .collect()
    };
    let mean = |v: &[(u32, f64)]| {
        let n: u32 = v.iter().map(|d| d.0).sum();
        (
            n,
            (n > 0).then(|| v.iter().map(|d| d.1).sum::<f64>() / f64::from(n)),
        )
    };
    let (all, forward) = (pool(None), pool(Some(FORWARD_FROM)));
    let ((trades, net), (f_trades, f_net)) = (mean(&all), mean(&forward));
    let ci = interval(&all);
    let (n_days, f_days) = (all.len() as u32, forward.len() as u32);
    let verdict = if f_trades >= PROOF_TRADES
        && f_days >= PROOF_DAYS
        && interval(&forward).is_some_and(|c| c.0 > 0.0)
    {
        Verdict::Proven
    } else if trades >= PROOF_TRADES && n_days >= LOSING_DAYS && ci.is_some_and(|c| c.1 < 0.0) {
        Verdict::Losing
    } else {
        Verdict::Unproven
    };
    let sum = |f: fn(&DayResult) -> u32| days.values().map(f).sum::<u32>();
    Evidence {
        verdict,
        trades,
        days: n_days,
        wins: sum(|r| r.wins),
        net_pct: net,
        gross_pct: (trades > 0)
            .then(|| days.values().map(|r| r.sum_gross_pct).sum::<f64>() / f64::from(trades)),
        low_pct: ci.map(|c| c.0),
        high_pct: ci.map(|c| c.1),
        no_quote: sum(|r| r.no_quote),
        no_entry: sum(|r| r.no_entry),
        forward_trades: f_trades,
        forward_days: f_days,
        forward_net_pct: f_net,
        need_trades: PROOF_TRADES,
        need_days: PROOF_DAYS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(prints: &[(i64, f64)]) -> Option<Fill> {
        let p: Vec<(i64, f64)> = prints.iter().map(|&(s, v)| (s * S, v)).collect();
        simulate(&p, 0, &Plan::default())
    }

    #[test]
    fn the_entry_is_the_first_print_after_the_delay_not_the_alert_price() {
        let f = fill(&[(0, 1.0), (5, 1.0), (6, 1.2), (60, 1.25)]).unwrap();
        assert_eq!((f.entry, f.entry_ns), (1.2, 6 * S));
        assert_eq!(f.how, Exit::Time);
        assert!(fill(&[(0, 1.0), (4, 1.0)]).is_none(), "nothing after it");
        assert!(fill(&[(0, 1.0), (121, 1.0)]).is_none(), "too late: a halt");
    }

    #[test]
    fn a_target_pays_its_price_and_a_stop_pays_the_print_that_crossed_it() {
        let up = fill(&[(6, 1.0), (30, 1.25), (40, 0.5)]).unwrap();
        assert_eq!(up.how, Exit::Target);
        assert!((up.gross_pct - 10.0).abs() < 1e-9);
        let gap = fill(&[(6, 1.0), (30, 0.80), (40, 2.0)]).unwrap();
        assert_eq!(gap.how, Exit::Stop);
        assert!((gap.gross_pct + 20.0).abs() < 1e-9);
        // The window is counted from the entry; a print past it changes nothing.
        let time = fill(&[(6, 1.0), (1800, 1.03), (1807, 2.0)]).unwrap();
        assert_eq!(time.how, Exit::Time);
        assert!((time.gross_pct - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_running_trade_ends_exactly_as_the_simulated_one() {
        let plan = Plan::default();
        // A walk with gaps in time and price, from many starts: every way out, and no way in.
        let mut x = 7u64;
        let (mut ns, mut price, mut prints) = (0, 1.0f64, Vec::new());
        for _ in 0..6_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ns += S * (1 + (x >> 60) as i64 * if x.is_multiple_of(97) { 20 } else { 1 });
            price *= 1.0 + ((x >> 32) % 1000) as f64 / 20_000.0 - 0.02475;
            prints.push((ns, price));
        }
        let mut seen = std::collections::BTreeMap::new();
        for t0 in (0..ns).step_by(37 * S as usize) {
            let mut r = Running::new(t0, plan);
            let mut got = Mark::Waiting;
            for &(ns, p) in prints.iter().filter(|p| p.0 > t0) {
                got = r.print(ns, p);
                if matches!(got, Mark::Done(_) | Mark::NoEntry) {
                    break;
                }
            }
            if matches!(got, Mark::Waiting | Mark::Open { .. }) {
                got = r.at(i64::MAX / 2);
            }
            let want = simulate(&prints, t0, &plan).map_or(Mark::NoEntry, Mark::Done);
            assert_eq!(got, want, "from {t0}");
            let how = match got {
                Mark::Done(f) => format!("{:?}", f.how),
                other => format!("{other:?}"),
            };
            *seen.entry(how).or_insert(0) += 1;
        }
        assert_eq!(seen.len(), 4, "every ending met: {seen:?}");
    }

    #[test]
    fn no_quote_and_no_entry_are_counted_apart_never_as_free_trades() {
        let f = fill(&[(6, 1.0), (30, 1.02)]).unwrap();
        let mut d = DayResult::default();
        d.add(Some(&f), Some(300.0));
        d.add(Some(&f), Some(100.0));
        d.add(Some(&f), None);
        d.add(Some(&f), Some(f64::NAN));
        d.add(None, Some(10.0));
        assert_eq!((d.trades, d.wins, d.no_quote, d.no_entry), (2, 1, 2, 1));
        assert!((d.sum_net_pct - 0.0).abs() < 1e-9 && (d.sum_gross_pct - 4.0).abs() < 1e-9);
    }

    fn days(
        from: NaiveDate,
        n: i64,
        trades: u32,
        net: impl Fn(i64) -> f64,
    ) -> BTreeMap<NaiveDate, DayResult> {
        (0..n)
            .map(|i| {
                let r = DayResult {
                    trades,
                    sum_net_pct: net(i) * f64::from(trades),
                    ..DayResult::default()
                };
                (from + chrono::Duration::days(i), r)
            })
            .collect()
    }

    #[test]
    fn only_unseen_days_can_prove_a_setup_but_any_days_can_refute_one() {
        let wobble = |mean: f64| move |i: i64| mean + if i % 2 == 0 { 0.5 } else { -0.5 };
        let old = FORWARD_FROM - chrono::Duration::days(60);
        assert_eq!(
            evidence(&days(old, 40, 20, wobble(3.0))).verdict,
            Verdict::Unproven
        );
        assert_eq!(
            evidence(&days(old, 40, 20, wobble(-3.0))).verdict,
            Verdict::Losing
        );
        let e = evidence(&days(FORWARD_FROM, 25, 10, wobble(3.0)));
        assert_eq!(
            (e.verdict, e.forward_trades, e.forward_days),
            (Verdict::Proven, 250, 25)
        );
        // Too few days, too few trades, or an interval that reaches zero: not proven.
        for d in [
            days(FORWARD_FROM, 19, 50, wobble(3.0)),
            days(FORWARD_FROM, 25, 3, wobble(3.0)),
            days(FORWARD_FROM, 25, 10, wobble(0.05)),
        ] {
            assert_eq!(evidence(&d).verdict, Verdict::Unproven);
        }
    }

    #[test]
    fn one_great_day_does_not_make_a_setup() {
        // 25 days, 24 slightly down and one huge: the average is up, the evidence is not.
        let d = days(FORWARD_FROM, 25, 10, |i| if i == 7 { 60.0 } else { -1.0 });
        let e = evidence(&d);
        assert!(e.net_pct.unwrap() > 1.0 && e.low_pct.unwrap() < 0.0);
        assert_eq!(e.verdict, Verdict::Unproven);
        assert_eq!(evidence(&d), e, "the same days give the same interval");
        assert_eq!(evidence(&BTreeMap::new()).net_pct, None);
    }
}
