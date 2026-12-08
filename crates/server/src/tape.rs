//! Layer 2, the tape mark, and Layer 1's daily-trend tag on every Runners-pipeline alert (owner,
//! 2026-12-08: "implement now ... make the related UI intuitive in the stock list item and inside
//! the stock chart"; design Option B, glyphs). **Display only**: nothing here feeds a detector, a
//! limit, a push decision or a push text. The mark is computed *after* the notice has been handed
//! on to the alerts task (`crate::spread::spawn_stage`), so it cannot delay, add, hide or change an
//! alert; it reaches the row a moment later, like b-good-1's confidence chip.
//!
//! # The tape mark (Cohen tape reading, as three measurable reads)
//!
//! Over the [`WINDOW_NS`] (30 s) up to the alert's `at_ns`, from the SIP prints that may set a
//! last sale (`market_events::trade_effect(..).updates_ohlc`, the chart's own rule) and the NBBO in
//! force at each print (the newest market quote at or before it: `bid > 0`, `ask > bid`):
//!
//! 1. **At the ask**: the share of the window's volume printed at or above the ask
//!    ([`TapeMark::at_ask`]), against the share at or below the bid ([`TapeMark::at_bid`]). Leans
//!    buy when more traded at the ask than at the bid.
//! 2. **Top of book**: the time-weighted mean bid size over the window against the mean ask size
//!    ([`TapeMark::book`], bid ÷ ask). Leans buy above 1. This is the best bid and ask only: the
//!    provider has no depth (`L2-DATA-CHECK.md`, "Depth"), and every surface says so.
//! 3. **Speed**: prints per second in the window against the minute before it
//!    ([`PRIOR_NS`], [`TapeMark::rate_x`]; the prior rate floors at one print a minute, so a quiet
//!    stock waking up reads as a large multiple, not a division by zero). Leans buy above 1.
//!
//! [`Strength`]: all three lean buy = strong, two = mixed, one or none = weak.
//!
//! **No guess, ever.** No market quote in the [`QUOTES_BACK_NS`] up to the alert, or no print
//! with an NBBO in force inside the window: no mark at all (`None`). A failed or refused request
//! is no mark too.
//!
//! The histogram the chart draws behind the alert marker is [`TapeMark::buckets`]: [`BUCKETS`]
//! slices of the window, each its volume at the ask (up) and at the bid (down), scaled so the
//! busiest slice is 1. It is neutral on the chart (no buy-green / sell-red): the accent stays on
//! the momentum edge and the alert marker (owner's 60/30/10 rule).
//!
//! # Where the prints and quotes come from
//!
//! The live stream keeps no quotes and only the last few prints per symbol (`crate::market`,
//! `TAPE_HISTORY`), so the window is fetched from Alpaca's historical endpoints with the spread
//! stage's keys and host (`crate::spread::QuoteSource`): the quotes of the 60 s up to the alert
//! (newest first, at most [`QUOTE_PAGE`]) and the prints of the 90 s up to it (oldest first, at most
//! [`TRADE_PAGE`]). Each request is bounded by [`crate::spread::FETCH_TIMEOUT`].
//!
//! The research measurement (`examples/tape_measure.rs`) runs this module's [`score`] over the
//! archived prints and the backfilled quotes-5y NBBO with the same windows and the same page cap,
//! so the numbers on the screen are the numbers that were measured.
//!
//! # The trend tag (Layer 1)
//!
//! [`trend`]: the alert price against the 200-session average of the daily closes before the alert
//! day (the `1d` chart's own bars, `crate::daily_chart`, split-adjusted to the alert day), and the
//! average's slope over 5 sessions. Fewer than 200 closes: no tag. `With` = above a rising average,
//! `Against` = below a falling one, else `Mixed`. Layer 1's report measured it as "lower risk,
//! fewer runners" (less lost per trade, fewer +10 % hits), never as "a better alert".

use serde::Serialize;

/// The window read before the alert.
pub const WINDOW_NS: i64 = 30_000_000_000;
/// The minute before the window: the speed baseline.
pub const PRIOR_NS: i64 = 60_000_000_000;
/// How far back quotes are fetched: the spread's own 60 s, so a quote in force at the window's
/// start is seen.
pub const QUOTES_BACK_NS: i64 = 60_000_000_000;
/// Quotes asked for (newest first). One page covers a busy small cap's minute.
pub const QUOTE_PAGE: u32 = 10_000;
/// Prints asked for (oldest first) over [`WINDOW_NS`] + [`PRIOR_NS`].
pub const TRADE_PAGE: u32 = 10_000;
/// Histogram slices of the window (5 s each).
pub const BUCKETS: usize = 6;
/// Sessions in the trend's average, and the slope's look-back.
pub const MA_DAYS: usize = 200;
pub const SLOPE_DAYS: usize = 5;

