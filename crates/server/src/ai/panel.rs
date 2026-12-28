//! The AI panel's state (§5 of 00-PLAN.md), computed here and pushed as one whole `ai.panel`
//! frame; clients only render it.
//!
//! - **Top picks:** today's b-good-2 picks still inside their 30 minutes, best probability first,
//!   at most [`TOP`]; each with its probability, 2–3 reasons from the model's own attribution
//!   ([`reasons`]) and a sparkline (per-minute closes from 15 minutes before the pick to now).
//! - **Today:** every pick of the day with its outcome so far.
//! - **Track record:** the last [`TRACK_SESSIONS`] sessions' picks ([`History`], read from the
//!   day files [`write_day`] leaves): a calibration strip (said vs happened, by probability
//!   bucket) and each session's hits and misses.
//! - **Check:** what the AI said against what happened, one pair of figures over those sessions
//!   and today's finished picks ([`check_json`]).
//! - **Empty state:** why there is nothing to show (no open pick, or b-good silent today).
//! - **Model line:** [`crate::ai::registry::model_json`] and the loop's status.
//!
//! Outcomes are [`crate::ai::outcome`]'s trade-price rule, the same the loop trains and tests on.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::ai::outcome::{Outcome, State};
use crate::bgood::XgbModel;
use crate::bgood::logic::{FEATS, NF};

pub const FEATURE: &str = "ai.panel.v1";
/// Top picks shown at most.
pub const TOP: usize = 5;
/// Sessions in the track record.
pub const TRACK_SESSIONS: usize = 20;
/// Per-minute closes kept before a pick (the sparkline's lead-in).
pub const SPARK_PRE: usize = 15;

/// Reason groups: the model's 46 features by what they describe. A pick's reasons are the groups
/// whose removal (set missing, the model's own default branches) lowers its margin the most.
pub const GROUPS: [(&str, &str, &[&str]); 7] = [
    (
        "volume",
        "Volume building",
        &[
            "ldol1m",
            "ldol5m",
            "ldol15m",
            "n1m",
            "n5m",
            "rv5_5d",
            "rv5_20d",
            "rdvol_day",
            "vx1m",
            "rvb_sofar",
        ],
    ),
    (
        "momentum",
        "Strong momentum",
        &[
            "r15s", "r30s", "r1m", "r3m", "r5m", "r15m", "acc1m", "acc30s",
        ],
    ),
    (
        "trend",
        "Above VWAP / trend",
        &[
            "vwap_d",
            "vwap_above40",
            "ema9_d",
            "ema20_d",
            "ema9_20",
            "ema9_slope",
            "macd",
            "macd_hist",
            "macd_hist_d1m",
        ],
    ),
    (
        "highs",
        "Pressing highs",
        &[
            "rng1m_x", "rng15_x", "body1m", "hi15_d", "hi30_d", "hi60_d", "hod_d", "lod_d",
        ],
    ),
    (
        "gap",
        "Gap / day move",
        &["gain_c1", "gap_h1", "lpx", "ladv20", "mdr20"],
    ),
    (
        "history",
        "Runner history",
        &["runs90", "runs365", "prior_sessions"],
    ),
    ("time", "Time of day", &["tod_min", "ses_code", "age_s"]),
];

/// The model's own attribution by group: `margin(x) − margin(x without the group)`, the largest
/// positive 2–3 (a third only when it is at least half the second).
pub fn reasons(m: &XgbModel, x: &[f32; NF]) -> Vec<(&'static str, &'static str, f32)> {
    let full = m.margin(x);
    let mut out: Vec<(&'static str, &'static str, f32)> = GROUPS
        .iter()
        .map(|(id, label, fs)| {
            let mut y = *x;
            for f in *fs {
                if let Some(i) = FEATS.iter().position(|n| n == f) {
                    y[i] = f32::NAN;
                }
            }
            (*id, *label, full - m.margin(&y))
        })
        .filter(|r| r.2 > 0.0)
        .collect();
    out.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let keep = match out.get(2) {
        Some(t) if t.2 >= out[1].2 * 0.5 => 3,
        _ => 2,
    };
    out.truncate(keep);
    out
}

