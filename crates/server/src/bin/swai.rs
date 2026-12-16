//! `swai`: the AI panel's nightly loop (`stockwatcher_server::ai::nightly`). The `ai-loop`
//! compose service runs `swai loop`; it never starts or touches the server.
//!
//! ```text
//! swai loop             # forever: one night's run per trading date, after 20:40 ET, weekdays
//! swai once <date>      # one night's run for <date> now (refused inside 03:00-20:40 ET)
//! swai status           # prints ai/loop/status.json and the active model pointer
//! ```
//!
//! Environment: `ARCHIVE_ROOT` (the image sets `/app/data/archive`), `AI_THREADS` (default 2).

use std::path::PathBuf;

use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use chrono_tz::America::New_York;
use stockwatcher_server::ai::{nightly, registry};

fn root() -> PathBuf {
    PathBuf::from(std::env::var("ARCHIVE_ROOT").unwrap_or_else(|_| "/app/data/archive".into()))
}

fn threads() -> usize {
    std::env::var("AI_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
        .clamp(1, 8)
}

fn trading_day(d: NaiveDate) -> bool {
    use market_events::SessionKind;
    market_events::session::sessions_for(d)
        .iter()
        .any(|(id, _, _)| id.kind == SessionKind::Regular)
}

/// After 20:40 or before 03:00 ET: the only hours the loop works.
fn off_hours(now: chrono::DateTime<chrono_tz::Tz>) -> bool {
    let m = now.hour() * 60 + now.minute();
    !(3 * 60..20 * 60 + 40).contains(&m)
}

/// The trading date whose night is due at `now`, if any.
fn due(now: chrono::DateTime<chrono_tz::Tz>) -> Option<NaiveDate> {
    if !off_hours(now) {
        return None;
    }
    let mut d = now.date_naive();
    if now.hour() < 3 {
        d = d.pred_opt()?;
    }
    for _ in 0..7 {
        if trading_day(d) {
            return Some(d);
        }
        d = d.pred_opt()?;
    }
    None
}

fn last_done(root: &std::path::Path) -> Option<String> {
    let t = std::fs::read_to_string(registry::status_path(root)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&t).ok()?;
    v["date"].as_str().map(str::to_string)
}

fn log(msg: &str) {
    println!(
        "{} [swai] {msg}",
        chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ")
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = root();
    match args.get(1).map(String::as_str) {
        Some("loop") => {
            log(&format!(
                "loop on {} with {} threads; weekdays after 20:40 ET",
                root.display(),
                threads()
            ));
            loop {
                let now = New_York.from_utc_datetime(&chrono::Utc::now().naive_utc());
                if let Some(d) = due(now) {
                    let ds = d.to_string();
                    if last_done(&root).is_none_or(|l| l < ds) {
                        log(&format!("night {ds} ({})", d.weekday()));
                        let r = nightly::run(&root, &ds, threads());
                        log(&format!(
                            "night {ds}: {} {}",
                            r["status"]["state"], r["status"]["text"]
                        ));
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }
        Some("once") => {
            let Some(d) = args
                .get(2)
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            else {
                eprintln!("usage: swai once YYYY-MM-DD");
                std::process::exit(2);
            };
            let now = New_York.from_utc_datetime(&chrono::Utc::now().naive_utc());
            if !off_hours(now) && std::env::var("AI_ANY_HOUR").is_err() {
                eprintln!("refused: the loop works only after 20:40 and before 03:00 ET");
                std::process::exit(3);
            }
            let r = nightly::run(&root, &d.to_string(), threads());
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
        }
        Some("status") => {
            for p in [registry::status_path(&root), registry::pointer_path(&root)] {
                println!(
                    "{}:\n{}",
                    p.display(),
                    std::fs::read_to_string(&p).unwrap_or_else(|_| "(none)".into())
                );
            }
        }
        _ => {
            eprintln!("usage: swai loop | once <date> | status");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn et(y: i32, m: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<chrono_tz::Tz> {
        New_York.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap()
    }

    #[test]
    fn schedule() {
        // Wednesday 2026-12-16.
        assert_eq!(due(et(2026, 12, 16, 15, 0)), None);
        assert_eq!(due(et(2026, 12, 16, 20, 39)), None);
        assert_eq!(
            due(et(2026, 12, 16, 20, 41)),
            NaiveDate::from_ymd_opt(2026, 12, 16)
        );
        assert_eq!(
            due(et(2026, 12, 17, 1, 0)),
            NaiveDate::from_ymd_opt(2026, 12, 16)
        );
        assert_eq!(due(et(2026, 12, 17, 3, 30)), None);
        // Saturday night: Friday's.
        assert_eq!(
            due(et(2026, 12, 19, 21, 0)),
            NaiveDate::from_ymd_opt(2026, 12, 18)
        );
    }
}
