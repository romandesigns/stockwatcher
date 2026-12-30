//! What the pages show, worked out: every trade with its review and alert, the totals, the
//! comparisons and how each rule has done.
//!
//! ```text
//! { rev, acct,
//!   trades: [{ id, symbol, side, qty, day, time?, endDay, endTime?, entry, exit, result, running,
//!              risk?, review, alert?: { time, price?, kind, when: "before"|"after"|"day" } }],  newest first
//!   open: [{ symbol, day, qty, entry }], orphans, todo,
//!   stats: { trades, wins, losses, total, average, rate, averageWin, averageLoss, need? },
//!   groups: [{ name, rows: [{ name, trades, wins, total, average, few }] }],
//!   rules: [{ id, text, on, yes?: {trades, average}, no?: {trades, average} }],
//!   enough }
//! ```

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use paper_broker::Side;
use paper_broker::trades::RoundTrip;
use serde::Serialize;
use serde_json::{Value, json};

use super::pair::{Open, Paired};
use super::{Acct, DayRang, Review, Rule};

/// Fewer trades than this in a row is too few to judge, and the pages say so.
const FEW: usize = 5;
/// About this many before the totals mean much.
const ENOUGH: usize = 20;
/// Half a cent: a trade that ended even is neither won nor lost.
const EVEN: f64 = 0.005;

pub struct Trade {
    id: String,
    symbol: String,
    side: Side,
    qty: f64,
    day: NaiveDate,
    at: Option<u32>,
    end_day: NaiveDate,
    end_at: Option<u32>,
    entry: f64,
    exit: f64,
    result: f64,
}

#[derive(Default)]
pub struct Trades {
    /// In the order they ended (practice: were made).
    trades: Vec<Trade>,
    open: Vec<Open>,
    orphans: usize,
}

pub fn real(p: Paired) -> Trades {
    let trades = p.trips.into_iter().map(|t| Trade {
        id: t.id,
        symbol: t.symbol,
        side: Side::Buy,
        qty: t.qty,
        day: t.day,
        at: t.at,
        end_day: t.end_day,
        end_at: t.end_at,
        entry: t.entry,
        exit: t.exit,
        result: t.result,
    });
    Trades {
        trades: trades.collect(),
        open: p.open,
        orphans: p.orphans,
    }
}

fn et(ms: i64) -> (NaiveDate, u32) {
    chrono_tz::America::New_York
        .timestamp_millis_opt(ms)
        .single()
        .map_or((NaiveDate::default(), 0), |t| {
            (t.date_naive(), t.num_seconds_from_midnight())
        })
}

/// One simulator's finished trades: `(log, [(id, made at, trip)])`.
pub type TripLog = (char, Vec<(u64, i64, RoundTrip)>);

/// The simulators' finished trades.
pub fn practice(logs: [TripLog; 2]) -> Trades {
    let mut all: Vec<(i64, Trade)> = Vec::new();
    for (log, trips) in logs {
        for (id, made_at, t) in trips {
            let ((day, at), (end_day, end_at)) = (et(t.opened_at), et(t.closed_at));
            let each = |micros: i64| micros as f64 / 1e6 / t.qty.max(1) as f64;
            let trade = Trade {
                id: format!("{log}{id}"),
                side: t.side,
                qty: t.qty as f64,
                day,
                at: Some(at),
                end_day,
                end_at: Some(end_at),
                entry: each(t.entry_micros),
                exit: each(t.exit_micros),
                result: t.result_micros() as f64 / 1e6,
                symbol: t.symbol,
            };
            all.push((made_at, trade));
        }
    }
    // Replayed days come in any order, so practice runs in the order it was done.
    all.sort_by_key(|(made, _)| *made);
    Trades {
        trades: all.into_iter().map(|(_, t)| t).collect(),
        ..Trades::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    trades: usize,
    wins: usize,
    losses: usize,
    total: f64,
    average: f64,
    /// Share of all trades that won.
    rate: f64,
    average_win: f64,
    average_loss: f64,
    /// The share that must win to break even at this size of win and loss.
    #[serde(skip_serializing_if = "Option::is_none")]
    need: Option<f64>,
}

fn stats(results: impl Iterator<Item = f64>) -> Stats {
    let (mut s, mut won, mut lost) = (Stats::default(), 0.0, 0.0);
    for r in results {
        s.trades += 1;
        s.total += r;
        if r >= EVEN {
            s.wins += 1;
            won += r;
        } else if r <= -EVEN {
            s.losses += 1;
            lost -= r;
        }
    }
    let per = |sum: f64, n: usize| if n > 0 { sum / n as f64 } else { 0.0 };
    s.average = per(s.total, s.trades);
    s.rate = per(s.wins as f64, s.trades);
    s.average_win = per(won, s.wins);
    s.average_loss = per(lost, s.losses);
    s.need =
        (s.wins > 0 && s.losses > 0).then(|| s.average_loss / (s.average_win + s.average_loss));
    s
}

fn clock(at: u32) -> String {
    format!("{:02}:{:02}:{:02}", at / 3600, at / 60 % 60, at % 60)
}

/// How the alert stood to the entry.
fn when(rang: i64, t: &Trade) -> &'static str {
    match t.at {
        Some(at) if et(rang).1 <= at => "before",
        Some(_) => "after",
        None => "day",
    }
}

