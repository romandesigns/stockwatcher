//! Parity of the live volume walls (crate::level_odds, `ChartEngine::day_volume`) with the
//! key-levels research's `hvn` / `poc` (branch research/key-levels, crates/key-levels/src/levels.rs)
//! on recorded days. Needs the recorded tape and the research's test rows, so it is ignored by
//! default; run it with
//!
//! ```text
//! KL_TAPE=<archive root> KL_EXPECTED=<csv> cargo test -p stockwatcher-server \
//!   --test level_walls_parity -- --ignored --nocapture
//! ```
//!
//! `KL_EXPECTED` is the research's real (`plc = 0`) hvn / poc test rows of the days to check,
//! `day,sym,kind,lo,hi,k` (from `<out>/<period>/tests/<day>.csv.gz`): at the start of 1-minute bar
//! `k` (04:00 ET + k minutes) the research had a level of `kind` at `[lo, hi]` (6 decimals). The
//! test replays each symbol-day's tape through a chart engine in arrival order, as the live
//! server sees it, and at each bar start reads the walls the server would push. A row matches when
//! a wall of the same kind has the same edges to 1e-6.
//!
//! What can legitimately differ (crate::level_odds module docs): the research sorts prints by
//! execution time before binning, the server bins what has arrived (a print executed before a bar
//! start but delivered after it is in the research's bar and not yet in the server's); a tie for
//! the most-traded bin; a profile past `MAX_BINS`. The test reports every mismatch and asserts a
//! match rate, not identity.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use chart_engine::{ChartEngine, EngineConfig, Timeframe};
use chrono::NaiveDate;
use market_archive::{Archive, ArchiveConfig};
use market_events::session::et;
use stockwatcher_server::level_odds::{Wall, walls};

const MIN: i64 = 60_000_000_000;

struct Row {
    kind: String,
    lo: f64,
    hi: f64,
}

#[test]
#[ignore = "needs the recorded tape and the research's outputs (module docs)"]
fn walls_match_the_research_on_recorded_days() {
    let tape = PathBuf::from(std::env::var("KL_TAPE").expect("KL_TAPE"));
    let expected = std::env::var("KL_EXPECTED").expect("KL_EXPECTED");
    // (day, sym) -> k -> rows
    let mut want: BTreeMap<(NaiveDate, String), BTreeMap<usize, Vec<Row>>> = BTreeMap::new();
    for line in std::fs::read_to_string(&expected)
        .expect("expected csv")
        .lines()
    {
        let c: Vec<&str> = line.split(',').collect();
        if c.len() < 6 || c[0] == "day" {
            continue;
        }
        want.entry((c[0].parse().unwrap(), c[1].to_string()))
            .or_default()
            .entry(c[5].parse().unwrap())
            .or_default()
            .push(Row {
                kind: c[2].to_string(),
                lo: c[3].parse().unwrap(),
                hi: c[4].parse().unwrap(),
            });
    }
    let archive = Archive::new(ArchiveConfig {
        root: tape,
        retention_days: 0,
        min_free_bytes: 0,
    });
    let (mut ok, mut total) = (
        HashMap::<String, usize>::new(),
        HashMap::<String, usize>::new(),
    );
    let mut misses = Vec::new();
    for ((day, sym), bars) in &want {
        let reader = match archive.reader(*day, sym) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skip {day} {sym}: {e}");
                continue;
            }
        };
        let t0 = et(*day, 4, 0, 0, 0).unwrap().0;
        let mut engine = ChartEngine::new(EngineConfig {
            timeframes: vec![Timeframe::S15],
            ..Default::default()
        })
        .unwrap();
        let last_k = *bars.keys().last().unwrap();
        let mut at: BTreeMap<usize, Vec<Wall>> = BTreeMap::new();
        let mut next_k = 0usize;
        let mut read = |e: &ChartEngine, k: usize| {
            if bars.contains_key(&k) {
                let w = e
                    .day_volume(sym, *day)
                    .map(|d| walls(&d))
                    .unwrap_or_default();
                at.insert(k, w);
            }
        };
        for x in reader {
            let ev = x.expect("archive event").event;
            let ts = ev.event_ts().0;
            // Every bar start this event is at or past: the walls as they stand before it.
            while next_k <= last_k && ts >= t0 + next_k as i64 * MIN {
                read(&engine, next_k);
                next_k += 1;
            }
            engine.apply(&ev);
        }
        while next_k <= last_k {
            read(&engine, next_k);
            next_k += 1;
        }
        for (k, rows) in bars {
            let have = at.get(k).cloned().unwrap_or_default();
            for r in rows {
                *total.entry(r.kind.clone()).or_default() += 1;
                let hit = have.iter().any(|w| {
                    w.kind == r.kind && (w.lo - r.lo).abs() < 1e-6 && (w.hi - r.hi).abs() < 1e-6
                });
                if hit {
                    *ok.entry(r.kind.clone()).or_default() += 1;
                } else {
                    misses.push(format!(
                        "{day} {sym} k={k} {} [{:.6}, {:.6}] have {:?}",
                        r.kind,
                        r.lo,
                        r.hi,
                        have.iter()
                            .filter(|w| w.kind == r.kind)
                            .map(|w| (w.lo, w.hi))
                            .collect::<Vec<_>>()
                    ));
                }
            }
        }
    }
    for m in misses.iter().take(40) {
        eprintln!("miss {m}");
    }
    for kind in ["hvn", "poc"] {
        let (o, t) = (
            ok.get(kind).copied().unwrap_or(0),
            total.get(kind).copied().unwrap_or(0),
        );
        eprintln!(
            "parity {kind}: {o}/{t} research levels matched ({:.2} %)",
            100.0 * o as f64 / t.max(1) as f64
        );
        assert!(t > 0, "no {kind} rows checked");
        assert!(o as f64 >= 0.98 * t as f64, "{kind}: {o}/{t}");
    }
}

