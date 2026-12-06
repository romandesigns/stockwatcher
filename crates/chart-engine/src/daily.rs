//! Daily (`1d`) and weekly (`1w`) bars: pure aggregation, no I/O. The server feeds it
//! (crates/server/src/daily_chart.rs) and the engine never maintains these timeframes (it keeps
//! one trading date of candles, `EngineConfig::drop_prior_dates_at_open`).
//!
//! # Where a day's bar comes from
//!
//! - **Earlier dates**: the provider's daily bar as the archive stores it
//!   (`market_archive::daily_bars`, Alpaca SIP `1Day`, `adjustment=raw`), put on the share basis
//!   of the chart's day by the splits known to take effect after it ([`adjust_for_splits`]).
//! - **The chart's own day** (today live, the replay day in practice): built from the engine's
//!   intraday candles of that date ([`day_from_candles`]), so it moves with the tape and in a
//!   replay holds nothing past the replay clock. The provider's bar for that date is never used,
//!   even when the archive has it (a replay of a past day must not see its end).
//!
//! # Session convention: regular-hours prices, whole-day volume
//!
//! The provider's daily bar is the exchanges' daily bar: open, high, low and close come from the
//! **regular session** (09:30 to the close, the official open and close), while volume and trade
//! count cover the **whole day**, pre-market and after-hours included (checked 2026-12-05 against
//! the archived tape of AAL on 2026-12-04: bar o 12.51 / l 12.23 = the regular session's, pre-market
//! high 12.64 not in the bar's 12.55, v 58.0 M between the regular session's 55.0 M and the whole
//! day's 59.8 M, n 98,863 of 98,868 prints). The day's own bar follows the same rule from the
//! candles: OHLC over its regular-session candles, volume and count over its pre-market, regular
//! and after-hours candles (the overnight session, 20:00 to 04:00, is left out, as the engine's
//! volume policy leaves it out). It therefore has no bar before 09:30 ET, as a daily chart on a
//! broker shows the previous day until the open. The extended-hours switch of the intraday chart
//! does not apply to these bars.
//!
//! One known difference: the official close prints in the closing cross just after 16:00, which
//! the engine files in the after-hours session, so until the provider's bar replaces it (the
//! nightly import) the day's close is the last regular-session price.
//!
//! # Times
//!
//! A day's bar sits at that date's regular open (09:30 ET, so DST moves its UTC time, never its
//! date); a week's at the regular open of the first trading day of its week. **Weeks start on
//! Monday** ([`week_of`]); a week whose Monday is a holiday starts on the Tuesday.

use crate::wire::CandleWire;
use chrono::{Datelike, Duration, NaiveDate};
use market_events::UnixNanos;
use market_events::session::{SessionKind, classify, et, is_trading_day};

/// One trading date's bar. Prices in dollars, as the provider and the candles give them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayBar {
    pub date: NaiveDate,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: u64,
    pub n: u64,
}

/// One split: prices of dates before `effective` are multiplied by `factor` (old/new shares) to
/// be on the basis from `effective` on (a 1-for-10 reverse split is 10), volumes divided by it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub effective: NaiveDate,
    pub factor: f64,
}

/// Puts `bars` on the share basis of `as_of`: each bar is multiplied by the factors of the splits
/// effective after its date and on or before `as_of`. Splits after `as_of` are ignored, so a
/// replay of a past day sees the prices as they were quoted then, never a later split.
pub fn adjust_for_splits(bars: &mut [DayBar], splits: &[Split], as_of: NaiveDate) {
    let known: Vec<&Split> = splits
        .iter()
        .filter(|s| s.effective <= as_of && s.factor.is_finite() && s.factor > 0.0)
        .collect();
    if known.is_empty() {
        return;
    }
    for b in bars.iter_mut() {
        let m: f64 = known
            .iter()
            .filter(|s| s.effective > b.date)
            .map(|s| s.factor)
            .product();
        if m != 1.0 {
            b.o *= m;
            b.h *= m;
            b.l *= m;
            b.c *= m;
            b.v = (b.v as f64 / m).round() as u64;
        }
    }
}

