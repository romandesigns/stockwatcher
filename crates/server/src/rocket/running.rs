//! The "running" entry into Runners (owner, 2026-10-22): every stock in `$0.10–$25` that IS
//! running, by what it is doing, not by a prediction. R2 flags and bursts are forecasts with a
//! daily budget; on 2026-10-22 they missed TANH until $24.61 (it ran from $8 to $28), MLTX
//! ($10.40 → $13.33 in half an hour), XLAB's afternoon breakout and CJMB's +95 %.
//!
//! # The rule
//!
//! At each completed 15 s barrier, a symbol whose barrier bar traded enters when all hold:
//!
//! 1. **Price-relative move.** `close / base_low − 1 ≥ req`, where `base_low` is the lowest low
//!    of the last 60 minutes and `req = clamp(K × vol, FLOOR, CAP)`. `vol` is the symbol's own
//!    normal volatility: the median daily range `(high − low) / low` over its last 20 raw daily
//!    bars ([`facts`]). So a +8 % hour on a $10 stock whose days span 5 % counts like +25 % on a
//!    $0.30 stock whose days span 25 %. A symbol with fewer than 10 daily bars (a new listing)
//!    needs `CAP`.
//! 2. **A fresh high** on 15 s bars: the barrier bar's high is above every bar of the hour
//!    before it, so the stock is breaking out of its recent range. Not the session high: TANH
//!    on 2026-10-22 ran from an $8 base under its morning high, and a session-high rule held it
//!    back to $12.15 at 14:04 (the hour high lets it in at $11.49 at 13:56); on the calibration
//!    days the hour high also caught more legs (61.9 % against 59.6 %) for two more entries a
//!    day.
//! 3. **Real money.** At least `DOLLARS5` traded in the last 5 minutes, and the last 30
//!    minutes' volume at least `RVOL30` × the symbol's 30-minute share of its ADV30 (skipped when
//!    the ADV is unknown).
//! 4. **In band** `$0.10–$25` at the close, and the symbol has no row today (a running entry,
//!    an R2 flag, a burst or a "Run +20%" row, [`super::run`]): one row per symbol a day; its
//!    momentum states follow the later legs.
//!
//! Causal: everything is read from bars completed by the barrier and facts from before the day.
//! Cheap: one pass over the ring (≤ 256 slots) for the symbols whose barrier bar traded, the
//! same pass Runners already makes; no state beyond the session high on the tape's `Sym`.
//!
//! # Calibration
//!
//! `running::calib` (ignored, run by hand) replays archive days through the production chart
//! engine and the tape, and reports entries per day and the share of the day's in-band +20 %
//! legs (`reports/rockets/events-g20`) entered, with the entry point as a fraction of the leg.
//! Set on 9 archive days (2026-09-22 to 10-02, every symbol whose daily bar touched the band,
//! ~6,600 a day, replayed through the production chart engine). v1 ($100k in 5 minutes, 5×
//! volume) made **42 entries a day median, p90 47**; of the days' 733 in-band +20 % legs, **61.9 %
//! had a running row by their peak** (32.5 % entered inside the leg itself, the rest earlier the
//! same day), and an entry inside a leg came a median **61 % of the way** from the leg's start
//! to its peak: this confirms a move under way, it does not call the bottom.
//!
//! **v2** (2026-10-22 evening, after the day's missed-movers report): v1 missed most $1–25
//! regular-session legs of +20–30 %, blocked by the 5× ratio on names with a big ADV (MLTX,
//! ATGL, WORX) or by the dollar floor on thin ones (OPTU, VSME). Four looser neighbours were
//! compared on the same 9 days (`running::movers` with `MOVERS_LITE=1`, then the rule swept over
//! the loose candidates), choosing the best leg recall with a p90 of at most 60 entries a day:
//! `RVOL30` 3 and `DOLLARS5` $50k, `CAP` unchanged. The same 9 days: **51 a day median, p90 58;
//! 68.3 % of the legs** (35.9 % inside the leg, median entry 62 %). Checked afterwards, never used
//! to choose: 12 later days (10-05 to 10-20) v1 31 a day (p90 41) / 60.8 % → v2 38 (p90 46) /
//! 68.3 %; 10 busier archive-hist days (2026-06-01 to 06-12) v1 51 (p90 81) / 64.3 % → v2 58
//! (p90 94) / 71.6 %; and 2026-10-22's 60 movers (+20 % in 30 min or +30 % on the day, $0.10–25,
//! any session) 22 → 29 entered by a peak. Also with a 20 % `CAP` it gained one more point for
//! three more entries a day (p90 61 on the 9 days), so the cap stays. A dollar floor of $25k with
//! a 3× ratio would enter TANH at $11.10 at 13:43 but at ~120 entries a day. On 2026-10-22 (v1):
//! SHFS 04:38 $0.244, XLAB 07:19 $3.53 … 10:18 $3.87, CJMB 08:15 $0.54, MLTX 09:58 $12.77 (after
//! its 09:30–09:45 stair-step: its first 15 minutes traded under 2× its usual 30-minute volume),
//! TANH 13:56 $11.49.
//!
//! # Pre-market (v3, contest round 2 contestant A2, 2026-11-29)
//!
//! Before 09:30 ET (a barrier whose bar is in the pre-market session) a stock also enters when
//! it is at least [`PRE_REQ`] (+15 %) off its 60-minute low on a fresh 1-hour high, in band,
//! with at least [`PRE_DOLLARS5`] ($10k) in the last 5 minutes, and no RVOL30 ratio: thin
//! pre-market tape makes the 3× ratio and $50k floor late or impossible, while a +15 %
//! pre-market climb is the start of many of the day's runner windows (+20 % off the day's low).
//! The all-day rule is tried first, so an entry it would make is unchanged; the reasons say
//! [`PRE_REASON`] when this one made it.
//!
//! A climb row is quiet afterwards: a later Fast move or Run +20% on the stock is recorded on the
//! row (its `also` chip and log line) but leaves no follow-up notice (`RocketBoard::follow_up`).
//!
//! **v4 (contest round 3, 2026-12-06): +12 % → +15 %, and no follow-up notices on a climb row.**
//! v3 (+12 %, follow-ups on) won the 168 judge days against live main (recall +3.91 pp, precision
//! v1 +0.44 pp) but at +9.98 % alerts and precision_good −0.28 pp (UB −0.12), and failed the
//! validation look (+11.3 % alerts, precision_good −0.33 pp). Chosen on the judge days only
//! (`research/contest-r3/DECLARATION.md`): the 1,726 follow-ups on climb rows (a Fast move or
//! Run +20% that live main sent as its own row) were 4.1 % of the alerts for 0.15 pp recall; the
//! +12–15 % climb entries were 56 % of them at precision_good 17.5 % against the stack's 21.1 %.
//!
//! Evidence (Train only, offline on the v2 cache's 15 s bars, never a `judge` day; scripts in
//! `outputs\stockwatcher-contest\round2\A2\research`): as an add-on to the baseline stack on the
//! 24 non-judge days round 1 replayed with the baseline code (`runs\c2-dev`), +7.9 % alerts,
//! precision v1 +0.47 pp (day-block LB +0.18) and recall +3.70 pp (LB +2.78). Its own stream on
//! 42 other non-judge days: 20 a day at 24.1 % v1 precision; on a third 42-day set, 21.5 a day at
//! 21.0 %. After 09:30 the same rule is 4–11 % precise, so it stays pre-market only. (That
//! evidence is v3's, at +12 %.)