/// A comparison: its name and the rows' order. An empty order means worst first.
type Names = &'static [&'static str];
const PRICES: Names = &[
    "Under $1",
    "$1 to $2",
    "$2 to $5",
    "$5 to $10",
    "$10 and up",
];
const TIMES: Names = &[
    "Before the open",
    "First 30 minutes",
    "10 to 11 AM",
    "11 AM to 2 PM",
    "2 to 4 PM",
    "After hours",
];
const DAYS: Names = &["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"];
const HELD: Names = &["Same day", "Overnight or longer"];
const CHECKS: Names = &["Every rule true", "At least one false"];
const ALERTS: Names = &[
    "Rang before you bought",
    "Rang after you bought",
    "Rang that day",
    "Didn't ring",
];

fn price_band(p: f64) -> &'static str {
    PRICES[[1.0, 2.0, 5.0, 10.0].iter().filter(|b| p >= **b).count()]
}
fn time_band(at: u32) -> &'static str {
    let starts = [(9, 30), (10, 0), (11, 0), (14, 0), (16, 0)];
    TIMES[starts
        .iter()
        .filter(|(h, m)| at >= h * 3600 + m * 60)
        .count()]
}

/// One row per name. `alone`: worth showing with a single row (what the owner said himself);
/// anything else needs two to compare.
fn group(name: &str, order: Names, alone: bool, items: Vec<(String, f64)>) -> Option<Value> {
    let mut by: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (k, r) in items {
        by.entry(k).or_default().push(r);
    }
    let mut rows: Vec<(String, Stats)> = by
        .into_iter()
        .map(|(k, v)| (k, stats(v.into_iter())))
        .collect();
    if order.is_empty() {
        rows.sort_by(|a, b| a.1.total.total_cmp(&b.1.total));
    } else {
        rows.sort_by_key(|(k, _)| order.iter().position(|o| o == k));
    }
    if rows.is_empty() || (rows.len() == 1 && !alone) {
        return None;
    }
    let rows = rows.into_iter().map(|(name, s)| {
        json!({ "name": name, "trades": s.trades, "wins": s.wins, "total": s.total,
                "average": s.average, "few": s.trades < FEW })
    });
    Some(json!({ "name": name, "rows": rows.collect::<Vec<_>>() }))
}

