//! Offline rebuild of a finished day's time-of-day file (`<archive>/bgood/tod/<date>.tsv`) from
//! the archive's prints (`swai tod`, and the AI loop's nightly backfill).
//!
//! Why: the live server writes a day's file only when it watched the day whole from 04:00 ET
//! ([`super::BGoodLive`]'s `finish`), and b-good sends nothing until all of the last
//! [`super::TOD_SESSIONS`] sessions have one ([`super::load_inputs`]). A mid-day restart therefore
//! left a hole that silenced b-good for the next 20 trading days. The nightly import
//! (`swimport maintain`, about 21:15 ET) holds every print of the day from 04:00 ET, so the hole
//! can be filled the same evening, before the server reads the next day's inputs at 03:30 ET.
//!
//! **The same code as live, not a copy of its math.** Each stock's prints go through a
//! [`super::BGoodLive`] of their own (`apply_trade`, `tick` deciding the slots, the day's
//! `finish`), with the chart engine's verdict on each print ([`chart_engine::ChartEngine`], the
//! live default configuration), so the bars, the bucket sums and the "present" rule are the live
//! ones. Per stock is exact because nothing in the file depends on another stock; it keeps memory
//! to one reader and one stock at a time.
//!
//! # NOT the same file as live at the open and the close (measured 2026-12-16)
//!
//! Rebuilt from the live server's own recording (`live-original/<date>`) for 2026-12-10, 11 and
//! 15 and compared with the files the server wrote those days:
//!
//! - outside the 09:30–09:35, 15:55–16:00 and 16:00–16:05 buckets, 99.57–99.91 % of rows are
//!   identical and the shares differ by 0.04–0.10 % in total;
//! - inside those three buckets 2–12 % of rows are identical, and the rebuilt shares are
//!   1.9–2.7× the server's. The opening and closing crosses (conditions `O`/`Q`, `6`/`M`) and the
//!   flood around them reach the server on time (`receive_ts` within milliseconds) but wait in
//!   its ingest lanes for longer than the 2 s after the bar's end at which the rocket task
//!   decides it, so b-good drops them as `late` (the day summary's `late_prints`: 17k–417k a
//!   day on 2026-12-02..15). That lag is not recorded anywhere, so a rebuild cannot reproduce it.
//!
//! So a rebuilt day carries the full opening and closing volume while the live days beside it
//! carry roughly half, and a different half each day. b-good reads a bucket's baseline only while
//! the clock is inside that bucket (features `rvb5`, `rvb20`, `rvb_sofar`), so the difference is
//! confined to those 15 minutes, but there it changes the features. The research's own `tod_agg`
//! counted every print (bars rebuilt with hindsight), i.e. it is the rebuilt file that matches
//! the research's definition and the live files that fall short of it.
//!
//! The nightly import (the source [`backfill`] reads) also holds only stocks whose daily close
//! was inside the import band ($0.10–$25, `PRICE_BAND_MIN`/`MAX`), where the live server writes
//! every stock it saw; b-good scores only stocks trading inside $0.10–$25
//! ([`super::logic::screen`]). On the same days, for the stocks the import holds, outside the
//! three buckets 98.1–98.9 % of rows are identical (0.16–0.38 % of shares).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::NaiveDate;
use market_archive::Archive;
use market_archive::reader::SymbolReader;
use market_events::session::sessions_for;
use market_events::{MarketEvent, SessionKind, Trade, UnixNanos};

use super::{BGoodLive, FACTS_LEAD_NS, Inputs, TOD_SESSIONS, TodDay, day_of, logic};
use crate::n1_live::SecType;
use crate::quotes::Counted;