use std::collections::HashMap;

use chrono::NaiveDate;
use market_archive::Archive;

use super::features::RunInputs;

pub const STRATEGY: &str = "running";
pub const VERSION: &str = "v4";

/// Band, dollars.
pub const BAND: (f64, f64) = (0.10, 25.0);
/// `req = clamp(K × vol, FLOOR, CAP)` (calibration: module docs).
pub const K: f64 = 2.5;
pub const FLOOR: f64 = 0.10;
pub const CAP: f64 = 0.25;
/// Dollars in the last 5 minutes (v1: $100k).
pub const DOLLARS5: f64 = 50_000.0;
/// Last 30 minutes' volume against ADV30 × 30 / 390 (v1: 5×).
pub const RVOL30: f64 = 3.0;
/// A runaway guard: at most this many running entries a day.
pub const MAX_PER_DAY: usize = 150;

/// **Pre-market climb** (v3, contest round 2, A2; module docs "Pre-market"): before 09:30 ET a
/// stock also enters at `PRE_REQ` off the 60-min low with `PRE_DOLLARS5` in 5 minutes and no
/// RVOL30 ratio, on the same fresh 1-hour high and band. v3 had +12 % (module docs, v4).
pub const PRE_REQ: f64 = 0.15;
pub const PRE_DOLLARS5: f64 = 10_000.0;
/// The reason a climb entry carries; also how a row is known to be one (no follow-up notices).
pub const PRE_REASON: &str = "pre-market climb";