/// The exact values a pick's card shows on tap, from the features the model read: `(id, label,
/// value, unit)`; `x` = a multiple, `%` = a fraction shown as a percent.
pub fn facts(x: &[f32; NF]) -> Vec<(&'static str, &'static str, f32, &'static str)> {
    let at = |n: &str| {
        FEATS
            .iter()
            .position(|f| *f == n)
            .map(|i| x[i])
            .unwrap_or(f32::NAN)
    };
    vec![
        ("vx1m", "Volume vs 20-min average", at("vx1m"), "x"),
        (
            "rv5_20d",
            "Volume vs usual for this time",
            at("rv5_20d").exp(),
            "x",
        ),
        ("r5m", "Move over 5 min", at("r5m"), "%"),
        ("vwap_d", "From VWAP", at("vwap_d"), "%"),
        ("hod_d", "From high of day", at("hod_d"), "%"),
    ]
}

/// One of today's picks.
#[derive(Clone, Debug)]
pub struct PickCard {
    pub symbol: Arc<str>,
    pub ns: i64,
    pub px: f32,
    /// The latest close-forward-filled price, and the prior session's close (NaN unknown).
    pub last: f32,
    pub prev_close: f32,
    /// Exact values for the tap/hover card ([`facts`]).
    pub facts: Vec<(&'static str, &'static str, f32, &'static str)>,
    pub margin: f32,
    pub prob: f32,
    pub nth: u32,
    pub sent: bool,
    pub version: String,
    pub reasons: Vec<(&'static str, &'static str, f32)>,
    /// Per-minute closes before the pick (oldest first) and since.
    pub pre: Vec<f32>,
    pub post: Vec<f32>,
    pub outcome: Outcome,
}

impl PickCard {
    fn json(&self) -> Value {
        let f = |v: f32| if v.is_finite() { json!(v) } else { Value::Null };
        json!({
            "symbol": &*self.symbol,
            "at_ns": self.ns,
            "price": f(self.px),
            "last": f(self.last),
            "chg": f(if self.prev_close > 0.0 { self.last / self.prev_close - 1.0 } else { f32::NAN }),
            "facts": self.facts.iter().map(|(id, label, v, unit)| json!({"id": id, "label": label, "value": f(*v), "unit": unit})).collect::<Vec<_>>(),
            "prob": f(self.prob),
            "margin": f(self.margin),
            "nth": self.nth,
            "version": self.version,
            "reasons": self.reasons.iter().map(|(id, label, c)| json!({"id": id, "label": label, "contrib": c})).collect::<Vec<_>>(),
            "spark": {"pre": self.pre.iter().map(|v| f(*v)).collect::<Vec<_>>(), "post": self.post.iter().map(|v| f(*v)).collect::<Vec<_>>()},
            "entry": f(self.outcome.entry),
            "state": self.outcome.state.as_str(),
            "ret": f(self.outcome.ret),
            "mfe": f(self.outcome.mfe),
            "mae": f(self.outcome.mae),
            "ends_ns": self.outcome.ends_ns,
        })
    }

    fn record(&self) -> Value {
        json!({
            "symbol": &*self.symbol, "at_ns": self.ns, "prob": self.prob, "margin": self.margin,
            "sent": self.sent, "version": self.version, "state": self.outcome.state.as_str(),
            "entry": if self.outcome.entry.is_finite() { json!(self.outcome.entry) } else { Value::Null },
            "ret": if self.outcome.ret.is_finite() { json!(self.outcome.ret) } else { Value::Null },
        })
    }
}

/// A past session's sent picks: `(prob, state)`.
#[derive(Clone, Debug, Default)]
pub struct DayRecord {
    pub day: String,
    pub picks: Vec<(f32, State)>,
}

/// The track record's sessions, oldest first.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub days: VecDeque<DayRecord>,
}

