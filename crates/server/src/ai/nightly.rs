//! The nightly loop (P3 of 00-PLAN.md, owner decision 2026-12-16): after each trading day, on
//! the VPS, CPU only, unattended. Run by `swai loop` (the `ai-loop` compose service), never by
//! the server process.
//!
//! Each night, for the trading date just closed:
//!
//! 1. **Collect.** The server wrote the day's candidate rows and picks ([`crate::ai::rows`],
//!    [`crate::ai::panel::write_day`]); the loop compacts the rows (zstd) and thins days older than
//!    [`KEEP_FULL`] sessions to their training sample. Every whole compacted day (and the picks,
//!    models and reports) is first mirrored to the Pi's durable share ([`mirror_to_durable`],
//!    `AI_DURABLE_DIR`), so the Pi keeps every live day whole while the VPS keeps only samples.
//! 2. **Roll back if the live model drifted** ([`rollback_check`]): a promoted model whose live
//!    calibration gap moved more than [`DRIFT_LIMIT`] from its test gap on each of the last
//!    [`DRIFT_SESSIONS`] sessions is replaced by the one before it.
//! 3. **Train a challenger** with the finalist's recipe: core = sessions up to `i − 46`, θ fixed on
//!    `i − 40 … i − 1` (b-good-2's rule: the highest θ giving ≥ 30 picks a day, uncapped), where
//!    `i` is the first of the latest [`TEST`] sessions, which it never sees.
//! 4. **Test** challenger and live model on those [`TEST`] sessions, each with its own θ and the
//!    live pick rule (30 a day, 2 a stock 10 min apart, none within 30 min after a B0 alert):
//!    precision over picks and recall over the day's runners (stocks with any GOOD candidate),
//!    with a paired day-block bootstrap ([`BOOT_B`] resamples, 2.5 % lower bound).
//! 5. **Promote only on a clear win:** Δprecision LB > 0 **and** Δrecall LB ≥ 0 (P1's S2 rule,
//!    the program's no-regression rule). The promoted model is exactly the tested one. It is
//!    written with its report, then `active.json` is switched; the server picks it up within a
//!    minute, outside the sessions ([`crate::ai::registry`]).
//! 6. **Record:** `ai/loop/status.json` (the panel's model line), `ai/loop/history.jsonl` (one
//!    line a night) and the morning note `ai/loop/reports/<date>.md`.
//!
//! Until there are [`days_needed`] sessions of rows the loop only collects, and says so.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::ai::gbdt;
use crate::ai::outcome::State;
use crate::ai::registry;
use crate::ai::rows::{self, Row};
use crate::bgood::XgbModel;
use crate::bgood::logic::{FEATS, NF, PICK_B0_SKIP_NS, PICK_K, PICK_PER_SYM, PICK_SPACING_NS};

pub const TEST: usize = 20;
pub const CAL: usize = 40;
pub const PURGE_END: usize = 46;
pub const MIN_CORE: usize = 20;
/// The newest core sessions used (memory bound: ~5k sampled rows a session).
pub const MAX_CORE: usize = 250;
/// Training sample: 2 % of candidates by a hash of (date, symbol, ns).
pub const SAMPLE_PER_10K: u64 = 200;
/// Candidates kept per (model, day) for θ and picks (b-good-2's ~30 picks a day sit far above).
pub const TOPN: usize = 3000;
pub const BOOT_B: usize = 2000;
pub const BOOT_SEED: u64 = 20261121;
pub const KEEP_FULL: usize = 90;
pub const DRIFT_LIMIT: f64 = 0.10;
pub const DRIFT_SESSIONS: usize = 5;
pub const DRIFT_MIN_PICKS: usize = 5;

pub fn days_needed() -> usize {
    TEST + PURGE_END + MIN_CORE
}