/// Whether a row with these reasons was entered by the pre-market climb ([`PRE_REASON`]).
pub fn is_pre_market_climb(reasons: &[String]) -> bool {
    reasons.iter().any(|r| r == PRE_REASON)
}

/// The per-symbol facts the rule needs, from the archive's raw daily bars before the day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fact {
    /// Median daily range `(h − l) / l` over the last 20 raw daily bars (≥ 10 of them).
    pub vol: Option<f64>,
    /// Mean daily volume over the last 30 (≥ 10), the burst detector's ADV30 rule.
    pub adv: Option<f64>,
}

/// Why a symbol entered: the row's reasons.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub price: f64,
    pub base_low: f64,
    /// Seconds since the most recent bar at the 60-min low (the move's age).
    pub low_age_s: u32,
    pub gain: f64,
    pub req: f64,
    pub dollars5: f64,
    /// `None` without an ADV.
    pub rvol30: Option<f64>,
    /// Entered by the pre-market climb ([`PRE_REQ`]), not the all-day rule.
    pub pre_market: bool,
}

impl Entry {
    pub fn reasons(&self) -> Vec<String> {
        let mut v = vec![
            format!(
                "+{:.0}% off the 60-min low (needs {:.0}%)",
                self.gain * 100.0,
                self.req * 100.0
            ),
            "new 1-hour high".to_string(),
            format!("${} in 5 min", short_dollars(self.dollars5)),
        ];
        if self.pre_market {
            v.push(PRE_REASON.to_string());
        } else if let Some(r) = self.rvol30 {
            v.push(format!("{r:.1}× usual volume"));
        }
        v
    }
}

fn short_dollars(x: f64) -> String {
    if x >= 1e6 {
        format!("{:.1}M", x / 1e6)
    } else {
        format!("{:.0}k", x / 1e3)
    }
}

/// The required move for a symbol's facts.
pub fn required(f: Option<&Fact>) -> f64 {
    f.and_then(|f| f.vol)
        .map_or(CAP, |v| (K * v).clamp(FLOOR, CAP))
}

/// The all-day rule (module docs) on one barrier's inputs. `None`: no entry.
#[cfg(test)]
pub(crate) fn decide(x: &RunInputs, f: Option<&Fact>) -> Option<Entry> {
    decide_at(x, f, false)
}

/// The rule at a barrier of the pre-market session (`pre_market`) or not: the all-day rule,
/// and before 09:30 ET the pre-market climb when the all-day rule does not hold (module docs,
/// "Pre-market").
pub(crate) fn decide_at(x: &RunInputs, f: Option<&Fact>, pre_market: bool) -> Option<Entry> {
    if !(BAND.0..=BAND.1).contains(&x.price) || !x.fresh_high60 {
        return None;
    }
    if x.base_low.is_nan() || x.base_low <= 0.0 {
        return None;
    }
    let gain = x.price / x.base_low - 1.0;
    let rvol30 = f
        .and_then(|f| f.adv)
        .filter(|a| *a > 0.0)
        .map(|a| x.vol30 / (a * 30.0 / 390.0));
    let entry = |req: f64, pre_market: bool| Entry {
        price: x.price,
        base_low: x.base_low,
        low_age_s: x.base_low_ago * 15,
        gain,
        req,
        dollars5: x.dollars5,
        rvol30,
        pre_market,
    };
    let req = required(f);
    if x.dollars5 >= DOLLARS5 && gain >= req && !rvol30.is_some_and(|r| r < RVOL30) {
        return Some(entry(req, false));
    }
    if pre_market && x.dollars5 >= PRE_DOLLARS5 && gain >= PRE_REQ {
        return Some(entry(PRE_REQ, true));
    }
    None
}

