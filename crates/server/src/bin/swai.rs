//! `swai`: the AI panel's nightly loop (`stockwatcher_server::ai::nightly`). The `ai-loop`
//! compose service runs `swai loop`; it never starts or touches the server.
//!
//! ```text
//! swai loop             # forever: one night's run per trading date, after 20:40 ET, weekdays
//! swai once <date>      # one night's run for <date> now (refused inside 03:00-20:40 ET)
//! swai status           # prints ai/loop/status.json and the active model pointer
//! swai tod <date> <out> [<dir>]   # rebuilds b-good's time-of-day file of <date> into <out>
//!                                 # (from the final import, or a directory of .swa files)
//! swai tod-backfill [<date>]      # writes every missing ToD file of the 20 sessions ending
//!                                 # at <date> (default: the latest finished trading day)
//! swai tod-status <date>          # the ToD sessions b-good would count for <date>
//! ```
//!
//! With `AI_TOD_BACKFILL=1` the loop also runs the ToD backfill every few minutes in its hours
//! (`stockwatcher_server::bgood::rebuild`): a day the server did not watch whole (a mid-day
//! restart) gets its file from the nightly import (~21:15 ET), well before the server reads the
//! next day's inputs at 03:30 ET. Without it one restart silenced b-good for 20 trading days.
//!
//! Environment: `ARCHIVE_ROOT` (the image sets `/app/data/archive`), `AI_THREADS` (default 2).

use std::path::PathBuf;

use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use chrono_tz::America::New_York;
use stockwatcher_server::ai::{nightly, registry};
use stockwatcher_server::bgood::rebuild;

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

fn archive(root: &std::path::Path) -> market_archive::Archive {
    market_archive::Archive::new(market_archive::ArchiveConfig {
        root: root.to_path_buf(),
        ..market_archive::ArchiveConfig::default()
    })
}

/// The latest trading day whose session is over at `now` (20:00 ET), if any in the past week.
fn latest_finished(now: chrono::DateTime<chrono_tz::Tz>) -> Option<NaiveDate> {
    let mut d = now.date_naive();
    if now.hour() < 20 {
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

/// One backfill pass (logged only when it did or skipped something).
fn tod_backfill(root: &std::path::Path, latest: NaiveDate) {
    for (d, r) in rebuild::backfill(&archive(root), latest, threads()) {
        log(&format!("tod backfill {d}: {r:?}"));
    }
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

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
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
            // The ToD backfill on its own thread, so a long night's run never delays it past
            // 03:30 ET. Every 5 minutes in the loop's hours; a pass with nothing missing is a
            // couple of dozen stat calls. Off unless AI_TOD_BACKFILL=1: a rebuilt day is not
            // the file the live server would have written at the open and the close
            // (stockwatcher_server::bgood::rebuild, module docs), so turning it on is the
            // owner's call.
            let backfill_on = std::env::var("AI_TOD_BACKFILL").as_deref() == Ok("1");
            log(&format!(
                "tod backfill {}",
                if backfill_on {
                    "on"
                } else {
                    "off (AI_TOD_BACKFILL=1 turns it on)"
                }
            ));
            let r2 = root.clone();
            std::thread::spawn(move || {
                if !backfill_on {
                    return;
                }
                loop {
                    let now = New_York.from_utc_datetime(&chrono::Utc::now().naive_utc());
                    if off_hours(now)
                        && let Some(d) = latest_finished(now)
                    {
                        tod_backfill(&r2, d);
                    }
                    std::thread::sleep(std::time::Duration::from_secs(300));
                }
            });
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
        Some("tod") => {
            let (Some(d), Some(out)) = (args.get(2).and_then(|s| date(s)), args.get(3)) else {
                eprintln!("usage: swai tod YYYY-MM-DD OUT [DIR]");
                std::process::exit(2);
            };
            let a = archive(&root);
            let files = match args.get(4) {
                Some(dir) => rebuild::dir_files(std::path::Path::new(dir)),
                None => rebuild::final_files(&a, d),
            };
            let t = std::time::Instant::now();
            match files
                .and_then(|f| rebuild::rebuild_files(d, &f, &rebuild::sec_types(&a), threads()))
            {
                Ok(day) => {
                    if let Err(e) = std::fs::write(out, day.to_tsv()) {
                        eprintln!("{out}: {e}");
                        std::process::exit(1);
                    }
                    log(&format!(
                        "tod {d}: {} rows, {} present, {} s -> {out}",
                        day.rows.len(),
                        day.present.len(),
                        t.elapsed().as_secs()
                    ));
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        Some("tod-backfill") => {
            let now = New_York.from_utc_datetime(&chrono::Utc::now().naive_utc());
            let Some(d) = args
                .get(2)
                .and_then(|s| date(s))
                .or_else(|| latest_finished(now))
            else {
                eprintln!("usage: swai tod-backfill [YYYY-MM-DD]");
                std::process::exit(2);
            };
            if !off_hours(now) && std::env::var("AI_ANY_HOUR").is_err() {
                eprintln!("refused: the loop works only after 20:40 and before 03:00 ET");
                std::process::exit(3);
            }
            tod_backfill(&root, d);
        }
        Some("tod-status") => {
            let Some(d) = args.get(2).and_then(|s| date(s)) else {
                eprintln!("usage: swai tod-status YYYY-MM-DD");
                std::process::exit(2);
            };
            let v = stockwatcher_server::bgood::tod_sessions_on_file(&archive(&root), d);
            for (s, ok) in &v {
                println!("{s} {}", if *ok { "file" } else { "MISSING" });
            }
            println!(
                "tod_sessions for {d}: {} of {} (needs {})",
                v.iter().filter(|(_, ok)| *ok).count(),
                v.len(),
                stockwatcher_server::bgood::TOD_SESSIONS
            );
        }
        _ => {
            eprintln!(
                "usage: swai loop | once <date> | status | tod <date> <out> [<dir>] | tod-backfill [<date>] | tod-status <date>"
            );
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