/// `date`'s bar from the engine's intraday candles (module docs: regular-session prices, the
/// whole day's volume). `None` until a regular-session candle exists. The candles may span other
/// dates (they are ignored) and must be ascending by `t`.
pub fn day_from_candles(date: NaiveDate, candles: &[CandleWire]) -> Option<DayBar> {
    let mut bar: Option<DayBar> = None;
    let (mut v, mut n) = (0u64, 0u64);
    for c in candles {
        let Some(s) = classify(UnixNanos(c.t_ns.max(c.t.saturating_mul(1_000_000)))) else {
            continue;
        };
        if s.date != date || s.kind == SessionKind::Overnight {
            continue;
        }
        v += c.v;
        n += c.n;
        if s.kind != SessionKind::Regular {
            continue;
        }
        match &mut bar {
            None => {
                bar = Some(DayBar {
                    date,
                    o: c.o,
                    h: c.h,
                    l: c.l,
                    c: c.c,
                    v: 0,
                    n: 0,
                })
            }
            Some(b) => {
                b.h = b.h.max(c.h);
                b.l = b.l.min(c.l);
                b.c = c.c;
            }
        }
    }
    bar.map(|b| DayBar { v, n, ..b })
}

/// The Monday of `date`'s week (weeks start on Monday).
pub fn week_of(date: NaiveDate) -> NaiveDate {
    date - Duration::days(date.weekday().num_days_from_monday() as i64)
}

/// The first trading day of the week starting `monday` (the NYSE calendar, which assumes every
/// weekday outside its years is one); `monday` itself when the whole week is closed.
pub fn first_trading_day(monday: NaiveDate) -> NaiveDate {
    (0..5)
        .map(|i| monday + Duration::days(i))
        .find(|d| is_trading_day(*d))
        .unwrap_or(monday)
}

/// Days folded into weeks, ascending by date: open of the first day, close of the last, the
/// extremes and the sums. Each week is labelled by its first trading day ([`first_trading_day`]),
/// so a week's bar keeps its date while its days arrive.
pub fn weeks(days: &[DayBar]) -> Vec<DayBar> {
    let mut out: Vec<DayBar> = Vec::new();
    let mut monday: Option<NaiveDate> = None;
    for d in days {
        let m = week_of(d.date);
        match out.last_mut() {
            Some(w) if monday == Some(m) => {
                w.h = w.h.max(d.h);
                w.l = w.l.min(d.l);
                w.c = d.c;
                w.v += d.v;
                w.n += d.n;
            }
            _ => {
                monday = Some(m);
                out.push(DayBar {
                    date: first_trading_day(m),
                    ..*d
                });
            }
        }
    }
    out
}

/// The bar's time: its date's regular open, 09:30 ET.
pub fn bar_time(date: NaiveDate) -> UnixNanos {
    et(date, 9, 30, 0, 0).unwrap_or_else(|| {
        // 09:30 is never inside a DST jump; kept total anyway.
        UnixNanos(
            date.and_hms_opt(14, 30, 0)
                .expect("valid time")
                .and_utc()
                .timestamp_nanos_opt()
                .unwrap_or_default(),
        )
    })
}

