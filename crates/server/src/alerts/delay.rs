//! How long an alert takes to leave the server: from the trade that fired it to the push service
//! taking it (`trade_to_expo_ms`, the ledger's `pushed` line), for `/api/health`. A stock can be
//! somewhere else five seconds later, so that is the line ([`SLOW_MS`]; owner, 2026-12-26).

use std::sync::Mutex;

use chrono::NaiveDate;
use serde_json::{Value, json};

/// Over this an alert counts as late.
pub const SLOW_MS: f64 = 5_000.0;
/// Late alerts in the last [`SPAN_MS`] before `warning` is set: one can be a single slow request.
const WARN: usize = 5;
const SPAN_MS: i64 = 15 * 60_000;
/// Far above a day's pushes (about 300).
const CAP: usize = 20_000;

/// A day's pushes: when each went out (epoch ms), and how many ms it took.
type Day = (Option<NaiveDate>, Vec<(i64, f64)>);

/// Today's (ET).
static TODAY: Mutex<Day> = Mutex::new((None, Vec::new()));

pub fn record(at_ms: i64, took_ms: f64) {
    let Ok(mut t) = TODAY.lock() else { return };
    let day = crate::oplog::et_date_ms(at_ms);
    if t.0 != Some(day) {
        *t = (Some(day), Vec::new());
    }
    if t.1.len() < CAP {
        t.1.push((at_ms, took_ms));
    }
}

pub fn health(now_ms: i64) -> Value {
    let Ok(t) = TODAY.lock() else {
        return Value::Null;
    };
    let pushes = match t.0 {
        Some(d) if d == crate::oplog::et_date_ms(now_ms) => &t.1[..],
        _ => &[],
    };
    summary(pushes, now_ms)
}

fn summary(pushes: &[(i64, f64)], now_ms: i64) -> Value {
    let mut took: Vec<f64> = pushes.iter().map(|p| p.1).collect();
    took.sort_by(f64::total_cmp);
    let at =
        |q: f64| took.get(((took.len() as f64 * q) as usize).min(took.len().saturating_sub(1)));
    let slow = |p: &&(i64, f64)| p.1 > SLOW_MS;
    let recent = pushes
        .iter()
        .filter(slow)
        .filter(|p| now_ms - p.0 <= SPAN_MS)
        .count();
    json!({
        "pushes": took.len(),
        "median_ms": at(0.5).map(|v| v.round()),
        "p95_ms": at(0.95).map(|v| v.round()),
        "over_5s": pushes.iter().filter(slow).count(),
        "warning": (recent >= WARN).then(|| format!(
            "{recent} alerts took over 5 seconds to leave the server in the last 15 minutes"
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_alerts_are_counted_and_five_together_warn() {
        assert_eq!(summary(&[], 0)["median_ms"], Value::Null);
        let mut p: Vec<_> = (0..95).map(|i| (i, 1_000.0)).collect();
        p.extend((0..4).map(|i| (1_000 + i, 12_000.0)));
        let v = summary(&p, 2_000);
        assert_eq!(
            (&v["median_ms"], &v["over_5s"]),
            (&json!(1000.0), &json!(4))
        );
        assert!(v["warning"].is_null());
        p.push((1_500, 5_001.0));
        assert!(summary(&p, 2_000)["warning"].is_string());
        // Not for something that was over long ago.
        assert!(summary(&p, 2_000 + SPAN_MS)["warning"].is_null());
    }
}