/// One NBBO update with sizes (sizes as the provider sends them: shares since 2025-11-03, round
/// lots before; only their ratio is used).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BookQuote {
    pub at_ns: i64,
    pub bid: f64,
    pub ask: f64,
    pub bid_size: f64,
    pub ask_size: f64,
}

impl BookQuote {
    fn market(&self) -> bool {
        self.bid.is_finite() && self.ask.is_finite() && self.bid > 0.0 && self.ask > self.bid
    }
}

/// One print that may set a last sale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    pub at_ns: i64,
    pub price: f64,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    Strong,
    Mixed,
    Weak,
}

/// The tape mark (module docs). Serialized as the row's and the ledger's `tape`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TapeMark {
    pub strength: Strength,
    /// How many of the three reads lean buy (0–3).
    pub leans: u8,
    /// Share of the window's volume at or above the ask, and at or below the bid (0–1).
    pub at_ask: f64,
    pub at_bid: f64,
    /// Time-weighted mean bid size ÷ mean ask size over the window (top of book only).
    pub book: Option<f64>,
    /// Prints per second in the window, and that against the minute before.
    pub rate: f64,
    pub rate_x: f64,
    /// 1–3 chevrons: under 1.5×, under 3×, 3× or more.
    pub speed: u8,
    /// Prints read in the window (with an NBBO in force).
    pub trades: u32,
    /// [`BUCKETS`] × `[at ask, at bid]`, the busiest slice's total = 1 (module docs).
    pub buckets: Vec<[f64; 2]>,
    pub window_s: u32,
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// The tape mark over `quotes` and `prints` (any order) for an alert at `at_ns` (module docs).
pub fn score(quotes: &[BookQuote], prints: &[Print], at_ns: i64) -> Option<TapeMark> {
    let mut q: Vec<BookQuote> = quotes
        .iter()
        .copied()
        .filter(|q| q.at_ns <= at_ns && at_ns - q.at_ns <= QUOTES_BACK_NS && q.market())
        .collect();
    if q.is_empty() {
        return None;
    }
    q.sort_by_key(|q| q.at_ns);
    let mut p: Vec<Print> = prints
        .iter()
        .copied()
        .filter(|p| p.at_ns <= at_ns && p.size > 0 && p.price.is_finite() && p.price > 0.0)
        .collect();
    p.sort_by_key(|p| p.at_ns);
    let start = at_ns - WINDOW_NS;
    let prior_start = start - PRIOR_NS;

    let (mut ask_v, mut bid_v, mut all_v) = (0u64, 0u64, 0u64);
    let mut buckets = [[0f64; 2]; BUCKETS];
    let mut n_window = 0u32;
    let mut n_prior = 0u32;
    let mut qi = 0usize;
    let mut in_force: Option<BookQuote> = None;
    let slice = WINDOW_NS / BUCKETS as i64;
    for t in &p {
        if t.at_ns < prior_start {
            continue;
        }
        if t.at_ns < start {
            n_prior += 1;
            continue;
        }
        while qi < q.len() && q[qi].at_ns <= t.at_ns {
            in_force = Some(q[qi]);
            qi += 1;
        }
        let Some(b) = in_force else { continue };
        n_window += 1;
        all_v += t.size;
        let k = (((t.at_ns - start) / slice) as usize).min(BUCKETS - 1);
        if t.price >= b.ask {
            ask_v += t.size;
            buckets[k][0] += t.size as f64;
        } else if t.price <= b.bid {
            bid_v += t.size;
            buckets[k][1] += t.size as f64;
        }
    }
    if n_window == 0 || all_v == 0 {
        return None;
    }

    // The book's time-weighted sizes over [start, at]: each quote holds until the next.
    let (mut bs, mut as_, mut span) = (0f64, 0f64, 0f64);
    for (i, x) in q.iter().enumerate() {
        let from = x.at_ns.max(start);
        let to = q.get(i + 1).map_or(at_ns, |n| n.at_ns).min(at_ns);
        if to <= from {
            continue;
        }
        let w = (to - from) as f64;
        bs += x.bid_size * w;
        as_ += x.ask_size * w;
        span += w;
    }
    let book = (span > 0.0 && bs > 0.0 && as_ > 0.0).then(|| round4(bs / as_));

    let at_ask = ask_v as f64 / all_v as f64;
    let at_bid = bid_v as f64 / all_v as f64;
    let rate = n_window as f64 / (WINDOW_NS as f64 / 1e9);
    let prior_rate = (n_prior as f64 / (PRIOR_NS as f64 / 1e9)).max(1.0 / 60.0);
    let rate_x = rate / prior_rate;
    let leans = u8::from(at_ask > at_bid)
        + u8::from(book.is_some_and(|b| b > 1.0))
        + u8::from(rate_x > 1.0);
    let strength = match leans {
        3 => Strength::Strong,
        2 => Strength::Mixed,
        _ => Strength::Weak,
    };
    let speed = if rate_x >= 3.0 {
        3
    } else if rate_x >= 1.5 {
        2
    } else {
        1
    };
    let peak = buckets.iter().map(|b| b[0] + b[1]).fold(0f64, f64::max);
    let buckets = buckets
        .iter()
        .map(|b| {
            if peak > 0.0 {
                [round4(b[0] / peak), round4(b[1] / peak)]
            } else {
                [0.0, 0.0]
            }
        })
        .collect();
    Some(TapeMark {
        strength,
        leans,
        at_ask: round4(at_ask),
        at_bid: round4(at_bid),
        book,
        rate: round4(rate),
        rate_x: round4(rate_x),
        speed,
        trades: n_window,
        buckets,
        window_s: (WINDOW_NS / 1_000_000_000) as u32,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrendSide {
    With,
    Against,
    Mixed,
}

/// The daily-trend tag (module docs). Serialized as the row's and the ledger's `trend`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TrendTag {
    /// The 200-session average of the closes before the alert day (alert day's share basis).
    pub ma200: f64,
    /// The alert price against it: +0.38 = 38 % above.
    pub vs_ma: f64,
    /// The average now against 5 sessions earlier (+0.004 = up 0.4 %); `None` with < 205 closes.
    pub slope: Option<f64>,
    pub side: TrendSide,
}

/// The trend tag for an alert at `price` over `closes` (oldest first, sessions before the alert
/// day). `None` with fewer than [`MA_DAYS`] closes or a non-price.
pub fn trend(closes: &[f64], price: f64) -> Option<TrendTag> {
    let c: Vec<f64> = closes
        .iter()
        .copied()
        .filter(|c| c.is_finite() && *c > 0.0)
        .collect();
    if c.len() < MA_DAYS || !(price.is_finite() && price > 0.0) {
        return None;
    }
    let n = c.len();
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    let ma = mean(&c[n - MA_DAYS..]);
    let slope = (n >= MA_DAYS + SLOPE_DAYS)
        .then(|| mean(&c[n - MA_DAYS - SLOPE_DAYS..n - SLOPE_DAYS]))
        .map(|before| ma / before - 1.0);
    let above = price > ma;
    let side = match (above, slope) {
        (true, Some(s)) if s > 0.0 => TrendSide::With,
        (false, Some(s)) if s < 0.0 => TrendSide::Against,
        _ => TrendSide::Mixed,
    };
    Some(TrendTag {
        ma200: (ma * 10_000.0).round() / 10_000.0,
        vs_ma: round4(price / ma - 1.0),
        slope: slope.map(|s| (s * 1_000_000.0).round() / 1_000_000.0),
        side,
    })
}

// ---------------------------------------------------------------------------------------- live

/// One element of Alpaca's `quotes` with the sizes (the spread's parser drops them).
#[derive(serde::Deserialize)]
struct RawQuote {
    t: String,
    #[serde(default)]
    bp: f64,
    #[serde(default)]
    ap: f64,
    #[serde(default, rename = "bs")]
    bid_size: f64,
    #[serde(default, rename = "as")]
    ask_size: f64,
}

#[derive(serde::Deserialize)]
struct QuotesPage {
    #[serde(default)]
    quotes: Option<Vec<RawQuote>>,
}

/// One element of Alpaca's `trades`.
#[derive(serde::Deserialize)]
struct RawTrade {
    t: String,
    #[serde(default)]
    p: f64,
    #[serde(default)]
    s: u64,
    #[serde(default)]
    c: Vec<String>,
    #[serde(default)]
    z: String,
}

#[derive(serde::Deserialize)]
struct TradesPage {
    #[serde(default)]
    trades: Option<Vec<RawTrade>>,
}

fn ns_of(t: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()?
        .with_timezone(&chrono::Utc)
        .timestamp_nanos_opt()
}

/// A quotes page with sizes; a time that does not parse is skipped.
pub fn parse_book(body: &[u8]) -> Result<Vec<BookQuote>, String> {
    let page: QuotesPage = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(page
        .quotes
        .unwrap_or_default()
        .into_iter()
        .filter_map(|q| {
            Some(BookQuote {
                at_ns: ns_of(&q.t)?,
                bid: q.bp,
                ask: q.ap,
                bid_size: q.bid_size,
                ask_size: q.ask_size,
            })
        })
        .collect())
}

/// A trades page, keeping the prints that may set a last sale (the chart's rule).
pub fn parse_prints(body: &[u8]) -> Result<Vec<Print>, String> {
    let page: TradesPage = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(page
        .trades
        .unwrap_or_default()
        .into_iter()
        .filter(|t| {
            market_events::trade_effect(&t.c, market_events::Tape::from_code(&t.z)).updates_ohlc
        })
        .filter_map(|t| {
            Some(Print {
                at_ns: ns_of(&t.t)?,
                price: t.p,
                size: t.s,
            })
        })
        .collect())
}

/// The trend tag for `symbol` at `price` on the alert's trading day, from the `1d` chart's store
/// (blocking file reads on first use of a symbol: call off the async workers). `None` without a
/// store, with too few closes, or for a symbol not in the index.
pub fn trend_live(
    market: &crate::market::Market,
    symbol: &str,
    at_ns: i64,
    price: f64,
) -> Option<TrendTag> {
    let store = market.daily_store()?;
    let day = market_events::session::trading_date(market_events::UnixNanos(at_ns));
    store.warm(symbol, || {});
    let closes: Vec<f64> = store.days(symbol, day).iter().map(|d| d.c).collect();
    trend(&closes, price)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;
    const AT: i64 = 1_000 * S;

    fn q(at_s: f64, bid: f64, ask: f64, bs: f64, asz: f64) -> BookQuote {
        BookQuote {
            at_ns: (at_s * S as f64) as i64,
            bid,
            ask,
            bid_size: bs,
            ask_size: asz,
        }
    }
    fn p(at_s: f64, price: f64, size: u64) -> Print {
        Print {
            at_ns: (at_s * S as f64) as i64,
            price,
            size,
        }
    }

    #[test]
    fn all_three_reads_leaning_buy_is_strong() {
        // A bid three times the ask all window; prints mostly at the ask; 12 prints in the window
        // against 2 in the minute before.
        let quotes = [q(950.0, 2.00, 2.02, 300.0, 100.0)];
        let mut prints = vec![p(945.0, 2.01, 100), p(960.0, 2.01, 100)];
        for i in 0..12 {
            prints.push(p(
                971.0 + i as f64 * 2.0,
                if i < 9 { 2.02 } else { 2.00 },
                100,
            ));
        }
        let m = score(&quotes, &prints, AT).unwrap();
        assert_eq!(m.strength, Strength::Strong);
        assert_eq!(m.leans, 3);
        assert_eq!(m.trades, 12);
        assert_eq!(m.at_ask, 0.75);
        assert_eq!(m.at_bid, 0.25);
        assert_eq!(m.book, Some(3.0));
        // 12 / 30 s = 0.4 /s against 2 / 60 s: 12×.
        assert_eq!(m.rate, 0.4);
        assert_eq!(m.rate_x, 12.0);
        assert_eq!(m.speed, 3);
        assert_eq!(m.buckets.len(), BUCKETS);
        assert!(m.buckets.iter().any(|b| b[0] + b[1] == 1.0));
    }

    #[test]
    fn two_reads_are_mixed_and_one_is_weak() {
        // Bid-heavy prints (sell), the ask bigger than the bid, faster: one lean = weak.
        let quotes = [q(950.0, 2.00, 2.02, 100.0, 400.0)];
        let mut prints: Vec<Print> = (0..6).map(|i| p(975.0 + i as f64, 2.00, 100)).collect();
        let m = score(&quotes, &prints, AT).unwrap();
        assert_eq!((m.leans, m.strength), (1, Strength::Weak));
        // Now most at the ask: two leans = mixed.
        prints = (0..6).map(|i| p(975.0 + i as f64, 2.02, 100)).collect();
        let m = score(&quotes, &prints, AT).unwrap();
        assert_eq!((m.leans, m.strength), (2, Strength::Mixed));
    }

    #[test]
    fn no_quote_or_no_print_in_the_window_is_no_mark() {
        let prints = [p(990.0, 2.02, 100)];
        assert_eq!(score(&[], &prints, AT), None, "no quote at all");
        // Only a quote older than 60 s: none in the window.
        assert_eq!(score(&[q(939.0, 2.0, 2.02, 1.0, 1.0)], &prints, AT), None);
        // Only non-market quotes (crossed, one-sided).
        assert_eq!(
            score(
                &[
                    q(990.0, 2.03, 2.02, 1.0, 1.0),
                    q(991.0, 0.0, 2.02, 1.0, 1.0)
                ],
                &prints,
                AT
            ),
            None
        );
        // A quote, but no print in the window.
        assert_eq!(
            score(&[q(990.0, 2.0, 2.02, 1.0, 1.0)], &[p(960.0, 2.0, 100)], AT),
            None
        );
        // A print before any quote is in force is not read.
        assert_eq!(
            score(&[q(995.0, 2.0, 2.02, 1.0, 1.0)], &[p(990.0, 2.02, 100)], AT),
            None
        );
    }

    #[test]
    fn prints_after_the_alert_and_quotes_after_it_are_never_read() {
        let quotes = [
            q(980.0, 2.0, 2.02, 100.0, 100.0),
            q(1_001.0, 3.0, 3.02, 900.0, 1.0),
        ];
        let prints = [p(990.0, 2.02, 100), p(1_000.5, 3.02, 10_000)];
        let m = score(&quotes, &prints, AT).unwrap();
        assert_eq!(m.trades, 1);
        assert_eq!(m.book, Some(1.0));
    }

    #[test]
    fn the_nbbo_in_force_is_the_newest_at_or_before_each_print() {
        // 2.02 is the ask until 985 s, then the bid: the same price reads ask, then bid.
        let quotes = [
            q(975.0, 2.00, 2.02, 1.0, 1.0),
            q(985.0, 2.02, 2.04, 1.0, 1.0),
        ];
        let prints = [p(980.0, 2.02, 100), p(990.0, 2.02, 300)];
        let m = score(&quotes, &prints, AT).unwrap();
        assert_eq!((m.at_ask, m.at_bid), (0.25, 0.75));
    }

    #[test]
    fn a_quiet_minute_floors_the_speed_baseline() {
        let quotes = [q(980.0, 2.0, 2.02, 1.0, 1.0)];
        let m = score(&quotes, &[p(990.0, 2.02, 100)], AT).unwrap();
        // 1 / 30 s against the floor of 1 / 60 s: 2×.
        assert_eq!((m.rate_x, m.speed), (2.0, 2));
    }

    #[test]
    fn the_trend_needs_200_closes_and_reads_side_and_slope() {
        let rising: Vec<f64> = (0..210).map(|i| 1.0 + i as f64 * 0.01).collect();
        assert_eq!(trend(&rising[..199], 5.0), None, "199 closes");
        let t = trend(&rising, 5.0).unwrap();
        assert_eq!(t.side, TrendSide::With);
        assert!(t.slope.unwrap() > 0.0 && t.vs_ma > 0.0);
        let falling: Vec<f64> = rising.iter().rev().copied().collect();
        let t = trend(&falling, 0.5).unwrap();
        assert_eq!(t.side, TrendSide::Against);
        // Above a falling average: mixed.
        assert_eq!(trend(&falling, 9.0).unwrap().side, TrendSide::Mixed);
        // 200..204 closes: a side but no slope, so mixed.
        let t = trend(&rising[..202], 9.0).unwrap();
        assert_eq!((t.slope, t.side), (None, TrendSide::Mixed));
        assert_eq!(trend(&rising, f64::NAN), None);
    }

    #[test]
    fn alpaca_pages_parse_with_sizes_and_the_sale_rule() {
        let body = br#"{"quotes":[{"t":"2026-11-19T14:30:00.5Z","bp":2.0,"ap":2.02,"bs":300,"as":100,"c":["R"]},{"t":"bad","bp":1,"ap":2}],"next_page_token":null}"#;
        let qs = parse_book(body).unwrap();
        assert_eq!(qs.len(), 1);
        assert_eq!((qs[0].bid_size, qs[0].ask_size), (300.0, 100.0));
        let body = br#"{"trades":[
            {"t":"2026-11-19T14:30:00.6Z","p":2.02,"s":100,"c":["@"],"z":"C","x":"V","i":1},
            {"t":"2026-11-19T14:30:00.7Z","p":9.99,"s":50,"c":["@","Z"],"z":"C"},
            {"t":"2026-11-19T14:30:00.8Z","p":2.01,"s":40,"c":["@","I"],"z":"C"}
        ]}"#;
        let ps = parse_prints(body).unwrap();
        // Out-of-sequence (`Z`) does not set a last sale; an odd lot (`I`) is kept as the chart
        // engine keeps it (or not) by the same table.
        assert!(ps.iter().all(|p| p.price != 9.99));
        assert!(!ps.is_empty());
        assert!(parse_prints(b"<html>").is_err());
    }
}