fn sample_hash(date: &str, sym: &str, ns: i64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in date
        .bytes()
        .chain([0u8])
        .chain(sym.bytes())
        .chain([0u8])
        .chain(ns.to_le_bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub fn in_sample(date: &str, r: &Row) -> bool {
    sample_hash(date, &r.symbol, r.ns) % 10_000 < SAMPLE_PER_10K
}

/// One kept candidate of a test/cal day.
#[derive(Clone, Debug)]
struct Cand {
    sym: u32,
    ns: i64,
    b0: bool,
    good: bool,
    m: [f32; 2],
}

struct DayC {
    cands: Vec<Cand>,
    /// Stocks with any GOOD candidate (the recall denominator).
    runners: HashSet<u32>,
}

/// Scores a day's rows with `models`, keeping each model's top [`TOPN`].
fn load_day(root: &Path, date: &str, models: &[&XgbModel]) -> Option<DayC> {
    let bytes = rows::read_day_bytes(root, date)?;
    let mut names: Vec<String> = Vec::new();
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut all: Vec<Cand> = Vec::new();
    let mut runners = HashSet::new();
    rows::for_each(&bytes, |r| {
        if r.x.len() != NF {
            return;
        }
        let id = *ids.entry(r.symbol.clone()).or_insert_with(|| {
            names.push(r.symbol.clone());
            (names.len() - 1) as u32
        });
        if r.good() {
            runners.insert(id);
        }
        let mut m = [f32::NEG_INFINITY; 2];
        for (k, md) in models.iter().enumerate().take(2) {
            m[k] = md.margin(&r.x);
        }
        all.push(Cand {
            sym: id,
            ns: r.ns,
            b0: r.b0_recent(),
            good: r.good(),
            m,
        });
    })
    .ok()?;
    let mut keep = vec![false; all.len()];
    for k in 0..models.len().min(2) {
        let mut o: Vec<usize> = (0..all.len()).collect();
        o.sort_by(|a, b| {
            all[*b].m[k]
                .partial_cmp(&all[*a].m[k])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for &i in o.iter().take(TOPN) {
            keep[i] = true;
        }
    }
    let mut cands: Vec<Cand> = all
        .into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(c, _)| c)
        .collect();
    cands.sort_by(|a, b| {
        a.ns.cmp(&b.ns)
            .then(names[a.sym as usize].cmp(&names[b.sym as usize]))
    });
    Some(DayC { cands, runners })
}

/// The live pick rule over a day's kept candidates (time order, ties by ticker as live).
fn picks(d: &DayC, k: usize, theta_margin: f32, cap: Option<usize>) -> Vec<usize> {
    let mut take = Vec::new();
    let mut cnt: HashMap<u32, u32> = HashMap::new();
    let mut last: HashMap<u32, i64> = HashMap::new();
    for (i, c) in d.cands.iter().enumerate() {
        if cap.is_some_and(|c| take.len() >= c) {
            break;
        }
        if c.m[k] < theta_margin {
            continue;
        }
        if cnt.get(&c.sym).copied().unwrap_or(0) >= PICK_PER_SYM {
            continue;
        }
        if last.get(&c.sym).is_some_and(|l| c.ns - l < PICK_SPACING_NS) {
            continue;
        }
        // The row's flag is the live rule's `0 <= ns − b0 < 30 min` at the decision.
        let _ = PICK_B0_SKIP_NS;
        if c.b0 {
            continue;
        }
        take.push(i);
        *cnt.entry(c.sym).or_default() += 1;
        last.insert(c.sym, c.ns);
    }
    take
}

/// b-good-2's θ rule on the calibration days, in margin space: the highest margin whose uncapped
/// picks reach 30 a day on average.
fn fit_theta(cal: &[DayC], k: usize) -> f32 {
    let mut allv: Vec<f32> = cal
        .iter()
        .flat_map(|d| d.cands.iter().map(move |c| c.m[k]))
        .filter(|v| v.is_finite())
        .collect();
    allv.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    allv.dedup();
    if allv.is_empty() {
        return f32::INFINITY;
    }
    let target = PICK_K * cal.len();
    let n_at = |v: f32| {
        cal.iter()
            .map(|d| picks(d, k, v, None).len())
            .sum::<usize>()
    };
    let (mut lo, mut hi) = (0usize, allv.len() - 1);
    if n_at(allv[lo]) >= target {
        return allv[lo];
    }
    if n_at(allv[hi]) < target {
        return allv[hi];
    }
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if n_at(allv[mid]) >= target {
            hi = mid
        } else {
            lo = mid
        }
    }
    allv[hi]
}

/// Per test day: (good picks, picks, runners caught, runners), and (sum prob, hits) for calibration.
fn day_metrics(d: &DayC, k: usize, tm: f32) -> ([f64; 4], (f64, f64, f64)) {
    let p = picks(d, k, tm, Some(PICK_K));
    let good = p.iter().filter(|&&i| d.cands[i].good).count();
    let caught: HashSet<u32> = p
        .iter()
        .filter(|&&i| d.cands[i].good)
        .map(|&i| d.cands[i].sym)
        .collect();
    let sp: f64 = p
        .iter()
        .map(|&i| XgbModel::prob(d.cands[i].m[k]) as f64)
        .sum();
    (
        [
            good as f64,
            p.len() as f64,
            caught.len() as f64,
            d.runners.len() as f64,
        ],
        (sp, good as f64, p.len() as f64),
    )
}

struct Boot {
    w: Vec<Vec<f64>>,
}

impl Boot {
    fn new(days: usize) -> Boot {
        let mut s = BOOT_SEED | 1;
        let mut next = || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            s.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let w = (0..BOOT_B)
            .map(|_| {
                let mut c = vec![0f64; days];
                for _ in 0..days {
                    c[(next() % days as u64) as usize] += 1.0;
                }
                c
            })
            .collect();
        Boot { w }
    }

    /// Point Δ and its 2.5 % lower bound of `ratio(a) − ratio(b)`.
    fn delta(&self, an: &[f64], ad: &[f64], bn: &[f64], bd: &[f64]) -> (f64, f64) {
        let r = |n: &[f64], d: &[f64], w: &[f64]| {
            let (sn, sd) = n
                .iter()
                .zip(d)
                .zip(w)
                .fold((0.0, 0.0), |(x, y), ((n, d), w)| (x + n * w, y + d * w));
            if sd > 0.0 { sn / sd } else { 0.0 }
        };
        let one = vec![1.0; an.len()];
        let point = r(an, ad, &one) - r(bn, bd, &one);
        let mut v: Vec<f64> = self.w.iter().map(|w| r(an, ad, w) - r(bn, bd, w)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let q = 0.025 * (v.len() - 1) as f64;
        let (i, f) = (q.floor() as usize, q - q.floor());
        let lb = v[i] + (v[(i + 1).min(v.len() - 1)] - v[i]) * f;
        (point, lb)
    }
}

/// The live (incumbent) model and its pointer JSON (`None` = the frozen finalist).
fn incumbent(root: &Path) -> (XgbModel, Option<Value>, String) {
    let ptr = std::fs::read_to_string(registry::pointer_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    match registry::load_pointer(root) {
        Ok(Some(_)) => {
            let p = ptr.clone().unwrap_or(Value::Null);
            let file = p["file"].as_str().unwrap_or("");
            let txt =
                std::fs::read_to_string(registry::models_dir(root).join(file)).unwrap_or_default();
            match XgbModel::parse(&txt) {
                Ok(m) => {
                    let v = crate::bgood::version(&m);
                    (m, ptr, v)
                }
                Err(_) => frozen(),
            }
        }
        _ => frozen(),
    }
}

fn frozen() -> (XgbModel, Option<Value>, String) {
    let m = XgbModel::parse(include_str!("../bgood/b-good-2.xgb.txt")).expect("embedded");
    let v = crate::bgood::version(&m);
    (m, None, v)
}

fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn write_atomic(p: &Path, body: &[u8]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(tmp, p)
}

/// Per-session calibration gap (mean said − share hit) of the sent picks from `since` on.
fn live_gaps(root: &Path, since: &str) -> Vec<(String, f64, usize)> {
    let mut names: Vec<String> = std::fs::read_dir(crate::ai::panel::picks_dir(root))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".json")
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
        .into_iter()
        .filter(|d| d.as_str() >= since)
        .filter_map(|d| {
            let v: Value = serde_json::from_str(
                &std::fs::read_to_string(
                    crate::ai::panel::picks_dir(root).join(format!("{d}.json")),
                )
                .ok()?,
            )
            .ok()?;
            let r = crate::ai::panel::read_day(&v);
            let done: Vec<&(f32, State)> = r.picks.iter().filter(|p| p.1 != State::Open).collect();
            if done.len() < DRIFT_MIN_PICKS {
                return None;
            }
            let n = done.len() as f64;
            let said = done.iter().map(|p| p.0 as f64).sum::<f64>() / n;
            let hit = done.iter().filter(|p| p.1 == State::Hit).count() as f64 / n;
            Some((d, said - hit, done.len()))
        })
        .collect()
}

/// Step 2: rolls a drifting promoted model back. Returns the note when it did.
pub fn rollback_check(root: &Path) -> Option<String> {
    let (_, ptr, ver) = incumbent(root);
    let ptr = ptr?;
    if ptr["source"] != "promoted" {
        return None;
    }
    let since = ptr["since"]
        .as_str()
        .unwrap_or("")
        .get(..10)
        .unwrap_or("")
        .to_string();
    let ref_gap = ptr["test_gap"].as_f64()?;
    let gaps = live_gaps(root, &since);
    if gaps.len() < DRIFT_SESSIONS {
        return None;
    }
    let tail = &gaps[gaps.len() - DRIFT_SESSIONS..];
    if !tail
        .iter()
        .all(|(_, g, _)| (g - ref_gap).abs() > DRIFT_LIMIT)
    {
        return None;
    }
    let prev = ptr["previous"].as_array().cloned().unwrap_or_default();
    let why = format!(
        "rolled back from {ver}: live calibration gap off its test gap ({ref_gap:+.3}) by more than {DRIFT_LIMIT} on {DRIFT_SESSIONS} sessions ({})",
        tail.iter()
            .map(|(d, g, _)| format!("{d} {g:+.3}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let from = ptr["number"].as_u64();
    let next = match prev.last() {
        Some(p) if p["source"] == "promoted" => {
            let mut p = p.clone();
            p["since"] = json!(now_iso());
            p["why"] = json!(why);
            p["rolled_back"] = json!(true);
            p["from_number"] = json!(from);
            p["previous"] = json!(prev[..prev.len() - 1].to_vec());
            p
        }
        _ => {
            json!({"source": "frozen", "since": now_iso(), "why": why, "rolled_back": true, "from_number": from, "previous": []})
        }
    };
    write_atomic(
        &registry::pointer_path(root),
        serde_json::to_string_pretty(&next)
            .unwrap_or_default()
            .as_bytes(),
    )
    .ok()?;
    Some(why)
}

/// The result of one night.
#[derive(Debug, Default)]
pub struct Night {
    pub state: String,
    pub text: String,
    pub detail: Value,
}

/// Steps 3–5 over the rows on disk. `date` = the session just closed.
pub fn train_and_test(root: &Path, date: &str, threads: usize) -> Night {
    let days = rows::days(root);
    let need = days_needed();
    if days.len() < need {
        return Night {
            state: "collecting".into(),
            text: format!(
                "collecting live sessions: {} of {need} before the first challenger can be tested",
                days.len()
            ),
            detail: json!({"days": days.len(), "needed": need}),
        };
    }
    let n = days.len();
    let i = n - TEST;
    let core_end = i - PURGE_END;
    let core_start = (core_end + 1).saturating_sub(MAX_CORE);
    let core = &days[core_start..=core_end];
    let cal = &days[i - CAL..i];
    let test = &days[i..n];
    let t0 = std::time::Instant::now();
    // Training rows.
    let mut x: Vec<f32> = Vec::new();
    let mut y: Vec<u8> = Vec::new();
    for d in core {
        if let Some(b) = rows::read_day_bytes(root, d) {
            let _ = rows::for_each(&b, |r| {
                if r.x.len() == NF && in_sample(d, &r) {
                    x.extend_from_slice(&r.x);
                    y.push(r.good() as u8);
                }
            });
        }
    }
    let pos = y.iter().filter(|v| **v == 1).count();
    if y.len() < 10_000 || pos < 100 {
        return Night {
            state: "collecting".into(),
            text: format!("too few training rows yet ({} rows, {pos} GOOD)", y.len()),
            detail: json!({"rows": y.len(), "good": pos}),
        };
    }
    let p = gbdt::Params {
        threads,
        ..gbdt::Params::finalist()
    };
    let fit = gbdt::train(&x, &y, NF, &p);
    drop(x);
    let fit_s = t0.elapsed().as_secs_f64();
    // Score: a provisional θ for the parse; the real one comes from the calibration window.
    let prov = gbdt::to_text(crate::bgood::PICK_ID, "0", &FEATS, &fit, 0.5);
    let ch0 = XgbModel::parse(&prov).expect("own export parses");
    let (inc, inc_ptr, inc_ver) = incumbent(root);
    let models: [&XgbModel; 2] = [&inc, &ch0];
    let cal_d: Vec<DayC> = cal
        .iter()
        .filter_map(|d| load_day(root, d, &models))
        .collect();
    let test_d: Vec<DayC> = test
        .iter()
        .filter_map(|d| load_day(root, d, &models))
        .collect();
    if cal_d.len() < CAL || test_d.len() < TEST {
        return Night {
            state: "error".into(),
            text: "rows files unreadable for the calibration or test window".into(),
            detail: json!({}),
        };
    }
    let ch_tm = fit_theta(&cal_d, 1);
    let theta = XgbModel::prob(ch_tm) as f64;
    let ch_theta_margin = gbdt::theta_margin(theta);
    let inc_tm = inc.theta_margin;
    let mut a = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut b = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let (mut cal_ch, mut cal_inc) = ((0.0, 0.0, 0.0), (0.0, 0.0, 0.0));
    for d in &test_d {
        let (m1, c1) = day_metrics(d, 1, ch_theta_margin);
        let (m0, c0) = day_metrics(d, 0, inc_tm);
        for k in 0..4 {
            a[k].push(m1[k]);
            b[k].push(m0[k]);
        }
        cal_ch = (cal_ch.0 + c1.0, cal_ch.1 + c1.1, cal_ch.2 + c1.2);
        cal_inc = (cal_inc.0 + c0.0, cal_inc.1 + c0.1, cal_inc.2 + c0.2);
    }
    let boot = Boot::new(test_d.len());
    let (dp, dp_lb) = boot.delta(&a[0], &a[1], &b[0], &b[1]);
    let (dr, dr_lb) = boot.delta(&a[2], &a[3], &b[2], &b[3]);
    let ratio = |n: &[f64], d: &[f64]| n.iter().sum::<f64>() / d.iter().sum::<f64>().max(1.0);
    let gap = |c: (f64, f64, f64)| if c.2 > 0.0 { (c.0 - c.1) / c.2 } else { 0.0 };
    let pass = dp_lb > 0.0 && dr_lb >= 0.0;
    let detail = json!({
        "date": date,
        "incumbent": inc_ver,
        "train": {"first": core.first(), "last": core.last(), "sessions": core.len(), "rows": y.len(), "good": pos, "fit_s": fit_s},
        "cal": {"first": cal.first(), "last": cal.last()},
        "test": {"first": test.first(), "last": test.last(), "sessions": test_d.len()},
        "theta": theta,
        "challenger": {"precision": ratio(&a[0], &a[1]), "recall": ratio(&a[2], &a[3]), "picks_per_day": a[1].iter().sum::<f64>() / test_d.len() as f64, "cal_gap": gap(cal_ch)},
        "live": {"precision": ratio(&b[0], &b[1]), "recall": ratio(&b[2], &b[3]), "picks_per_day": b[1].iter().sum::<f64>() / test_d.len() as f64, "cal_gap": gap(cal_inc)},
        "d_prec": dp, "d_prec_lb": dp_lb, "d_rec": dr, "d_rec_lb": dr_lb,
        "gate": "d_prec_lb > 0 and d_rec_lb >= 0",
        "pass": pass,
    });
    if !pass {
        return Night {
            state: "kept".into(),
            text: format!(
                "challenger did not beat {inc_ver}: precision {:+.2} pp (LB {:+.2}), recall {:+.2} pp (LB {:+.2})",
                dp * 100.0,
                dp_lb * 100.0,
                dr * 100.0,
                dr_lb * 100.0
            ),
            detail,
        };
    }
    // Promote exactly the tested model.
    let meta_sha = registry::sha256_hex(detail.to_string().as_bytes());
    let txt = gbdt::to_text(crate::bgood::PICK_ID, &meta_sha, &FEATS, &fit, theta);
    let m = match XgbModel::parse(&txt) {
        Ok(m) => m,
        Err(e) => {
            return Night {
                state: "error".into(),
                text: format!("export failed: {e}"),
                detail,
            };
        }
    };
    let ver = crate::bgood::version(&m);
    let file = format!("{ver}.xgb.txt");
    let dir = registry::models_dir(root);
    let why = format!(
        "beat {inc_ver} on the {} sessions {}..{}: precision {:+.2} pp (LB {:+.2}), recall {:+.2} pp (LB {:+.2})",
        test_d.len(),
        test[0],
        test[test.len() - 1],
        dp * 100.0,
        dp_lb * 100.0,
        dr * 100.0,
        dr_lb * 100.0
    );
    let mut prev: Vec<Value> = inc_ptr
        .as_ref()
        .and_then(|p| p["previous"].as_array().cloned())
        .unwrap_or_default();
    prev.push(
        inc_ptr
            .clone()
            .map(|mut p| {
                p["previous"] = json!([]);
                p
            })
            .unwrap_or(json!({"source": "frozen"})),
    );
    let inc_number = inc_ptr
        .as_ref()
        .and_then(|p| p["number"].as_u64())
        .unwrap_or(1);
    let ptr = json!({
        "source": "promoted", "file": file, "sha256": registry::sha256_hex(txt.as_bytes()), "version": ver,
        "number": inc_number + 1, "from_number": inc_number,
        "trained_through": core[core.len() - 1],
        "since": now_iso(), "why": why, "test_gap": gap(cal_ch), "previous": prev,
    });
    let report = model_report(&ver, &detail, &why);
    let ok = write_atomic(&dir.join(&file), txt.as_bytes())
        .and_then(|_| {
            write_atomic(
                &dir.join(format!("{ver}.json")),
                serde_json::to_string_pretty(&detail)
                    .unwrap_or_default()
                    .as_bytes(),
            )
        })
        .and_then(|_| write_atomic(&dir.join(format!("{ver}.report.md")), report.as_bytes()))
        .and_then(|_| {
            write_atomic(
                &registry::pointer_path(root),
                serde_json::to_string_pretty(&ptr)
                    .unwrap_or_default()
                    .as_bytes(),
            )
        });
    match ok {
        Ok(()) => Night {
            state: "promoted".into(),
            text: format!("promoted {ver}: {why}"),
            detail,
        },
        Err(e) => Night {
            state: "error".into(),
            text: format!("promotion not written: {e}"),
            detail,
        },
    }
}

/// A model's one-page report.
pub fn model_report(ver: &str, d: &Value, why: &str) -> String {
    let pct = |v: &Value| {
        v.as_f64()
            .map(|x| format!("{:.2} %", x * 100.0))
            .unwrap_or_else(|| "-".into())
    };
    format!(
        "# b-good-2 model {ver}\n\n{why}\n\n\
         - Trained on {} sessions ({}..{}), {} sampled candidate rows ({} GOOD), CPU, {:.0} s.\n\
         - θ = {:.5}, fixed on {}..{} (30 picks a day, uncapped).\n\
         - Tested on {} unseen sessions ({}..{}), live pick rule, trade-price outcome (+10 % before −5 % in 30 min).\n\n\
         | | Challenger | Live model ({}) |\n|---|---|---|\n\
         | Precision | {} | {} |\n| Recall (runners caught) | {} | {} |\n| Picks a day | {:.1} | {:.1} |\n| Calibration gap (said − happened) | {:+.3} | {:+.3} |\n\n\
         Δprecision {:+.2} pp (LB {:+.2}), Δrecall {:+.2} pp (LB {:+.2}); day-block bootstrap B = {BOOT_B}. Gate: precision LB > 0 and recall LB ≥ 0.\n",
        d["train"]["sessions"],
        d["train"]["first"].as_str().unwrap_or(""),
        d["train"]["last"].as_str().unwrap_or(""),
        d["train"]["rows"],
        d["train"]["good"],
        d["train"]["fit_s"].as_f64().unwrap_or(0.0),
        d["theta"].as_f64().unwrap_or(0.0),
        d["cal"]["first"].as_str().unwrap_or(""),
        d["cal"]["last"].as_str().unwrap_or(""),
        d["test"]["sessions"],
        d["test"]["first"].as_str().unwrap_or(""),
        d["test"]["last"].as_str().unwrap_or(""),
        d["incumbent"].as_str().unwrap_or(""),
        pct(&d["challenger"]["precision"]),
        pct(&d["live"]["precision"]),
        pct(&d["challenger"]["recall"]),
        pct(&d["live"]["recall"]),
        d["challenger"]["picks_per_day"].as_f64().unwrap_or(0.0),
        d["live"]["picks_per_day"].as_f64().unwrap_or(0.0),
        d["challenger"]["cal_gap"].as_f64().unwrap_or(0.0),
        d["live"]["cal_gap"].as_f64().unwrap_or(0.0),
        d["d_prec"].as_f64().unwrap_or(0.0) * 100.0,
        d["d_prec_lb"].as_f64().unwrap_or(0.0) * 100.0,
        d["d_rec"].as_f64().unwrap_or(0.0) * 100.0,
        d["d_rec_lb"].as_f64().unwrap_or(0.0) * 100.0,
    )
}

/// Step 1: compacts finished days and thins old ones to their training sample.
pub fn collect(root: &Path, date: &str) -> Value {
    let mut compacted = 0;
    for d in rows::days(root) {
        if d.as_str() <= date && rows::compact(root, &d).unwrap_or(false) {
            compacted += 1;
        }
    }
    // Before any thinning: the Pi gets each day whole.
    let durable = std::env::var_os("AI_DURABLE_DIR").map(std::path::PathBuf::from);
    let mirrored = match &durable {
        Some(d) => mirror_to_durable(root, d),
        None => json!({"state": "off"}),
    };
    let days = rows::days(root);
    let mut thinned = 0;
    if days.len() > KEEP_FULL {
        for d in &days[..days.len() - KEEP_FULL] {
            // With a durable share configured, a day is thinned only once the Pi has it whole.
            let kept = durable.as_ref().is_none_or(|p| {
                p.join("ai")
                    .join("rows")
                    .join(format!("{d}.rows.zst"))
                    .is_file()
            });
            if kept && rows::thin(root, d, |r| in_sample(d, r)).unwrap_or(false) {
                thinned += 1;
            }
        }
    }
    json!({"compacted": compacted, "thinned": thinned, "days": days.len(), "durable": mirrored})
}

/// Copies `ai/` to the Pi's durable share (`<durable>/ai/...`): compacted row days once (never
/// overwritten, so a thinned copy can never replace the whole one), picks, models and reports
/// whenever their size differs. Each file goes to a `.part` and is renamed. A share that is not
/// mounted (the directory is missing) copies nothing and says so, and [`collect`] then thins no
/// day whose whole copy is not on the Pi.
pub fn mirror_to_durable(root: &Path, durable: &Path) -> Value {
    if !durable.is_dir() {
        return json!({"state": "unmounted", "dir": durable.display().to_string()});
    }
    let src = root.join("ai");
    let dst = durable.join("ai");
    let (mut copied, mut failed) = (0u32, 0u32);
    for sub in ["rows", "picks", "models/b-good-2", "loop/reports"] {
        let Ok(rd) = std::fs::read_dir(src.join(sub)) else {
            continue;
        };
        for e in rd.flatten() {
            let from = e.path();
            let Some(name) = from.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            if !from.is_file() || name.ends_with(".part") || name.ends_with(".tmp") {
                continue;
            }
            // Rows: only finished (compacted, whole) days, and only once.
            let is_rows = sub == "rows";
            if is_rows && !name.ends_with(".rows.zst") {
                continue;
            }
            if is_rows && rows_thinned(&src.join("rows"), &name) {
                continue;
            }
            let to = dst.join(sub).join(&name);
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            match std::fs::metadata(&to) {
                Ok(_) if is_rows => continue,
                Ok(m) if m.len() == size => continue,
                _ => {}
            }
            let part = to.with_file_name(format!("{name}.part"));
            let ok = std::fs::create_dir_all(dst.join(sub)).is_ok()
                && std::fs::copy(&from, &part)
                    .map(|n| n == size)
                    .unwrap_or(false)
                && std::fs::rename(&part, &to).is_ok();
            if ok {
                copied += 1;
            } else {
                let _ = std::fs::remove_file(&part);
                failed += 1;
            }
        }
    }
    json!({"state": if failed == 0 { "ok" } else { "partial" }, "copied": copied, "failed": failed})
}

/// Whether a row day was already thinned on this host (its `<date>.thin` marker).
fn rows_thinned(dir: &Path, name: &str) -> bool {
    let date = name.split('.').next().unwrap_or("");
    dir.join(format!("{date}.thin")).exists()
}

/// One whole night for `date`. Writes status, history and the morning note.
pub fn run(root: &Path, date: &str, threads: usize) -> Value {
    let started = now_iso();
    let collected = collect(root, date);
    let rollback = rollback_check(root);
    let night = if rollback.is_some() {
        Night {
            state: "rolled_back".into(),
            text: rollback.clone().unwrap_or_default(),
            detail: json!({}),
        }
    } else {
        train_and_test(root, date, threads)
    };
    let (_, _, live_ver) = incumbent(root);
    let status = json!({
        "state": night.state, "text": night.text, "date": date, "started": started, "finished": now_iso(),
        "live_version": live_ver, "days": rows::days(root).len(), "needed": days_needed(),
        "schedule": "weekdays after 20:40 ET, on the VPS",
    });
    let base = root.join("ai").join("loop");
    let _ = write_atomic(
        &registry::status_path(root),
        serde_json::to_string_pretty(&status)
            .unwrap_or_default()
            .as_bytes(),
    );
    let line = json!({"status": status, "collect": collected, "detail": night.detail});
    let _ = std::fs::create_dir_all(&base);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(base.join("history.jsonl"))
    {
        use std::io::Write;
        let _ = writeln!(f, "{line}");
    }
    let note = format!(
        "# AI loop, {date}\n\n**{}**: {}\n\nLive model: {live_ver}. Sessions of rows: {} (first test needs {}).\n\n```json\n{}\n```\n",
        night.state,
        night.text,
        status["days"],
        days_needed(),
        serde_json::to_string_pretty(&night.detail).unwrap_or_default()
    );
    let _ = write_atomic(
        &base.join("reports").join(format!("{date}.md")),
        note.as_bytes(),
    );
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(sym: u32, ns: i64, m: f32, good: bool, b0: bool) -> Cand {
        Cand {
            sym,
            ns,
            b0,
            good,
            m: [m, m],
        }
    }

    #[test]
    fn pick_rule_matches_live() {
        let s = crate::bgood::logic::SEC;
        let d = DayC {
            runners: [0u32].into_iter().collect(),
            cands: vec![
                cand(0, 0, 1.0, true, false),
                cand(0, 300 * s, 1.0, false, false), // inside the 10-minute spacing
                cand(0, 700 * s, 1.0, false, false),
                cand(0, 1400 * s, 1.0, false, false), // a third pick of A
                cand(1, 1500 * s, 1.0, false, true),  // B0 recent
                cand(1, 1600 * s, -9.0, false, false), // below θ
            ],
        };
        assert_eq!(picks(&d, 0, 0.0, None), vec![0, 2]);
        let (m, _) = day_metrics(&d, 0, 0.0);
        assert_eq!(m, [1.0, 2.0, 1.0, 1.0]);
    }

    #[test]
    fn bootstrap_bound_brackets() {
        let b = Boot::new(20);
        let an = vec![3.0; 20];
        let ad = vec![10.0; 20];
        let bn = vec![2.0; 20];
        let (p, lb) = b.delta(&an, &ad, &bn, &ad);
        assert!((p - 0.1).abs() < 1e-12 && (lb - 0.1).abs() < 1e-9);
    }

    #[test]
    fn mirror_copies_whole_days_once() {
        let dir = std::env::temp_dir().join(format!("swai-m-{}", std::process::id()));
        let (root, pi) = (dir.join("root"), dir.join("pi"));
        let rows_dir = root.join("ai").join("rows");
        std::fs::create_dir_all(&rows_dir).unwrap();
        std::fs::write(rows_dir.join("2026-12-15.rows.zst"), b"whole").unwrap();
        std::fs::write(rows_dir.join("2026-12-16.rows"), b"open").unwrap();
        assert_eq!(mirror_to_durable(&root, &pi)["state"], "unmounted");
        std::fs::create_dir_all(&pi).unwrap();
        assert_eq!(mirror_to_durable(&root, &pi)["copied"], 1);
        // A later (thinned) rewrite never replaces the Pi's whole copy.
        std::fs::write(rows_dir.join("2026-12-15.rows.zst"), b"thin").unwrap();
        assert_eq!(mirror_to_durable(&root, &pi)["copied"], 0);
        assert_eq!(
            std::fs::read(pi.join("ai/rows/2026-12-15.rows.zst")).unwrap(),
            b"whole"
        );
        assert!(!pi.join("ai/rows/2026-12-16.rows").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collecting_until_enough_days() {
        let dir = std::env::temp_dir().join(format!("swai-n-{}", std::process::id()));
        let n = train_and_test(&dir, "2026-12-16", 1);
        assert_eq!(n.state, "collecting");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