/// [`Fact`]s for every symbol with enough raw daily bars before `day`. Reads up to 30 files of
/// `daily-bars/raw/` once per trading day, off the ingest path.
pub fn facts(archive: &Archive, day: NaiveDate) -> HashMap<String, Fact> {
    let dates: Vec<NaiveDate> = archive
        .raw_bar_dates()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| *d < day)
        .collect();
    let tail = &dates[dates.len().saturating_sub(30)..];
    let n = tail.len();
    let mut vols: HashMap<String, Vec<f64>> = HashMap::new();
    let mut ranges: HashMap<String, Vec<f64>> = HashMap::new();
    for (i, d) in tail.iter().enumerate() {
        let Some(b) = archive.read_raw_bars(*d).ok().flatten() else {
            continue;
        };
        for (s, bar) in &b.bars {
            if let Some(v) = bar.v {
                vols.entry(s.clone()).or_default().push(v as f64);
            }
            if i + 20 >= n
                && let (Some(h), Some(l)) = (bar.h, bar.l)
                && l > 0.0
                && h >= l
            {
                ranges.entry(s.clone()).or_default().push((h - l) / l);
            }
        }
    }
    let mut out: HashMap<String, Fact> = HashMap::new();
    for (s, v) in vols {
        if v.len() >= 10 {
            out.entry(s).or_default().adv = Some(v.iter().sum::<f64>() / v.len() as f64);
        }
    }
    for (s, mut r) in ranges {
        if r.len() >= 10 {
            r.sort_by(f64::total_cmp);
            let m = r.len() / 2;
            let med = if r.len() % 2 == 1 {
                r[m]
            } else {
                (r[m - 1] + r[m]) / 2.0
            };
            out.entry(s).or_default().vol = Some(med);
        }
    }
    out
}

#[cfg(test)]
mod calib;
#[cfg(test)]
mod movers;

#[cfg(test)]
mod tests {
    use super::*;

    fn x(price: f64, base_low: f64) -> RunInputs {
        RunInputs {
            price,
            fresh_high: true,
            fresh_high60: true,
            base_low,
            base_low_ago: 120,
            dollars5: 200_000.0,
            vol30: 1e6,
        }
    }

    /// Price-relative: +13 % enters a quiet $10 stock and not a wild $0.30 one.
    #[test]
    fn the_required_move_scales_with_the_symbols_own_range() {
        let quiet = Fact {
            vol: Some(0.05),
            adv: Some(1e6),
        };
        let wild = Fact {
            vol: Some(0.25),
            adv: Some(1e6),
        };
        assert!(decide(&x(11.3, 10.0), Some(&quiet)).is_some());
        assert!(decide(&x(11.2, 10.0), Some(&quiet)).is_none());
        assert!(decide(&x(0.339, 0.30), Some(&wild)).is_none());
        assert!(decide(&x(0.38, 0.30), Some(&wild)).is_some());
        // The floor: a stock that barely moves still needs +10 %.
        let flat = Fact {
            vol: Some(0.01),
            adv: Some(1e6),
        };
        assert!(decide(&x(10.9, 10.0), Some(&flat)).is_none());
        assert!(decide(&x(11.1, 10.0), Some(&flat)).is_some());
        // No facts: the cap.
        assert!(decide(&x(12.4, 10.0), None).is_none());
        assert!(decide(&x(12.6, 10.0), None).is_some());
    }

