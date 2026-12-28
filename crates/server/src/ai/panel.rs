//! The AI panel's state (§5 of 00-PLAN.md), computed here and pushed as one whole `ai.panel`
//! frame; clients only render it.
//!
//! The picks are l-stack-1's (`crate::lstack`) since 2026-12-28. Until then they were b-good-2's: it
//! said 40-46 % and 17.6 % of 165 picks came true, no better than the same stocks at other times.
//! l-stack-1's came true 26.6 % of 384 (12-07 to 12-24), and its odds are set from those
//! ([`crate::lstack::odds`]). b-good-2 keeps its own day files for the nightly loop.
//!
//! - **Top picks:** today's picks still inside their 30 minutes, best probability first,
//!   at most [`TOP`]; each with its probability, 2–3 reasons from the model's own attribution
//!   ([`attribution`]) and a sparkline (per-minute closes from 15 minutes before the pick to now).
//! - **Today:** every pick of the day with its outcome so far.
//! - **Track record:** the last [`TRACK_SESSIONS`] sessions' picks ([`History`], read from the
//!   day files [`write_day`] leaves): a calibration strip (said vs happened, by probability
//!   bucket) and each session's hits and misses.
//! - **Check:** what the AI said against what happened, one pair of figures over those sessions
//!   and today's finished picks ([`check_json`]).
//! - **Empty state:** no open pick.
//! - **Model line:** [`model_json`].
//!
//! Outcomes are [`crate::ai::outcome`]'s trade-price rule, the same the loop trains and tests on.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::ai::outcome::{Outcome, State};
use crate::bgood::logic::{FEATS, NF};

pub const FEATURE: &str = "ai.panel.v1";
/// Top picks shown at most.
pub const TOP: usize = 5;
/// Sessions in the track record.
pub const TRACK_SESSIONS: usize = 20;
/// Per-minute closes kept before a pick (the sparkline's lead-in).
pub const SPARK_PRE: usize = 15;

/// A reason: `(icon id, label, log-odds the pick loses without it)`.
pub type Reason = (&'static str, &'static str, f32);

/// The model's own attribution by feature group: `margin(x) − margin(x without the group)` (its
/// features set missing, the model's own default branches), the largest positive 2–3 (a third only
/// when it is at least half the second). A group is `(icon id, label, its columns)`.
pub fn attribution<const N: usize>(
    margin: impl Fn(&[f32; N]) -> f32,
    x: &[f32; N],
    groups: &[(&'static str, &'static str, &[usize])],
) -> Vec<Reason> {
    let full = margin(x);
    let mut out: Vec<Reason> = groups
        .iter()
        .map(|(id, label, columns)| {
            let mut y = *x;
            for &i in *columns {
                y[i] = f32::NAN;
            }
            (*id, *label, full - margin(&y))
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

/// The exact values a pick's card shows on tap, from b-good's features of the stock: `(id, label,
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
    pub reasons: Vec<Reason>,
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

/// The panel's own day files (l-stack-1's picks).
pub fn panel_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("panel")
}

/// b-good-2's day files, which the nightly loop's drift check reads.
pub fn picks_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("picks")
}

/// Writes a finished (or ending) day's picks file `<dir>/<date>.json` ([`panel_dir`],
/// [`picks_dir`]).
pub fn write_day(d: &Path, date: &str, picks: &[PickCard]) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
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

/// The newest [`TRACK_SESSIONS`] picks files of `dir` before `before` (a date, exclusive).
pub fn load_history(dir: &Path, before: &str) -> History {
    let mut names: Vec<String> = std::fs::read_dir(dir)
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
        .filter_map(|d| std::fs::read_to_string(dir.join(format!("{d}.json"))).ok())
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| read_day(&v))
        .collect();
    History { days }
}

/// Calibration buckets over the odds: they run from about 24 % to 33 %, and each of these holds
/// about a third of the picks.
const BUCKETS: [(f32, f32); 3] = [(0.2, 0.26), (0.26, 0.27), (0.27, 1.01)];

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
    pub history: &'a History,
}

