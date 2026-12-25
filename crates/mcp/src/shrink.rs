//! Keeping tool output small. Production frames run from a few hundred bytes to ~5 MB (the
//! detection board), and one tool call must never flood the agent's context: every result is
//! summarized (the views below) or generically shrunk, then capped in characters.

use serde_json::{Map, Value, json};

pub const DEFAULT_MAX_CHARS: usize = 12_000;
pub const HARD_MAX_CHARS: usize = 60_000;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Items kept per array.
    pub items: usize,
    /// Keys kept per object.
    pub keys: usize,
    /// Characters kept per string.
    pub chars: usize,
    /// Nesting kept; deeper values become a one-line note.
    pub depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            items: 8,
            keys: 40,
            chars: 240,
            depth: 6,
        }
    }
}

pub fn shrink(v: &Value, l: Limits) -> Value {
    shrink_at(v, l, 0)
}

fn shrink_at(v: &Value, l: Limits, depth: usize) -> Value {
    match v {
        Value::String(s) if s.chars().count() > l.chars => {
            let head: String = s.chars().take(l.chars).collect();
            Value::String(format!("{head}…(+{} chars)", s.chars().count() - l.chars))
        }
        Value::Array(a) if depth >= l.depth => Value::String(format!("[array of {}]", a.len())),
        Value::Object(o) if depth >= l.depth => {
            Value::String(format!("{{object, {} keys}}", o.len()))
        }
        Value::Array(a) => {
            let mut out: Vec<Value> = a
                .iter()
                .take(l.items)
                .map(|x| shrink_at(x, l, depth + 1))
                .collect();
            if a.len() > l.items {
                out.push(Value::String(format!(
                    "…(+{} more of {})",
                    a.len() - l.items,
                    a.len()
                )));
            }
            Value::Array(out)
        }
        Value::Object(o) => {
            let mut out = Map::new();
            for (k, x) in o.iter().take(l.keys) {
                out.insert(k.clone(), shrink_at(x, l, depth + 1));
            }
            if o.len() > l.keys {
                out.insert(
                    "…".into(),
                    Value::String(format!("+{} more keys", o.len() - l.keys)),
                );
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// JSON, cut at `max` characters with a note saying so.
pub fn render(v: &Value, max: usize) -> String {
    // Compact, not pretty: indentation alone doubled a detection summary in production.
    let s = v.to_string();
    cap(s, max)
}

pub fn cap(s: String, max: usize) -> String {
    let max = max.clamp(500, HARD_MAX_CHARS);
    let n = s.chars().count();
    if n <= max {
        return s;
    }
    let head: String = s.chars().take(max).collect();
    format!("{head}\n…[truncated: {max} of {n} chars; narrow the request or raise max_chars]")
}

/// Epoch ms (or ns, detected by size) as RFC 3339 UTC.
pub fn iso(t: &Value) -> Value {
    let Some(n) = t.as_i64() else {
        return Value::Null;
    };
    let ms = if n > 10_000_000_000_000 {
        n / 1_000_000
    } else {
        n
    };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| Value::String(d.format("%Y-%m-%dT%H:%M:%SZ").to_string()))
        .unwrap_or(Value::Null)
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for k in keys {
        if let Some(x) = v.get(*k)
            && !x.is_null()
        {
            out.insert((*k).to_owned(), x.clone());
        }
    }
    Value::Object(out)
}

fn arr(v: &Value, k: &str) -> Vec<Value> {
    v.get(k)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `/api/replay/state`: the symbol list (thousands) becomes a count, the days a plain list.
pub fn replay_state(v: &Value) -> Value {
    let mut out = v.as_object().cloned().unwrap_or_default();
    if let Some(Value::Array(s)) = out.remove("symbols") {
        out.insert("symbolCount".into(), s.len().into());
    }
    if let Some(Value::Array(days)) = out.get("days").cloned() {
        let list: Vec<Value> = days
            .iter()
            .map(|d| d.get("day").cloned().unwrap_or_else(|| d.clone()))
            .collect();
        out.insert("days".into(), Value::Array(list));
    }
    if let Some(c) = out.get("clock").cloned() {
        out.insert("clockIso".into(), iso(&c["now"]));
    }
    for k in ["start", "end"] {
        if let Some(t) = out.get(k).cloned()
            && !t.is_null()
        {
            out.insert(format!("{k}Iso"), iso(&t));
        }
    }
    Value::Object(out)
}

fn episode_row(r: &Value) -> Value {
    let mut row = pick(
        r,
        &[
            "symbol",
            "family",
            "variant",
            "state",
            "segment",
            "episode_id",
            "warmup",
        ],
    );
    row["first_detected"] = iso(&r["first_detected_at"]);
    row["last_material"] = iso(&r["last_material_at"]);
    if let Some(s) = r.get("summary").filter(|s| !s.is_null()) {
        row["summary"] = shrink(
            s,
            Limits {
                items: 4,
                chars: 160,
                depth: 3,
                ..Limits::default()
            },
        );
    }
    row
}

fn transition_row(t: &Value) -> Value {
    let tr = t.get("transition").unwrap_or(t);
    let mut row = pick(
        tr,
        &[
            "symbol",
            "family",
            "event",
            "from",
            "to",
            "reason",
            "certainty",
            "episode_id",
        ],
    );
    row["observed"] = iso(&tr["observed_at"]);
    row["seq"] = t.get("sequence").cloned().unwrap_or(Value::Null);
    row
}

/// The detection board (`/api/detection`, `detection.snapshot`): meta, data health, the active
/// episodes, the newest `top` recent episodes and transitions, and the symbols with context.
pub fn detection(v: &Value, top: usize) -> Value {
    let snap = v.get("snapshot").cloned().unwrap_or(Value::Null);
    let mut recent = arr(&snap, "recent");
    recent.sort_by_key(|r| std::cmp::Reverse(r["last_material_at"].as_i64().unwrap_or(0)));
    let active = arr(&snap, "active");
    let mut trans = arr(v, "transitions");
    trans.sort_by_key(|t| std::cmp::Reverse(t["sequence"].as_i64().unwrap_or(0)));
    let ds = snap.get("data_status").cloned().unwrap_or(Value::Null);
    json!({
        "type": v["type"],
        "source": v["source"],
        "enabled": v["enabled"],
        "alertsEnabled": v["alertsEnabled"],
        "rebuilding": v["rebuilding"],
        "cursor": v["cursor"],
        "policy": snap["policy"],
        "asOf": iso(&snap["as_of"]),
        "barEnd": iso(&snap["bar_end"]),
        "fidelity": snap["fidelity"],
        "monitored": snap["monitored"],
        "dataStatus": {
            "disabled_reason": ds["disabled_reason"],
            "global_interruption": ds["global_interruption"],
            "history_pending": ds["history_pending_symbols"].as_array().map(Vec::len),
            "interrupted": ds["interrupted_symbols"].as_array().map(Vec::len),
        },
        "activeCount": active.len(),
        "active": active.iter().take(top).map(episode_row).collect::<Vec<_>>(),
        "recentCount": recent.len(),
        "recent": recent.iter().take(top).map(episode_row).collect::<Vec<_>>(),
        "transitionsCount": trans.len(),
        "transitions": trans.iter().take(top).map(transition_row).collect::<Vec<_>>(),
        "contextSymbols": v.get("context").and_then(Value::as_object).map(|o| o.keys().cloned().collect::<Vec<_>>()),
    })
}

/// Change % as the clients compute it: against `pc`, else the fallback reference `o`.
pub fn quote_change(q: &Value) -> Option<f64> {
    let p = q["p"].as_f64()?;
    let r = q["pc"]
        .as_f64()
        .filter(|x| *x > 0.0 && q["pcb"] != "guard")
        .or_else(|| q["o"].as_f64())?;
    (r > 0.0).then(|| (p - r) / r * 100.0)
}

/// The quote board, ranked: `sort` = `change` (default), `volume` or `symbol`; `symbols`
/// filters to those tickers.
pub fn quotes(v: &Value, top: usize, sort: &str, symbols: &[String]) -> Value {
    let mut rows: Vec<Value> = arr(v, "quotes")
        .into_iter()
        .filter(|q| {
            symbols.is_empty()
                || q["s"]
                    .as_str()
                    .is_some_and(|s| symbols.iter().any(|w| w.eq_ignore_ascii_case(s)))
        })
        .map(|q| {
            let mut r = pick(&q, &["s", "p", "pc", "o", "v", "n", "pre", "name"]);
            r["chgPct"] = quote_change(&q).map(|c| (c * 100.0).round() / 100.0).into();
            r
        })
        .collect();
    let total = rows.len();
    match sort {
        "volume" => rows.sort_by(|a, b| {
            b["v"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["v"].as_f64().unwrap_or(0.0))
        }),
        "symbol" => rows.sort_by(|a, b| a["s"].as_str().cmp(&b["s"].as_str())),
        _ => rows.sort_by(|a, b| {
            b["chgPct"]
                .as_f64()
                .unwrap_or(f64::MIN)
                .total_cmp(&a["chgPct"].as_f64().unwrap_or(f64::MIN))
        }),
    }
    rows.truncate(top);
    json!({ "t": iso(&v["t"]), "total": total, "sort": sort, "rows": rows })
}

/// `chart.snapshot`: the last `bars` candles as `[time, o, h, l, c, v]`, the session's high,
/// low and volume, the profile's point of control and the latest LULD band.
pub fn chart(v: &Value, bars: usize) -> Value {
    let candles = arr(v, "candles");
    let (mut hi, mut lo, mut vol) = (f64::MIN, f64::MAX, 0.0);
    for c in &candles {
        hi = hi.max(c["h"].as_f64().unwrap_or(f64::MIN));
        lo = lo.min(c["l"].as_f64().unwrap_or(f64::MAX));
        vol += c["v"].as_f64().unwrap_or(0.0);
    }
    let tail: Vec<Value> = candles
        .iter()
        .skip(candles.len().saturating_sub(bars))
        .map(|c| json!([iso(&c["t"]), c["o"], c["h"], c["l"], c["c"], c["v"]]))
        .collect();
    let poc = arr(&v["profile"], "rows")
        .into_iter()
        .max_by(|a, b| {
            a["v"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&b["v"].as_f64().unwrap_or(0.0))
        })
        .map(|r| r["p"].clone());
    let last = candles.last().map(|c| c["c"].clone());
    json!({
        "symbol": v["symbol"],
        "timeframe": v["timeframe"],
        "session": v["session"]["id"],
        "clock": iso(&v["clock"]["now"]),
        "prevClose": v["prevClose"],
        "last": last,
        "high": (!candles.is_empty()).then_some(hi),
        "low": (!candles.is_empty()).then_some(lo),
        "volume": vol,
        "candleCount": candles.len(),
        "candles[t,o,h,l,c,v]": tail,
        "gaps": arr(v, "gaps").len(),
        "halts": shrink(&v["halts"], Limits { items: 5, ..Limits::default() }),
        "luldLatest": arr(v, "luld").last().cloned(),
        "profilePoc": poc,
    })
}

/// `GET /api/settings` / `settings.snapshot`: one namespace's whole document, or the index.
pub fn settings(v: &Value, ns: Option<&str>) -> Value {
    let docs = arr(v, "docs");
    match ns {
        Some(ns) => docs
            .iter()
            .find(|d| d["ns"] == ns)
            .cloned()
            .unwrap_or_else(|| json!({ "error": "no such namespace", "ns": ns })),
        None => json!({
            "count": docs.len(),
            "namespaces": docs.iter().map(|d| json!({
                "ns": d["ns"], "rev": d["rev"], "updatedAt": iso(&d["updatedAt"]),
                "bytes": d["value"].to_string().len(),
            })).collect::<Vec<_>>(),
        }),
    }
}

/// A frame for `watch`, by type: detection boards get their view, the rest a generic shrink.
pub fn frame(v: &Value, top: usize) -> Value {
    match v["type"].as_str().unwrap_or("") {
        "detection.snapshot" => detection(v, top),
        "quotes.snapshot" | "quotes.update" => {
            let mut q = quotes(v, top, "change", &[]);
            if let Some(g) = v.get("gone") {
                q["gone"] = shrink(g, Limits::default());
            }
            q["type"] = v["type"].clone();
            q
        }
        "chart.snapshot" => chart(v, top),
        _ => shrink(
            v,
            Limits {
                items: top.max(3),
                ..Limits::default()
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrink_caps_arrays_strings_and_depth() {
        let v = json!({"a": (0..20).collect::<Vec<_>>(), "s": "x".repeat(300), "d": {"e": {"f": {"g": [1]}}}});
        let l = Limits {
            items: 3,
            chars: 10,
            depth: 3,
            ..Limits::default()
        };
        let s = shrink(&v, l);
        assert_eq!(s["a"].as_array().unwrap().len(), 4);
        assert_eq!(s["a"][3], "…(+17 more of 20)");
        assert!(s["s"].as_str().unwrap().starts_with("xxxxxxxxxx…(+290"));
        assert_eq!(s["d"]["e"]["f"], "{object, 1 keys}");
    }

    #[test]
    fn cap_marks_truncation() {
        let s = cap("y".repeat(2000), 600);
        assert!(s.contains("[truncated: 600 of 2000 chars"));
        assert_eq!(cap("short".into(), 600), "short");
    }

    #[test]
    fn replay_state_drops_the_symbol_list() {
        let v = json!({"symbols": ["A","B"], "days": [{"day":"2026-12-21","symbols":7}], "clock": {"now": 1797863400000_i64}});
        let s = replay_state(&v);
        assert_eq!(s["symbolCount"], 2);
        assert!(s.get("symbols").is_none());
        assert_eq!(s["days"], json!(["2026-12-21"]));
        assert_eq!(s["clockIso"], "2026-12-21T14:30:00Z");
    }

    #[test]
    fn quotes_rank_by_change_with_the_clients_reference_rule() {
        let v = json!({"t": 0, "quotes": [
            {"s":"A","p":2.0,"pc":1.0,"o":1.5,"v":10},
            {"s":"B","p":1.1,"o":1.0,"v":99},
            {"s":"C","p":3.0,"pc":1.0,"pcb":"guard","o":3.0,"v":5}
        ]});
        let q = quotes(&v, 2, "change", &[]);
        assert_eq!(q["total"], 3);
        assert_eq!(q["rows"][0]["s"], "A");
        assert_eq!(q["rows"][0]["chgPct"], 100.0);
        assert_eq!(q["rows"][1]["s"], "B");
        let q = quotes(&v, 5, "volume", &["c".into()]);
        assert_eq!(q["rows"].as_array().unwrap().len(), 1);
        assert_eq!(q["rows"][0]["chgPct"], 0.0);
    }

    #[test]
    fn chart_keeps_the_tail() {
        let v = json!({"symbol":"X","candles":[
            {"t":0,"o":1,"h":2,"l":0.5,"c":1.5,"v":10},
            {"t":60000,"o":1.5,"h":3,"l":1,"c":2.5,"v":5}],
            "profile":{"rows":[{"p":1.0,"v":3},{"p":2.0,"v":9}]}});
        let c = chart(&v, 1);
        assert_eq!(c["candleCount"], 2);
        assert_eq!(c["high"], 3.0);
        assert_eq!(c["volume"], 15.0);
        assert_eq!(c["candles[t,o,h,l,c,v]"].as_array().unwrap().len(), 1);
        assert_eq!(c["profilePoc"], 2.0);
        assert_eq!(c["last"], 2.5);
    }

    #[test]
    fn settings_index_or_one() {
        let v = json!({"docs":[{"ns":"a","rev":1,"updatedAt":0,"value":{"k":1}}]});
        assert_eq!(settings(&v, None)["count"], 1);
        assert_eq!(settings(&v, Some("a"))["value"]["k"], 1);
        assert!(settings(&v, Some("zz")).get("error").is_some());
    }
}