/// The wire candle of a bar dated `date` (a day, or a week by its first trading day). `open`
/// marks the bar still forming (the chart's own day, or its week).
pub fn wire(b: &DayBar, open: bool) -> CandleWire {
    let t = bar_time(b.date);
    CandleWire {
        t: t.0.div_euclid(1_000_000),
        t_ns: t.0,
        o: b.o,
        h: b.h,
        l: b.l,
        c: b.c,
        v: b.v,
        n: b.n,
        is_final: !open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_events::session::{et, sessions_for};

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn bar(date: &str, o: f64, h: f64, l: f64, c: f64, v: u64) -> DayBar {
        DayBar {
            date: d(date),
            o,
            h,
            l,
            c,
            v,
            n: 1,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn candle(
        date: NaiveDate,
        h: u32,
        m: u32,
        o: f64,
        hi: f64,
        lo: f64,
        c: f64,
        v: u64,
    ) -> CandleWire {
        let t = et(date, h, m, 0, 0).unwrap();
        CandleWire {
            t: t.0 / 1_000_000,
            t_ns: t.0,
            o,
            h: hi,
            l: lo,
            c,
            v,
            n: 1,
            is_final: true,
        }
    }

    #[test]
    fn the_days_bar_takes_regular_prices_and_the_whole_days_volume() {
        let day = d("2026-12-04");
        let prev = d("2026-12-03");
        let candles = vec![
            // The previous date's after-hours: another day.
            candle(prev, 19, 55, 9.0, 9.9, 8.0, 9.5, 1_000),
            // Overnight (20:00 the evening before belongs to `day`): left out.
            candle(prev, 20, 5, 9.5, 20.0, 1.0, 9.6, 5_000),
            // Pre-market: volume only, its high above the regular high is not the bar's.
            candle(day, 7, 0, 12.43, 12.64, 12.39, 12.57, 990),
            candle(day, 9, 30, 12.51, 12.55, 12.40, 12.45, 30_000),
            candle(day, 12, 0, 12.45, 12.50, 12.23, 12.30, 20_000),
            candle(day, 15, 55, 12.30, 12.32, 12.24, 12.24, 5_000),
            // After-hours: volume only.
            candle(day, 16, 0, 12.24, 12.26, 12.19, 12.20, 3_700),
        ];
        let b = day_from_candles(day, &candles).unwrap();
        assert_eq!((b.o, b.h, b.l, b.c), (12.51, 12.55, 12.23, 12.24));
        assert_eq!(b.v, 990 + 30_000 + 20_000 + 5_000 + 3_700);
        assert_eq!(b.n, 5);
        // Before the open there is no bar, only pre-market volume.
        assert_eq!(day_from_candles(day, &candles[..3]), None);
        assert_eq!(day_from_candles(d("2026-12-07"), &candles), None);
    }

    #[test]
    fn an_early_close_ends_the_regular_session_at_13_00() {
        let day = d("2026-11-27");
        let candles = vec![
            candle(day, 12, 55, 5.0, 5.1, 4.9, 5.05, 100),
            // 13:00 on the day after Thanksgiving is after-hours: no price, volume yes.
            candle(day, 13, 0, 5.05, 9.0, 5.0, 8.0, 50),
        ];
        let b = day_from_candles(day, &candles).unwrap();
        assert_eq!((b.h, b.c, b.v), (5.1, 5.05, 150));
    }

    #[test]
    fn the_bar_sits_at_the_regular_open_on_both_sides_of_dst() {
        // 2026-03-06 (EST, UTC-5) and 2026-03-09 (EDT, UTC-4): 09:30 ET either way.
        assert_eq!(
            bar_time(d("2026-03-06")),
            et(d("2026-03-06"), 9, 30, 0, 0).unwrap()
        );
        let before = bar_time(d("2026-03-06")).0 / 1_000_000_000 % 86_400;
        let after = bar_time(d("2026-03-09")).0 / 1_000_000_000 % 86_400;
        assert_eq!((before, after), (14 * 3600 + 1800, 13 * 3600 + 1800));
        // November: back to EST.
        let nov = bar_time(d("2026-11-02")).0 / 1_000_000_000 % 86_400;
        assert_eq!(nov, 14 * 3600 + 1800);
        // And it is inside that date's regular session.
        let reg = sessions_for(d("2026-03-09"))
            .into_iter()
            .find(|s| s.0.kind == SessionKind::Regular)
            .unwrap();
        assert_eq!(bar_time(d("2026-03-09")), reg.1);
    }

    #[test]
    fn weeks_start_on_monday_and_fold_their_days() {
        let days = vec![
            bar("2026-02-27", 1.0, 1.5, 0.9, 1.2, 10), // Friday: its own week
            bar("2026-03-02", 1.2, 1.3, 1.1, 1.25, 20), // Monday
            bar("2026-03-04", 1.25, 2.0, 1.0, 1.9, 30),
            bar("2026-03-06", 1.9, 1.95, 1.5, 1.6, 40), // Friday
            bar("2026-03-09", 1.6, 1.7, 1.55, 1.65, 50), // next Monday, after DST began
        ];
        let w = weeks(&days);
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].date, d("2026-02-23"));
        assert_eq!((w[0].o, w[0].c, w[0].v), (1.0, 1.2, 10));
        assert_eq!(w[1].date, d("2026-03-02"));
        assert_eq!(
            (w[1].o, w[1].h, w[1].l, w[1].c, w[1].v, w[1].n),
            (1.2, 2.0, 1.0, 1.6, 90, 3)
        );
        assert_eq!(w[2].date, d("2026-03-09"));
        assert_eq!(week_of(d("2026-03-08")), d("2026-03-02")); // Sunday belongs to the week before
        assert_eq!(week_of(d("2026-03-09")), d("2026-03-09"));
    }

    #[test]
    fn a_week_whose_monday_is_a_holiday_starts_on_tuesday() {
        // 2026-01-19 is Martin Luther King, Jr. Day.
        let days = vec![
            bar("2026-01-20", 3.0, 3.2, 2.9, 3.1, 5),
            bar("2026-01-23", 3.1, 3.6, 3.0, 3.5, 7),
        ];
        let w = weeks(&days);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].date, d("2026-01-20"));
        assert_eq!(
            wire(&w[0], true).t_ns,
            et(d("2026-01-20"), 9, 30, 0, 0).unwrap().0
        );
        // Thanksgiving week: Thursday closed, the week still folds Mon-Fri.
        let tg = vec![
            bar("2026-11-23", 1.0, 1.1, 0.9, 1.0, 1),
            bar("2026-11-25", 1.0, 1.4, 1.0, 1.3, 1),
            bar("2026-11-27", 1.3, 1.5, 1.2, 1.45, 1),
        ];
        let w = weeks(&tg);
        assert_eq!(
            (w.len(), w[0].date, w[0].c, w[0].v),
            (1, d("2026-11-23"), 1.45, 3)
        );
        // A holiday Friday (Good Friday 2026-04-03) leaves the week starting on its Monday.
        assert_eq!(first_trading_day(d("2026-03-30")), d("2026-03-30"));
    }

    #[test]
    fn a_partial_week_is_the_days_so_far() {
        let days = vec![
            bar("2026-12-01", 2.0, 2.2, 1.9, 2.1, 100),
            bar("2026-12-02", 2.1, 2.5, 2.0, 2.4, 50),
        ];
        let w = weeks(&days);
        assert_eq!(
            (w.len(), w[0].date, w[0].o, w[0].h, w[0].c, w[0].v),
            (1, d("2026-11-30"), 2.0, 2.5, 2.4, 150)
        );
        assert!(!wire(&w[0], true).is_final);
        assert!(wire(&w[0], false).is_final);
    }

    #[test]
    fn splits_adjust_earlier_bars_only_up_to_the_charts_day() {
        let mut bars = vec![
            bar("2026-10-01", 0.10, 0.12, 0.09, 0.11, 1_000_000),
            bar("2026-10-02", 0.11, 0.11, 0.10, 0.10, 2_000_000),
            bar("2026-10-05", 1.00, 1.20, 0.95, 1.10, 100_000),
        ];
        // A 1-for-10 reverse split effective 2026-10-05, and a later 2-for-1 one.
        let splits = [
            Split {
                effective: d("2026-10-05"),
                factor: 10.0,
            },
            Split {
                effective: d("2026-10-20"),
                factor: 0.5,
            },
        ];
        let mut replay = bars.clone();
        adjust_for_splits(&mut bars, &splits, d("2026-10-07"));
        assert!((bars[0].c - 1.1).abs() < 1e-9 && bars[0].v == 100_000);
        assert!((bars[1].o - 1.1).abs() < 1e-9 && bars[1].v == 200_000);
        assert_eq!(bars[2].c, 1.10, "on or after the effective date: unchanged");
        // A replay of 2026-10-02 must not see the split of 10-05.
        adjust_for_splits(&mut replay, &splits, d("2026-10-02"));
        assert_eq!(replay[0].c, 0.11);
        // Both splits known: 10 x 0.5.
        let mut both = vec![bar("2026-10-01", 0.10, 0.12, 0.09, 0.11, 1_000_000)];
        adjust_for_splits(&mut both, &splits, d("2026-10-21"));
        assert!((both[0].c - 0.55).abs() < 1e-9 && both[0].v == 200_000);
    }
}