pub(super) fn view(
    acct: Acct,
    list: Trades,
    reviews: &BTreeMap<String, Review>,
    rules: &[Rule],
    rev: u64,
    rang: impl Fn(NaiveDate) -> Option<DayRang>,
) -> Value {
    let none = Review::default();
    let review = |t: &Trade| reviews.get(&acct.key(&t.id)).unwrap_or(&none);
    // `None`: no ledger that day, so nothing can be said. `Some(None)`: it did not ring.
    let alerts: Vec<Option<Option<super::Rang>>> = {
        let mut days: BTreeMap<NaiveDate, Option<DayRang>> = BTreeMap::new();
        list.trades
            .iter()
            .map(|t| {
                let day = days.entry(t.day).or_insert_with(|| rang(t.day));
                day.as_ref().map(|d| d.get(&t.symbol).cloned())
            })
            .collect()
    };
    let mut running = 0.0;
    let mut trades: Vec<Value> = Vec::with_capacity(list.trades.len());
    for (t, a) in list.trades.iter().zip(&alerts) {
        running += t.result;
        let r = review(t);
        // How many times the planned risk it made or lost: only with a stop on the losing side.
        let sign = if t.side == Side::Buy { 1.0 } else { -1.0 };
        let risk = r
            .stop
            .map(|s| (t.entry - s) * sign)
            .filter(|d| *d > 0.0)
            .map(|d| (t.exit - t.entry) * sign / d);
        let alert = a.as_ref().and_then(Option::as_ref).map(|a| {
            json!({ "time": clock(et(a.at).1), "price": a.price, "kind": a.kind, "when": when(a.at, t) })
        });
        trades.push(json!({
            "id": t.id, "symbol": t.symbol, "side": t.side, "qty": t.qty,
            "day": t.day, "time": t.at.map(clock), "endDay": t.end_day, "endTime": t.end_at.map(clock),
            "entry": t.entry, "exit": t.exit, "result": t.result, "running": running,
            "risk": risk, "review": r, "alert": alert,
        }));
    }
    trades.reverse();

    let of = |f: &dyn Fn(&Trade, &Review) -> Vec<String>| -> Vec<(String, f64)> {
        let each = |t| f(t, review(t)).into_iter().map(move |k| (k, t.result));
        list.trades.iter().flat_map(each).collect()
    };
    let one = |s: Option<&str>| s.map(str::to_string).into_iter().collect::<Vec<_>>();
    let rung = list.trades.iter().zip(&alerts).filter_map(|(t, a)| {
        let name = match a.as_ref()? {
            None => ALERTS[3],
            Some(r) => match when(r.at, t) {
                "before" => ALERTS[0],
                "after" => ALERTS[1],
                _ => ALERTS[2],
            },
        };
        Some((name.to_string(), t.result))
    });
    let groups = [
        group(
            "How you handled it",
            &[],
            true,
            of(&|_, r| r.habits.clone()),
        ),
        group("Setup", &[], true, of(&|_, r| one(r.setup.as_deref()))),
        group(
            "Checklist",
            CHECKS,
            true,
            of(&|_, r| {
                let all = r.checks.values().all(|v| *v);
                one((!r.checks.is_empty()).then_some(CHECKS[usize::from(!all)]))
            }),
        ),
        group("StockWatcher alert", ALERTS, false, rung.collect()),
        group(
            "Price when you bought",
            PRICES,
            false,
            of(&|t, _| one(Some(price_band(t.entry)))),
        ),
        group(
            "Time you bought",
            TIMES,
            false,
            of(&|t, _| one(t.at.map(time_band))),
        ),
        group(
            "Held",
            HELD,
            false,
            of(&|t, _| one(Some(HELD[usize::from(t.day != t.end_day)]))),
        ),
        group(
            "Day you bought",
            DAYS,
            false,
            of(&|t, _| {
                one(DAYS
                    .get(t.day.weekday().num_days_from_monday() as usize)
                    .copied())
            }),
        ),
    ];
    let rules = rules.iter().map(|rule| {
        let when = |want: bool| {
            let hits = |t: &&Trade| review(t).checks.get(&rule.id) == Some(&want);
            let s = stats(list.trades.iter().filter(hits).map(|t| t.result));
            (s.trades > 0).then(|| json!({ "trades": s.trades, "average": s.average }))
        };
        json!({ "id": rule.id, "text": rule.text, "on": rule.on, "yes": when(true), "no": when(false) })
    });
    let open = list
        .open
        .iter()
        .map(|o| json!({ "symbol": o.symbol, "day": o.day, "qty": o.qty, "entry": o.entry }));
    json!({
        "rev": rev,
        "acct": if acct == Acct::Real { "real" } else { "practice" },
        "open": open.collect::<Vec<_>>(),
        "orphans": list.orphans,
        "todo": list.trades.iter().filter(|t| !review(t).done).count(),
        "stats": stats(list.trades.iter().map(|t| t.result)),
        "groups": groups.into_iter().flatten().collect::<Vec<_>>(),
        "rules": rules.collect::<Vec<_>>(),
        "enough": ENOUGH,
        "trades": trades,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_must_win_to_break_even() {
        let s = stats([6.0, -4.0, -4.0, 0.0].into_iter());
        assert_eq!((s.trades, s.wins, s.losses, s.total), (4, 1, 2, -2.0));
        assert_eq!(s.need, Some(0.4));
        assert_eq!(stats([1.0].into_iter()).need, None);
        assert_eq!(stats(std::iter::empty()), Stats::default());
    }

    #[test]
    fn bands_start_where_they_say() {
        assert_eq!(
            [0.65, 1.0, 4.99, 5.0, 10.0].map(price_band),
            [
                "Under $1",
                "$1 to $2",
                "$2 to $5",
                "$5 to $10",
                "$10 and up"
            ]
        );
        let at = |h: u32, m: u32| time_band(h * 3600 + m * 60);
        assert_eq!(
            [
                at(9, 29),
                at(9, 30),
                at(10, 0),
                at(13, 59),
                at(15, 59),
                at(16, 0)
            ],
            [
                "Before the open",
                "First 30 minutes",
                "10 to 11 AM",
                "11 AM to 2 PM",
                "2 to 4 PM",
                "After hours"
            ]
        );
    }
}