/// One stock's share of a day's file: its prints, in the order they were recorded, through a
/// live [`BGoodLive`] ticked as the market would tick it (at each print that moves the decided
/// slot, then at the day's last instant before the roll). `sec` is the stock's security type
/// from `assets.json`, as the live inputs carry it (`None`: the symbol-only rule, as live for a
/// stock not in assets).
pub fn rebuild_symbol(
    date: NaiveDate,
    symbol: &str,
    sec: Option<SecType>,
    prints: impl IntoIterator<Item = Trade>,
) -> TodDay {
    let Some(d) = day_of(date) else {
        return TodDay::default();
    };
    let mut b = BGoodLive::new();
    // The market's first tick of the day asks for the inputs (03:30 ET) and starts the watch.
    b.tick(d.t0 - FACTS_LEAD_NS);
    b.set_inputs(Inputs {
        date: Some(date),
        types: sec
            .map(|t| HashMap::from([(symbol.to_string(), t)]))
            .unwrap_or_default(),
        ..Default::default()
    });
    let mut target = i64::MIN;
    let mut engine = chart_engine::ChartEngine::default();
    for t in prints {
        // The live recording carries when a print reached the server; an imported one has
        // none and counts as arriving when it executed (the import is in time order).
        let at = t.receive_ts.map_or(t.event_ts.0, |r| r.0.max(t.event_ts.0));
        // The chart engine's verdict, as live: a print reaching it 2 s after its 15 s interval
        // ended (by the provider's clock, about the arrival, or by the stock's own newer prints)
        // is `excluded:late`, a repeated one `excluded:duplicate`.
        engine.advance_clock(UnixNanos(at));
        let counted = match engine
            .apply_revising_with(&MarketEvent::Trade(t.clone()), false)
            .0
            .first()
        {
            Some(chart_engine::wire::ChartUpdate::Tape(row)) => Counted::from_tape(&row.counted),
            _ => continue,
        };
        // Decide every slot that ended 2 s before the print arrived, as the live rocket clock
        // (the wall, about once a second) had by then. Live also drops prints that waited in
        // the ingest lanes past that point (module docs); nothing here can know which.
        let s = logic::slot_for_ns(at, d.t0);
        if s > target {
            target = s;
            b.tick(at);
        }
        b.apply_trade(&t, counted);
    }
    // The day's last tick, then the roll's `finish`. Live, the roll is the next trading date's
    // first tick (20:00 ET at the earliest), so the slots not yet 2 s old at the last tick
    // before it (the day's final 15 s bar) are never decided and never reach the file. Ticking
    // at the last instant of the day does the same.
    b.tick(d.end - 1);
    b.finish_now().unwrap_or_default()
}

/// The day's parts in one file, in the order the live server writes it.
pub fn merge(date: NaiveDate, parts: Vec<TodDay>) -> TodDay {
    let mut t = TodDay {
        date: Some(date),
        ..Default::default()
    };
    for p in parts {
        t.present.extend(p.present);
        t.rows.extend(p.rows);
    }
    t.sort();
    t
}

/// Security types from `assets.json`, as [`super::load_inputs`] reads them.
pub fn sec_types(archive: &Archive) -> HashMap<String, SecType> {
    archive
        .read_assets()
        .ok()
        .flatten()
        .unwrap_or_default()
        .iter()
        .map(|(s, a)| (s.clone(), crate::n1_live::logic::sec_type(s, Some(&a.name))))
        .collect()
}

/// Rebuilds `date` from the `.swa` files listed in `files` (`(symbol, path)`), on `threads`
/// threads. Any unreadable file fails the whole day: a partial file would be a wrong baseline.
pub fn rebuild_files(
    date: NaiveDate,
    files: &[(String, PathBuf)],
    types: &HashMap<String, SecType>,
    threads: usize,
) -> Result<TodDay, String> {
    let next = AtomicUsize::new(0);
    let parts = Mutex::new(Vec::with_capacity(files.len()));
    let err: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|sc| {
        for _ in 0..threads.max(1) {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((sym, path)) = files.get(i) else {
                        return;
                    };
                    if err.lock().expect("lock").is_some() {
                        return;
                    }
                    match rebuild_file(date, sym, path, types.get(sym).copied()) {
                        Ok(p) => parts.lock().expect("lock").push(p),
                        Err(e) => {
                            err.lock().expect("lock").get_or_insert(e);
                            return;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = err.into_inner().expect("lock") {
        return Err(e);
    }
    Ok(merge(date, parts.into_inner().expect("lock")))
}

fn rebuild_file(
    date: NaiveDate,
    symbol: &str,
    path: &Path,
    sec: Option<SecType>,
) -> Result<TodDay, String> {
    let reader = SymbolReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut failed = None;
    let prints = reader.map_while(|r| match r {
        Ok(v) => Some(v),
        Err(e) => {
            failed = Some(e.to_string());
            None
        }
    });
    let t = rebuild_symbol(
        date,
        symbol,
        sec,
        prints.filter_map(|v| match v.event {
            MarketEvent::Trade(t) if t.symbol == symbol => Some(t),
            _ => None,
        }),
    );
    match failed {
        Some(e) => Err(e),
        None => Ok(t),
    }
}

/// Every `<SYMBOL>.swa` in a directory (a preserved live recording, `live-original/<date>`).
pub fn dir_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if let Some(sym) = p
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".swa"))
        {
            v.push((sym.to_string(), p.clone()));
        }
    }
    v.sort();
    Ok(v)
}

