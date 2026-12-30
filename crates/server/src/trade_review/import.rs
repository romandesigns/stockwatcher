//! Reads a broker's trade report into single buys and sells. Robinhood's account activity report
//! (one line per fill or cash movement, dates without times) and any plain list with a date, a
//! symbol, a side, a quantity and a price. Options, transfers and dividends are counted, not kept.
//!
//! The report's column names come from published import guides, not from Robinhood itself, so a
//! file that does not fit says so (`kind: null`, `bad` rows) instead of being half read.

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// Shares and dollars are both kept in millionths: fractional shares add up to exactly zero.
pub const UNIT: f64 = 1e6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Buy,
    Sell,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub day: NaiveDate,
    /// Seconds after midnight, ET, when the report has times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u32>,
    pub way: Way,
    /// Millionths of a share, of a dollar, and of a dollar: what changed hands, fees included.
    pub qty: i64,
    pub price: i64,
    pub amount: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Read {
    /// What the file is, in words; `None` when it is not a trade report.
    pub kind: Option<&'static str>,
    /// Oldest first.
    pub fills: Vec<(String, Fill)>,
    /// Rows that are no stock trade (deposits, dividends, splits), options, and unreadable trades.
    pub other: usize,
    pub options: usize,
    pub bad: usize,
}

/// A CSV reader that follows quotes: Robinhood's Description holds line breaks.
fn rows(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let sep = if first.contains('\t') && !first.contains(',') {
        '\t'
    } else {
        ','
    };
    let (mut out, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            _ if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut row));
            }
            _ if c == sep => row.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    row.push(cell);
    out.push(row);
    out.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    out
}

/// `$1,234.50`, and `($47.74)` for a negative, in millionths. The sign is dropped: the side says it.
fn amount(raw: &str) -> Option<i64> {
    let s: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let n: f64 = s.parse().ok()?;
    let v = (n * UNIT).round();
    (v > 0.0 && v < i64::MAX as f64 / 4.0).then_some(v as i64)
}

fn day(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim().split([' ', 'T']).next()?;
    ["%Y-%m-%d", "%m/%d/%Y", "%m/%d/%y"]
        .iter()
        .filter_map(|f| NaiveDate::parse_from_str(s, f).ok())
        // `%Y` also takes "26", as the year 26.
        .find(|d| *d >= NaiveDate::from_ymd_opt(1990, 1, 1).expect("a date"))
}

/// The time in "9:41", "09:41:35" or "12/11/2026 1:05 PM", as seconds after midnight.
fn time(raw: &str) -> Option<u32> {
    let upper = raw.trim().to_ascii_uppercase();
    let at = upper
        .split([' ', 'T'])
        .find(|p| p.contains(':') && p.starts_with(|c: char| c.is_ascii_digit()))?;
    let digits = at.trim_end_matches(|c: char| !c.is_ascii_digit());
    let mut parts = digits.split(':').map(|p| p.parse::<u32>().ok());
    let (mut h, m) = (parts.next()??, parts.next()??);
    let s = parts.next().flatten().unwrap_or(0);
    if upper.ends_with("PM") || upper.ends_with("AM") {
        h = h % 12 + if upper.ends_with("PM") { 12 } else { 0 };
    }
    (h < 24 && m < 60 && s < 60).then_some(h * 3600 + m * 60 + s)
}

fn symbol(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_uppercase();
    ((1..=12).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_uppercase())
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.' || b == b'-'))
    .then_some(s)
}