    #[test]
    fn it_needs_a_fresh_high_money_and_the_band() {
        let f = Fact {
            vol: Some(0.05),
            adv: Some(1e6),
        };
        let mut i = x(11.5, 10.0);
        assert!(decide(&i, Some(&f)).is_some());
        // Under an earlier session high is fine; under the last hour's high is not.
        i.fresh_high = false;
        assert!(decide(&i, Some(&f)).is_some());
        i.fresh_high60 = false;
        assert!(decide(&i, Some(&f)).is_none());
        let mut i = x(11.5, 10.0);
        i.dollars5 = 50_000.0;
        assert!(
            decide(&i, Some(&f)).is_some(),
            "v2: $50k in 5 minutes is enough"
        );
        i.dollars5 = 40_000.0;
        assert!(decide(&i, Some(&f)).is_none());
        // 30 minutes of 1M shares against an ADV of 3M: 4.3× usual, in since v2 (v1 needed 5×).
        let big = Fact {
            vol: Some(0.05),
            adv: Some(3e6),
        };
        assert!(decide(&x(11.5, 10.0), Some(&big)).is_some());
        // 30 minutes of 1M shares against an ADV of 10M: 1.3× usual, not enough.
        let busy = Fact {
            vol: Some(0.05),
            adv: Some(1e7),
        };
        assert!(decide(&x(11.5, 10.0), Some(&busy)).is_none());
        assert!(decide(&x(26.0, 20.0), None).is_none(), "above the band");
        assert!(decide(&x(0.13, 0.09), None).is_some(), "$0.10 is in");
    }

    /// v4: before 09:30 a +15 % climb on a fresh hour high with $10k in 5 minutes enters, with
    /// no RVOL30 ratio; the same inputs after the open do not.
    #[test]
    fn the_pre_market_climb_enters_at_fifteen_percent_with_ten_thousand_dollars() {
        // A busy name: 30 minutes of 1M shares is 1.3× its usual, under the all-day 3×.
        let busy = Fact {
            vol: Some(0.10),
            adv: Some(1e7),
        };
        let mut i = x(11.6, 10.0);
        i.dollars5 = 12_000.0;
        assert!(decide(&i, Some(&busy)).is_none(), "the all-day rule");
        assert!(
            decide_at(&i, Some(&busy), false).is_none(),
            "after the open"
        );
        let e = decide_at(&i, Some(&busy), true).expect("pre-market climb");
        assert!(e.pre_market);
        assert_eq!(e.req, PRE_REQ);
        assert_eq!(e.reasons().last().unwrap(), "pre-market climb");
        assert!(is_pre_market_climb(&e.reasons()));
        // Under +15 % (v3's +12 % no longer enters), under $10k, no fresh hour high or out of
        // band: no entry.
        assert!(decide_at(&x(11.45, 10.0), Some(&busy), true).is_none());
        assert!(decide_at(&x(11.25, 10.0), Some(&busy), true).is_none());
        i.dollars5 = 9_000.0;
        assert!(decide_at(&i, Some(&busy), true).is_none());
        let mut i = x(11.6, 10.0);
        i.dollars5 = 12_000.0;
        i.fresh_high60 = false;
        assert!(decide_at(&i, Some(&busy), true).is_none());
        assert!(
            decide_at(&x(28.0, 25.0), None, true).is_none(),
            "above the band"
        );
        // No facts at all (a new listing): the climb still applies before the open.
        let mut n = x(1.16, 1.0);
        n.dollars5 = 10_000.0;
        assert!(decide_at(&n, None, true).is_some_and(|e| e.pre_market));
    }

    /// v3 never changes what the all-day rule enters, pre-market or not.
    #[test]
    fn the_all_day_rule_wins_before_the_open_when_it_holds() {
        let quiet = Fact {
            vol: Some(0.02),
            adv: Some(1e6),
        };
        let e = decide_at(&x(11.05, 10.0), Some(&quiet), true).expect("all-day rule at +10 %");
        assert!(!e.pre_market);
        assert!(!is_pre_market_climb(&e.reasons()));
        assert_eq!(e.req, FLOOR);
        assert_eq!(
            decide_at(&x(11.5, 10.0), Some(&quiet), true).map(|e| e.req),
            decide(&x(11.5, 10.0), Some(&quiet)).map(|e| e.req)
        );
    }
}