/// The final import's files of `date` (its manifest), or why there are none: a day still being
/// imported, or never imported, is not rebuilt.
pub fn final_files(archive: &Archive, date: NaiveDate) -> Result<Vec<(String, PathBuf)>, String> {
    if !archive.is_final(date) {
        return Err(format!("{date}: no finished import"));
    }
    let m = archive
        .manifest(date)
        .map_err(|e| format!("{date}: manifest: {e}"))?
        .ok_or_else(|| format!("{date}: no manifest"))?;
    let dir = archive.day_dir(date);
    Ok(m.symbols
        .values()
        .map(|e| (e.symbol.clone(), dir.join(&e.file)))
        .collect())
}

/// Writes a rebuilt file unless one is already there (the live server's, or an earlier
/// rebuild): a temp file, then a hard link to the final name, which fails rather than replace.
/// `Ok(false)`: a file existed, nothing written.
pub fn write_new(archive_root: &Path, day: &TodDay) -> std::io::Result<bool> {
    let Some(d) = day.date else { return Ok(false) };
    let dir = archive_root.join("bgood").join("tod");
    std::fs::create_dir_all(&dir)?;
    let p = dir.join(format!("{d}.tsv"));
    if p.exists() {
        return Ok(false);
    }
    let tmp = dir.join(format!("{d}.tsv.rebuild.tmp"));
    std::fs::write(&tmp, day.to_tsv())?;
    let r = std::fs::hard_link(&tmp, &p);
    let _ = std::fs::remove_file(&tmp);
    match r {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether `d` has a regular session (the calendar the server's day roll uses).
fn trading_day(d: NaiveDate) -> bool {
    sessions_for(d)
        .iter()
        .any(|(id, _, _)| id.kind == SessionKind::Regular)
}

/// The [`TOD_SESSIONS`] trading days ending at `latest` (inclusive), oldest first: the sessions
/// the next day's baseline will read once `latest`'s daily bars are in.
pub fn last_sessions(latest: NaiveDate) -> Vec<NaiveDate> {
    let mut v = Vec::with_capacity(TOD_SESSIONS);
    let mut d = latest;
    while v.len() < TOD_SESSIONS {
        if trading_day(d) {
            v.push(d);
        }
        match d.pred_opt() {
            Some(p) => d = p,
            None => break,
        }
    }
    v.reverse();
    v
}

/// What [`backfill`] did with one day.
#[derive(Clone, Debug, PartialEq)]
pub enum Filled {
    /// Rebuilt and written: rows, present stocks.
    Written { rows: usize, present: usize },
    /// Not rebuilt (no finished import yet, or it failed).
    Skipped(String),
}

/// Rebuilds and writes every missing file among the [`TOD_SESSIONS`] sessions ending at
/// `latest` whose final import is in. Days with a file are left alone, whoever wrote it.
pub fn backfill(archive: &Archive, latest: NaiveDate, threads: usize) -> Vec<(NaiveDate, Filled)> {
    let dir = archive.root().join("bgood").join("tod");
    let missing: Vec<NaiveDate> = last_sessions(latest)
        .into_iter()
        .filter(|d| !dir.join(format!("{d}.tsv")).exists())
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }
    let types = sec_types(archive);
    missing
        .into_iter()
        .map(|d| {
            let r = final_files(archive, d)
                .and_then(|f| rebuild_files(d, &f, &types, threads))
                .and_then(|t| match write_new(archive.root(), &t) {
                    Ok(true) => Ok(Filled::Written {
                        rows: t.rows.len(),
                        present: t.present.len(),
                    }),
                    Ok(false) => Ok(Filled::Skipped("a file appeared meanwhile".into())),
                    Err(e) => Err(format!("write: {e}")),
                });
            (d, r.unwrap_or_else(Filled::Skipped))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_events::{Price, UnixNanos};

    fn trade(sym: &str, ns: i64, px: f64, size: u64) -> Trade {
        Trade::new(
            sym,
            UnixNanos(ns),
            Price::from_micros((px * 1e6).round() as i64),
            size,
            1,
        )
    }

    /// The rebuilt file equals what the live object writes when fed the same prints the way the
    /// market feeds it (all stocks interleaved, ticked as they come), and the next trading day's
    /// roll writes it.
    #[test]
    fn per_stock_rebuild_equals_the_live_day() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let d = day_of(date).unwrap();
        let m = 60 * logic::SEC;
        let mut prints = Vec::new();
        for i in 0..600i64 {
            let ns = d.t0 + 30 * m + i * 7 * logic::SEC + 123;
            prints.push(trade(
                "AAA",
                ns,
                1.0 + (i % 9) as f64 * 0.01,
                100 + i as u64,
            ));
            prints.push(trade("BBB", ns + 5, 27.5 + (i % 3) as f64 * 0.1, 50));
            if i % 5 == 0 {
                prints.push(trade("CCC", ns + 9, 0.0712, 10_000));
            }
        }
        // The day's last bars: live never decides the final one (see `rebuild_symbol`).
        for k in [40i64, 20, 5] {
            prints.push(trade("AAA", d.end - k * logic::SEC, 1.05, 100));
        }
        // Live: one object, every stock, the market's ticks; the next session's first tick
        // finishes the day (Wednesday 12-16, 03:30 ET).
        let mut live = BGoodLive::new();
        live.tick(d.t0 - FACTS_LEAD_NS);
        live.set_inputs(Inputs {
            date: Some(date),
            ..Default::default()
        });
        for t in &prints {
            live.tick(t.event_ts.0);
            live.apply_trade(t, Counted::from_effect(t));
        }
        let next = day_of(NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()).unwrap();
        live.tick(next.t0 - FACTS_LEAD_NS);
        let want = live.take_tod_day().expect("watched whole");

        let parts = ["AAA", "BBB", "CCC"]
            .iter()
            .map(|s| {
                rebuild_symbol(
                    date,
                    s,
                    None,
                    prints.iter().filter(|t| t.symbol == *s).cloned(),
                )
            })
            .collect();
        let got = merge(date, parts);
        assert_eq!(got.to_tsv(), want.to_tsv());
        assert!(!got.rows.is_empty());
        assert_eq!(
            got.present,
            vec!["AAA".to_string(), "BBB".to_string(), "CCC".to_string()]
        );
    }

    /// The open's flood as the live market lives it (2026-12-17 fix): every print reaches the
    /// reader on time (+16 ms) but the ingest applies it 25 s later, while the rocket task's
    /// clock keeps to the wall. Gated on the ingest's watermark (what `Market::ingest_fed`
    /// hands b-good before each tick, `fed_through`), the day's
    /// file is the rebuild's, print for print, and nothing is late; on the clock alone (before
    /// the fix) the flood's bars are decided before their prints are applied.
    #[test]
    fn an_ingest_backlog_drops_nothing_behind_the_watermark() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let d = day_of(date).unwrap();
        let open = market_events::session::et(date, 9, 30, 0, 0).unwrap().0;
        let ms = 1_000_000i64;
        let mut prints = Vec::new();
        // Quiet pre-market, then 09:29:50-09:30:40 at a print every 4 ms per stock, the opening
        // crosses at 09:30:00.000 (big size), then quiet again until 09:40.
        for i in 0..240i64 {
            let ns = d.t0 + 300 * logic::SEC + i * 20 * logic::SEC;
            prints.push(trade("AAA", ns, 1.0, 100));
        }
        for (k, sym) in ["AAA", "BBB", "CCC"].iter().enumerate() {
            prints.push(trade(sym, open, 2.0 + k as f64, 250_000));
        }
        for i in 0..12_500i64 {
            let ns = open - 10 * logic::SEC + i * 4 * ms + 1;
            for (k, sym) in ["AAA", "BBB", "CCC"].iter().enumerate() {
                let px = 2.0 + k as f64 + (i % 7) as f64 * 0.01;
                prints.push(trade(sym, ns + k as i64, px, 100 + (i % 13) as u64));
            }
        }
        for i in 0..120i64 {
            let ns = open + 41 * logic::SEC + i * 5 * logic::SEC;
            prints.push(trade("BBB", ns, 3.05, 200));
        }
        prints.sort_by_key(|t| t.event_ts.0);
        for t in prints.iter_mut() {
            t.receive_ts = Some(UnixNanos(t.event_ts.0 + 16 * ms));
        }
        // The ingest: one event at a time in FIFO order, 2.5 ms each (400 a second against the
        // flood's 750), so from 09:29:50 a backlog builds to ~45 s and drains by ~09:31:25.
        let mut applied = Vec::with_capacity(prints.len());
        let mut free = i64::MIN;
        for t in &prints {
            let r = t.receive_ts.unwrap().0;
            let a = r.max(free);
            free = a + 2_500_000;
            applied.push((a, r));
        }
        assert!(applied.iter().any(|(a, r)| a - r > 40 * logic::SEC));
        let run = |watermark: bool| -> (TodDay, usize) {
            let mut b = BGoodLive::new();
            b.tick(d.t0 - FACTS_LEAD_NS);
            b.set_inputs(Inputs {
                date: Some(date),
                ..Default::default()
            });
            // The rocket task decides once a wall second; the ingest applies in between.
            let mut lag_last: Option<(i64, i64)> = None;
            let mut next_tick = (d.t0 / logic::SEC + 1) * logic::SEC;
            let tick = |b: &mut BGoodLive, w: i64, last: Option<(i64, i64)>| {
                if watermark {
                    b.set_fed(last.map(|(r, lag)| super::super::fed_through(w, r, lag)));
                }
                b.tick(w);
            };
            for (t, (a, r)) in prints.iter().zip(&applied) {
                while next_tick <= *a {
                    tick(&mut b, next_tick, lag_last);
                    next_tick += logic::SEC;
                }
                lag_last = Some((*r, a - r));
                b.apply_trade(t, Counted::from_effect(t));
            }
            while next_tick < d.end {
                tick(&mut b, next_tick, lag_last);
                next_tick += 60 * logic::SEC;
            }
            tick(&mut b, d.end - 1, lag_last);
            let late = b.counts.late_prints;
            (b.finish_now().expect("watched whole"), late)
        };
        let want = merge(
            date,
            ["AAA", "BBB", "CCC"]
                .iter()
                .map(|s| {
                    rebuild_symbol(
                        date,
                        s,
                        None,
                        prints.iter().filter(|t| t.symbol == *s).cloned(),
                    )
                })
                .collect(),
        );
        let (got, late) = run(true);
        assert_eq!(late, 0);
        assert_eq!(got.to_tsv(), want.to_tsv());
        // The 09:30 bucket (66) holds every flood print and the crosses.
        let shares = |t: &TodDay, b: u8| -> u64 {
            t.rows.iter().filter(|r| r.1 == b).map(|r| r.3).sum::<u64>()
        };
        assert!(shares(&want, 66) > 750_000);
        let (before, late_before) = run(false);
        assert!(late_before > 20_000, "{late_before}");
        assert!(shares(&before, 66) * 2 < shares(&want, 66));
    }

    #[test]
    fn write_new_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("bgood-rebuild-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let a = TodDay {
            date: Some(date),
            present: vec!["A".into()],
            rows: vec![("A".into(), 1, 2, 3, 4.5)],
        };
        let b = TodDay {
            present: vec!["B".into()],
            ..a.clone()
        };
        assert!(write_new(&dir, &a).unwrap());
        assert!(!write_new(&dir, &b).unwrap());
        let p = dir.join("bgood").join("tod").join("2026-12-15.tsv");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), a.to_tsv());
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_sessions_skip_holidays_and_weekends() {
        let v = last_sessions(NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
        assert_eq!(v.len(), TOD_SESSIONS);
        assert_eq!(v[0], NaiveDate::from_ymd_opt(2026, 11, 18).unwrap());
        assert!(v.contains(&NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()));
        assert!(!v.contains(&NaiveDate::from_ymd_opt(2026, 11, 26).unwrap()));
        assert_eq!(
            *v.last().unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
        );
    }
}