pub fn read(text: &str) -> Read {
    let all = rows(text);
    let head_at = all.iter().position(|r| {
        let has = |f: &dyn Fn(&str) -> bool| r.iter().any(|c| f(c.trim().to_lowercase().as_str()));
        has(&|c| ["instrument", "symbol", "ticker", "stock"].contains(&c))
            && has(&|c| c.contains("date"))
    });
    let Some(head_at) = head_at else {
        return Read::default();
    };
    let head: HashMap<String, usize> = all[head_at]
        .iter()
        .enumerate()
        .rev()
        .map(|(i, c)| (c.trim().to_lowercase(), i))
        .collect();
    let col = |names: &[&str]| names.iter().find_map(|n| head.get(*n).copied());
    let robinhood = head.contains_key("trans code");
    let (Some(c_day), Some(c_sym), Some(c_way), Some(c_qty), Some(c_price)) = (
        col(&["activity date", "date", "trade date", "filled date"]),
        col(&["instrument", "symbol", "ticker", "stock"]),
        col(&["trans code", "side", "action", "type"]),
        col(&["quantity", "qty", "shares"]),
        col(&["price", "average price", "avg price"]),
    ) else {
        return Read::default();
    };
    let c_time = col(&["time", "filled time", "filled at"]).unwrap_or(c_day);
    let c_amount = col(&["amount"]);
    let mut out = Read {
        kind: Some(if robinhood { "Robinhood" } else { "Trade list" }),
        ..Read::default()
    };
    for r in &all[head_at + 1..] {
        let cell = |i: usize| r.get(i).map_or("", |c| c.trim());
        let way = match cell(c_way).to_lowercase().as_str() {
            "buy" | "bought" | "b" => Way::Buy,
            "sell" | "sold" | "s" => Way::Sell,
            "bto" | "btc" | "sto" | "stc" | "oexp" | "oasgn" | "oexcs" => {
                out.options += 1;
                continue;
            }
            _ => {
                // A footer or a note has no date and no code: not even a row.
                if !cell(c_way).is_empty() || day(cell(c_day)).is_some() {
                    out.other += 1;
                }
                continue;
            }
        };
        let (Some(sym), Some(day), Some(qty), Some(price)) = (
            symbol(cell(c_sym)),
            day(cell(c_day)),
            amount(cell(c_qty)),
            amount(cell(c_price)),
        ) else {
            out.bad += 1;
            continue;
        };
        let worth = (qty as f64 * price as f64 / UNIT).round() as i64;
        let fill = Fill {
            day,
            at: time(cell(c_time)),
            way,
            qty,
            price,
            amount: c_amount.and_then(|c| amount(cell(c))).unwrap_or(worth),
        };
        out.fills.push((sym, fill));
    }
    // Reports list the newest first. One day alone gives no clue, so it is read the same way.
    let f = &out.fills;
    if let (Some(a), Some(b)) = (f.first(), f.last())
        && a.1.day >= b.1.day
        && f.iter().any(|x| x.1.at.is_none())
    {
        out.fills.reverse();
    }
    out
}

#[cfg(test)]
pub(super) const REPORT: &str = r#""Activity Date","Process Date","Settle Date","Instrument","Description","Trans Code","Quantity","Price","Amount"
"12/11/2026","12/11/2026","12/12/2026","ABCD","Abcd Inc
CUSIP: 000000000","Sell","50","$2.40","$119.98"
"12/11/2026","12/11/2026","12/12/2026","ABCD","Abcd Inc
CUSIP: 000000000","Sell","50","$2.30","$115.00"
"12/11/2026","12/11/2026","12/12/2026","ABCD","Abcd Inc
CUSIP: 000000000","Buy","100","$2.20","($220.00)"
"12/10/2026","12/10/2026","12/10/2026","","ACH Deposit","ACH","","","$1,200.00"
"12/09/2026","12/09/2026","12/10/2026","XYZ","XYZ 12/18 Call $3","BTO","1","$0.10","($10.00)"
"12/08/2026","12/08/2026","12/09/2026","EFGH","Efgh","Buy","10","$0.6505","($6.51)"
"12/08/2026","12/08/2026","12/09/2026","OLD","bought long ago","Sell","5","$9.00","$45.00"
"12/08/2026","12/08/2026","12/09/2026","BAD","no price","Buy","5","",""
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_robinhood_report_becomes_fills_oldest_first() {
        let r = read(REPORT);
        assert_eq!(
            (r.kind, r.fills.len(), r.other, r.options, r.bad),
            (Some("Robinhood"), 5, 1, 1, 1)
        );
        assert_eq!(r.fills[0].0, "OLD");
        let (sym, f) = &r.fills[2];
        assert_eq!((sym.as_str(), f.way, f.at), ("ABCD", Way::Buy, None));
        assert_eq!(
            (f.qty, f.price, f.amount),
            (100_000_000, 2_200_000, 220_000_000)
        );
        // What was paid or received, not price times shares: the fee is in it.
        assert_eq!(r.fills[4].1.amount, 119_980_000);
        assert_eq!(r.fills[1].1.price, 650_500);
    }

    #[test]
    fn a_plain_list_with_times_and_what_is_no_report() {
        let r = read(
            "Symbol,Date,Time,Side,Qty,Price\nabcd,2026-12-01,9:41 AM,buy,0.5,2\nabcd,2026-12-01,1:05:30 PM,sell,0.5,3\n",
        );
        assert_eq!(r.kind, Some("Trade list"));
        assert_eq!(r.fills[0].1.at, Some(9 * 3600 + 41 * 60));
        assert_eq!(r.fills[1].1.at, Some(13 * 3600 + 5 * 60 + 30));
        assert_eq!(r.fills[0].1.qty, 500_000);
        for junk in ["", "hello", "a,b\n1,2", "Date,Symbol\n2026-12-01,ABCD"] {
            assert_eq!(read(junk).kind, None, "{junk:?}");
        }
        assert_eq!(day("12/11/26"), NaiveDate::from_ymd_opt(2026, 12, 11));
    }
}