pub fn picks_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("picks")
}

/// Writes a finished (or ending) day's picks file `<archive>/ai/picks/<date>.json`.
pub fn write_day(archive_root: &Path, date: &str, picks: &[PickCard]) -> std::io::Result<()> {
    let d = picks_dir(archive_root);
    std::fs::create_dir_all(&d)?;
    // A restart starts its day with no picks and still closes it: on 2026-12-20 and 12-27 that
    // replaced a finished day's 30 picks with none, and the track record lost both days.
    let kept = std::fs::read(d.join(format!("{date}.json")))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["picks"].as_array().map(Vec::len))
        .unwrap_or(0);
    if kept > picks.len() {
        tracing::info!(
            date,
            kept,
            now = picks.len(),
            "ai panel: the day's fuller record is kept"
        );
        return Ok(());
    }
    let body =
        json!({"day": date, "picks": picks.iter().map(PickCard::record).collect::<Vec<_>>()});
    let tmp = d.join(format!("{date}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(&body).unwrap_or_default())?;
    std::fs::rename(tmp, d.join(format!("{date}.json")))
}

/// Reads one picks file's sent picks.
pub fn read_day(v: &Value) -> DayRecord {
    DayRecord {
        day: v["day"].as_str().unwrap_or("").to_string(),
        picks: v["picks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|p| p["sent"].as_bool().unwrap_or(false))
                    .map(|p| {
                        (
                            p["prob"].as_f64().unwrap_or(0.0) as f32,
                            State::parse(p["state"].as_str().unwrap_or("")),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// The newest [`TRACK_SESSIONS`] picks files before `before` (a date, exclusive).
pub fn load_history(archive_root: &Path, before: &str) -> History {
    let mut names: Vec<String> = std::fs::read_dir(picks_dir(archive_root))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".json")
                        .map(str::to_string)
                })
                .filter(|d| d.len() == 10 && d.as_str() < before)
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let start = names.len().saturating_sub(TRACK_SESSIONS);
    let days = names[start..]
        .iter()
        .filter_map(|d| {
            std::fs::read_to_string(picks_dir(archive_root).join(format!("{d}.json"))).ok()
        })
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| read_day(&v))
        .collect();
    History { days }
}

/// Calibration buckets over probabilities (b-good-2's θ is about 0.40, so picks start there).
const BUCKETS: [(f32, f32); 5] = [(0.2, 0.3), (0.3, 0.4), (0.4, 0.5), (0.5, 0.6), (0.6, 1.01)];

fn counts(picks: &[(f32, State)]) -> Value {
    let hits = picks.iter().filter(|p| p.1 == State::Hit).count();
    let misses = picks.iter().filter(|p| p.1 == State::Miss).count();
    let flats = picks
        .iter()
        .filter(|p| matches!(p.1, State::Flat | State::NoEntry))
        .count();
    let open = picks.iter().filter(|p| p.1 == State::Open).count();
    json!({"picks": picks.len(), "hits": hits, "misses": misses, "flats": flats, "open": open})
}

/// The track record's JSON: per session, the calibration strip and the last 5 sessions' totals.
pub fn track_json(h: &History) -> Value {
    let all: Vec<(f32, State)> = h
        .days
        .iter()
        .flat_map(|d| d.picks.iter().copied())
        .filter(|p| p.1 != State::Open)
        .collect();
    let calib: Vec<Value> = BUCKETS
        .iter()
        .map(|(lo, hi)| {
            let b: Vec<&(f32, State)> = all.iter().filter(|p| p.0 >= *lo && p.0 < *hi).collect();
            let n = b.len();
            let hits = b.iter().filter(|p| p.1 == State::Hit).count();
            let mean_p = if n > 0 {
                b.iter().map(|p| p.0 as f64).sum::<f64>() / n as f64
            } else {
                f64::NAN
            };
            json!({"lo": lo, "hi": hi.min(1.0), "n": n, "hits": hits,
                   "said": if n > 0 { json!(mean_p) } else { Value::Null },
                   "happened": if n > 0 { json!(hits as f64 / n as f64) } else { Value::Null }})
        })
        .collect();
    let week: Vec<(f32, State)> = h
        .days
        .iter()
        .rev()
        .take(5)
        .flat_map(|d| d.picks.iter().copied())
        .collect();
    json!({
        "sessions": h.days.len(),
        "of": TRACK_SESSIONS,
        "rule": "+10% before -5% within 30 min of the price 30 s after the pick (trade prices)",
        "calib": calib,
        "days": h.days.iter().map(|d| { let mut c = counts(&d.picks); c["day"] = json!(d.day); c }).collect::<Vec<_>>(),
        "week": counts(&week),
    })
}

/// What the AI said against what happened, in one pair of figures: every finished sent pick of the
/// track record's sessions and of today. `said` is the mean probability it gave them, `happened`
/// the share that hit. Flat picks count as not happened, like in the calibration strip; picks still
/// open count in neither. `Null` until a pick has finished. Unlike the strip it includes today, so
/// the panel never shows odds without what became of them.
pub fn check_json(h: &History, today: &[(f32, State)]) -> Value {
    let done = |p: &&(f32, State)| p.1 != State::Open;
    let all: Vec<&(f32, State)> = h
        .days
        .iter()
        .flat_map(|d| d.picks.iter())
        .chain(today)
        .filter(done)
        .collect();
    if all.is_empty() {
        return Value::Null;
    }
    let n = all.len();
    let hits = all.iter().filter(|p| p.1 == State::Hit).count();
    let sessions = h
        .days
        .iter()
        .filter(|d| d.picks.iter().any(|p| p.1 != State::Open))
        .count()
        + usize::from(today.iter().any(|p| p.1 != State::Open));
    json!({
        "said": all.iter().map(|p| p.0 as f64).sum::<f64>() / n as f64,
        "happened": hits as f64 / n as f64,
        "n": n,
        "hits": hits,
        "sessions": sessions,
    })
}

/// Everything the frame needs besides today's cards.
pub struct FrameCtx<'a> {
    pub day: Option<String>,
    pub now_ns: i64,
    pub readiness: Value,
    pub may_send: bool,
    pub history: &'a History,
}

/// The whole `ai.panel` frame (live market, b-good on).
pub fn frame(cards: &[PickCard], c: &FrameCtx) -> String {
    let sent: Vec<&PickCard> = cards.iter().filter(|p| p.sent).collect();
    let mut open: Vec<&PickCard> = sent
        .iter()
        .copied()
        .filter(|p| p.outcome.state == State::Open)
        .collect();
    open.sort_by(|a, b| {
        b.prob
            .partial_cmp(&a.prob)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.ns.cmp(&b.ns))
    });
    let top_cards: Vec<&PickCard> = open.iter().take(TOP).copied().collect();
    let empty = if !c.may_send {
        let why = c.readiness["why"]
            .as_str()
            .unwrap_or("the model is not ready today")
            .to_string();
        Some(json!({"kind": "silent", "text": "No edge right now", "why": why}))
    } else if top_cards.is_empty() {
        Some(
            json!({"kind": "none", "text": "No edge right now", "why": "Nothing moving clears the bar. Picks appear here when one does."}),
        )
    } else {
        None
    };
    let today: Vec<(f32, State)> = sent.iter().map(|p| (p.prob, p.outcome.state)).collect();
    // This week's marks: every sent pick of the last 4 sessions and today, oldest first.
    let mut week: Vec<&'static str> = c
        .history
        .days
        .iter()
        .rev()
        .take(4)
        .rev()
        .flat_map(|d| d.picks.iter().map(|p| p.1.as_str()))
        .collect();
    week.extend(sent.iter().map(|p| p.outcome.state.as_str()));
    let week = &week[week.len().saturating_sub(40)..];
    let track = track_json(c.history);
    let note = |prob: f32| -> Value {
        let b = track["calib"].as_array().and_then(|a| {
            a.iter().find(|b| {
                let (lo, hi) = (
                    b["lo"].as_f64().unwrap_or(0.0) as f32,
                    b["hi"].as_f64().unwrap_or(0.0) as f32,
                );
                prob >= lo && (prob < hi || hi >= 1.0)
            })
        });
        match b {
            Some(b) if b["n"].as_u64().unwrap_or(0) > 0 => json!(format!(
                "When the AI said {}, it happened {:.0}% of the time (last {} sessions).",
                bucket_label(b),
                b["happened"].as_f64().unwrap_or(0.0) * 100.0,
                track["sessions"]
            )),
            _ => json!("No track record for this range yet."),
        }
    };
    let with_note = |p: &PickCard| {
        let mut v = p.json();
        v["calib_note"] = note(p.prob);
        v
    };
    let mut f = json!({
        "type": "ai.panel",
        "v": 1,
        "live": true,
        "beta": true,
        "framing": "Attention and ranking, not a profit signal",
        "day": c.day,
        "now_ns": c.now_ns,
        "model": crate::ai::registry::model_json(),
        "loop": crate::ai::registry::loop_status(),
        "readiness": c.readiness,
        "top": top_cards.iter().map(|p| with_note(p)).collect::<Vec<_>>(),
        "empty": empty,
        "today": counts(&today),
        "check": check_json(c.history, &today),
        "picks": sent.iter().rev().map(|p| with_note(p)).collect::<Vec<_>>(),
        "week": {"marks": week, "counts": counts(&week.iter().map(|m| (0.0, State::parse(m))).collect::<Vec<_>>())},
        "track": track,
    });
    if f["loop"].is_null() {
        f["loop"] = json!({"state": "waiting", "text": "the nightly loop has not run yet"});
    }
    f["model"]["line"] = json!(model_line(&f["model"], &f["loop"]));
    f.to_string()
}

fn bucket_label(b: &Value) -> String {
    let lo = (b["lo"].as_f64().unwrap_or(0.0) * 100.0).round();
    let hi = b["hi"].as_f64().unwrap_or(1.0);
    if hi >= 1.0 {
        format!("{lo:.0}%+")
    } else {
        format!("{lo:.0}–{:.0}%", (hi * 100.0).round())
    }
}

/// The model line: which version, since when, and why ("Model v2 · live since 9 Jan · upgraded
/// itself from v1 (better precision, same recall)").
pub fn model_line(model: &Value, lp: &Value) -> String {
    let since = model["since"].as_str().unwrap_or("");
    let day = chrono::NaiveDate::parse_from_str(since.get(..10).unwrap_or(""), "%Y-%m-%d")
        .map(|d| d.format("%-d %b").to_string())
        .unwrap_or_else(|_| since.to_string());
    let n = model["number"].as_u64().unwrap_or(1);
    let tail = match (
        model["rolled_back"].as_bool().unwrap_or(false),
        model["from_number"].as_u64(),
    ) {
        (true, Some(f)) => format!("rolled back from v{f} after drifting"),
        (true, None) => "rolled back after drifting".to_string(),
        (false, Some(f)) => format!("upgraded itself from v{f} (better precision, same recall)"),
        (false, None) => match lp["state"].as_str() {
            Some("collecting") => "learning from each session".to_string(),
            _ => "next check tonight 8:40 PM ET".to_string(),
        },
    };
    format!("Model v{n} · live since {day} · {tail}")
}

/// The frame for a connection with no live b-good (replay market, or b-good off).
pub fn unavailable(why: &str) -> String {
    json!({"type": "ai.panel", "v": 1, "live": false, "beta": true, "why": why,
           "model": crate::ai::registry::model_json()})
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_come_from_the_model() {
        let m = crate::bgood::model2();
        let mut x = [f32::NAN; NF];
        for (i, v) in x.iter_mut().enumerate() {
            *v = (i as f32 * 0.37).sin();
        }
        let r = reasons(&m, &x);
        assert!(r.len() <= 3);
        for w in r.windows(2) {
            assert!(w[0].2 >= w[1].2);
        }
        assert!(r.iter().all(|r| r.2 > 0.0));
        // Every feature belongs to exactly one group.
        for f in FEATS {
            assert_eq!(GROUPS.iter().filter(|g| g.2.contains(&f)).count(), 1, "{f}");
        }
    }

    #[test]
    fn a_restart_never_empties_a_days_record() {
        let dir = std::env::temp_dir().join(format!("sw-picks-{}", std::process::id()));
        let file = picks_dir(&dir).join("2026-12-24.json");
        std::fs::create_dir_all(picks_dir(&dir)).unwrap();
        let day = r#"{"day":"2026-12-24","picks":[{"sent":true,"prob":0.4,"state":"hit"}]}"#;
        std::fs::write(&file, day).unwrap();
        write_day(&dir, "2026-12-24", &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), day);
        write_day(&dir, "2026-12-25", &[]).unwrap();
        assert!(picks_dir(&dir).join("2026-12-25.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn model_line_names_the_version() {
        let m = json!({"since": "2026-11-22", "number": 1});
        assert_eq!(
            model_line(&m, &json!({})),
            "Model v1 · live since 22 Nov · next check tonight 8:40 PM ET"
        );
        let m = json!({"since": "2027-01-09T01:30:00Z", "number": 2, "from_number": 1});
        assert_eq!(
            model_line(&m, &json!({})),
            "Model v2 · live since 9 Jan · upgraded itself from v1 (better precision, same recall)"
        );
    }

    #[test]
    fn track_and_empty_state() {
        let h = History {
            days: vec![DayRecord {
                day: "2026-12-15".into(),
                picks: vec![(0.42, State::Hit), (0.55, State::Miss), (0.41, State::Flat)],
            }]
            .into(),
        };
        let t = track_json(&h);
        assert_eq!(t["calib"][2]["n"], 2);
        assert_eq!(t["calib"][2]["hits"], 1);
        assert_eq!(t["week"]["misses"], 1);
        let c = FrameCtx {
            day: Some("2026-12-16".into()),
            now_ns: 1,
            readiness: json!({"state": "ready"}),
            may_send: true,
            history: &h,
        };
        let f: Value = serde_json::from_str(&frame(&[], &c)).unwrap();
        assert_eq!(f["empty"]["kind"], "none");
        assert_eq!(f["beta"], true);
        assert_eq!(f["check"]["n"], 3);
    }

    #[test]
    fn check_pools_finished_picks_with_today() {
        assert!(check_json(&History::default(), &[]).is_null());
        assert!(check_json(&History::default(), &[(0.4, State::Open)]).is_null());
        let h = History {
            days: vec![
                DayRecord {
                    day: "2026-12-15".into(),
                    picks: vec![(0.5, State::Hit), (0.4, State::Miss)],
                },
                // A session without a sent pick is not a session the figures rest on.
                DayRecord {
                    day: "2026-12-16".into(),
                    picks: vec![],
                },
            ]
            .into(),
        };
        let c = check_json(
            &h,
            &[(0.4, State::Flat), (0.3, State::Miss), (0.9, State::Open)],
        );
        assert_eq!(c["n"], 4);
        assert_eq!(c["hits"], 1);
        assert_eq!(c["sessions"], 2);
        assert_eq!(c["happened"], 0.25);
        assert!((c["said"].as_f64().unwrap() - 0.4).abs() < 1e-6);
    }
}