/// What the research profile costs on a recorded whole-market day: the extra prices it holds next
/// to the chart's own profile (`EngineCost::vol_extra_ticks` vs `profile_ticks`), and the time of
/// one walls computation for the busiest symbol (the once-a-minute work per watched chart).
/// `KL_TAPE=<archive root> KL_DAY=<date> cargo test --release ... -- --ignored cost --nocapture`.
#[test]
#[ignore = "needs a recorded whole-market day"]
fn cost_of_the_day_profile_on_a_recorded_day() {
    let tape = PathBuf::from(std::env::var("KL_TAPE").expect("KL_TAPE"));
    let day: NaiveDate = std::env::var("KL_DAY").expect("KL_DAY").parse().unwrap();
    let archive = Archive::new(ArchiveConfig {
        root: tape,
        retention_days: 0,
        min_free_bytes: 0,
    });
    let dir = archive.day_dir(day);
    let (mut ticks, mut extra, mut symbols) = (0usize, 0usize, 0usize);
    let mut worst = (String::new(), 0usize, std::time::Duration::ZERO);
    for entry in std::fs::read_dir(&dir).expect("day dir") {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        let Some(sym) = name.strip_suffix(".swa") else {
            continue;
        };
        let Ok(reader) = archive.reader(day, sym) else {
            continue;
        };
        let mut engine = ChartEngine::default();
        for x in reader {
            let Ok(x) = x else { break };
            engine.apply(&x.event);
        }
        let c = engine.cost();
        ticks += c.profile_ticks;
        extra += c.vol_extra_ticks;
        symbols += 1;
        let t = std::time::Instant::now();
        let n = engine
            .day_volume(sym, day)
            .map(|d| {
                let w = walls(&d);
                d.rows.len() + w.len()
            })
            .unwrap_or(0);
        let took = t.elapsed();
        if took > worst.2 {
            worst = (sym.to_string(), n, took);
        }
    }
    eprintln!(
        "day profile cost {day}: {symbols} symbols, chart profile {ticks} prices, research extra {extra} prices (+{:.1} %), slowest walls {} ({} rows) {:?}",
        100.0 * extra as f64 / ticks.max(1) as f64,
        worst.0,
        worst.1,
        worst.2
    );
}