/// The panel's model as the clients read it: a fixed model, and where its odds come from.
pub fn model_json() -> Value {
    json!({
        "id": crate::lstack::ID,
        "version": crate::lstack::VERSION,
        "source": "frozen",
        "since": "2026-12-29",
        "why": "its picks came true more often than b-good-2's",
        "theta": crate::lstack::model_a().theta,
        "number": 2,
        "label": "v2",
        "rolled_back": false,
        "line": format!("New model since 29 Dec · odds set from its last {} picks", crate::lstack::ODDS_PICKS),
        "tooltip": "AI model version. v2 picks from the app's own quieter signals, and its odds come from how often its picks really worked.",
    })
}

/// The whole `ai.panel` frame (live market, b-good on: it keeps the stocks' bars).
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
    let empty = top_cards.is_empty().then(|| {
        json!({"kind": "none", "text": "No edge right now", "why": "Nothing moving clears the bar. Picks appear here when one does."})
    });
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
            _ => json!(format!(
                "New here: before joining the panel, its picks came true {:.0}% of the time.",
                crate::lstack::ODDS_RATE * 100.0
            )),
        }
    };
    let with_note = |p: &PickCard| {
        let mut v = p.json();
        v["calib_note"] = note(p.prob);
        v
    };
    json!({
        "type": "ai.panel",
        "v": 1,
        "live": true,
        "beta": true,
        "framing": "Attention and ranking, not a profit signal",
        "day": c.day,
        "now_ns": c.now_ns,
        "model": model_json(),
        "top": top_cards.iter().map(|p| with_note(p)).collect::<Vec<_>>(),
        "empty": empty,
        "today": counts(&today),
        "check": check_json(c.history, &today),
        "picks": sent.iter().rev().map(|p| with_note(p)).collect::<Vec<_>>(),
        "week": {"marks": week, "counts": counts(&week.iter().map(|m| (0.0, State::parse(m))).collect::<Vec<_>>())},
        "track": track,
    })
    .to_string()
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

/// The frame for a connection with no live b-good (replay market, or b-good off).
pub fn unavailable(why: &str) -> String {
    json!({"type": "ai.panel", "v": 1, "live": false, "beta": true, "why": why,
           "model": model_json()})
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribution_ranks_what_the_margin_loses() {
        let margin = |x: &[f32; 4]| x.iter().filter(|v| v.is_finite()).sum::<f32>();
        let g: [(&str, &str, &[usize]); 4] = [
            ("a", "A", &[0]),
            ("b", "B", &[1]),
            ("c", "C", &[2]),
            ("d", "D", &[3]),
        ];
        let ids = |x: [f32; 4]| -> Vec<&str> {
            attribution(margin, &x, &g).iter().map(|r| r.0).collect()
        };
        assert_eq!(
            ids([1.0, 3.0, -2.0, 0.2]),
            ["b", "a"],
            "a weak third is left out"
        );
        assert_eq!(ids([1.0, 3.0, 0.9, -1.0]), ["b", "a", "c"]);
    }

    #[test]
    fn a_restart_never_empties_a_days_record() {
        let dir = std::env::temp_dir().join(format!("sw-picks-{}", std::process::id()));
        let file = picks_dir(&dir).join("2026-12-24.json");
        std::fs::create_dir_all(picks_dir(&dir)).unwrap();
        let day = r#"{"day":"2026-12-24","picks":[{"sent":true,"prob":0.4,"state":"hit"}]}"#;
        std::fs::write(&file, day).unwrap();
        write_day(&picks_dir(&dir), "2026-12-24", &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), day);
        write_day(&picks_dir(&dir), "2026-12-25", &[]).unwrap();
        assert!(picks_dir(&dir).join("2026-12-25.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn track_and_empty_state() {
        let h = History {
            days: vec![DayRecord {
                day: "2026-12-15".into(),
                picks: vec![(0.28, State::Hit), (0.32, State::Miss), (0.25, State::Flat)],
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
