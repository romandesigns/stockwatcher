//! Manual check of the inferred pauses (`market_replay::pauses`) against the exchanges' halt list:
//! writes `day,sym,halt_ns,resume_ns` for every pause of the given days.
//!
//! ```text
//! BENCH_ARCHIVE=<archive root> BENCH_DAYS=2024-06-13,2024-07-09 BENCH_OUT=pauses.csv
//! cargo test -p market-replay --release --test pauses_bench -- --ignored --nocapture
//! ```

use std::io::Write;

use market_archive::{Archive, ArchiveConfig};
use market_events::MarketEvent;
use market_replay::pauses::WithPauses;

#[test]
#[ignore = "manual check on a real archive"]
fn list_the_inferred_pauses() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
    let a = Archive::new(ArchiveConfig {
        root: env("BENCH_ARCHIVE").into(),
        retention_days: 0,
        min_free_bytes: 0,
    });
    let days: Vec<chrono::NaiveDate> = env("BENCH_DAYS")
        .split(',')
        .map(|d| d.parse().unwrap())
        .collect();
    let out = std::sync::Mutex::new(std::fs::File::create(env("BENCH_OUT")).unwrap());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(day) =
                    days.get(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
                {
                    for f in std::fs::read_dir(a.day_dir(*day)).unwrap() {
                        let name = f.unwrap().file_name().into_string().unwrap();
                        let Some(sym) = name.strip_suffix(".swa") else {
                            continue;
                        };
                        let Ok(r) = a.reader(*day, sym) else { continue };
                        let r = r.map(|x| x.map(|v| v.event).map_err(|e| e.to_string()));
                        let ts: Vec<i64> = WithPauses::new(Box::new(r))
                            .filter_map(|e| match e {
                                Ok(MarketEvent::Status(s)) => Some(s.event_ts.0),
                                _ => None,
                            })
                            .collect();
                        let mut o = out.lock().unwrap();
                        for p in ts.chunks(2) {
                            writeln!(o, "{day},{sym},{},{}", p[0], p[1]).unwrap();
                        }
                    }
                }
            });
        }
    });
}
