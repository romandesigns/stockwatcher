//! Parity with the research (`round2/D3/feat.py`) on a recorded Train day, and the rule's limits.

use super::*;
use serde_json::Value;

fn kind_of(s: &str) -> NoticeKind {
    *NoticeKind::ALL
        .iter()
        .find(|k| k.as_str() == s)
        .unwrap_or_else(|| panic!("unknown kind {s}"))
}

/// A number field as written, parsed with `str::parse` (correctly rounded): serde_json's own
/// float parse can be one ulp off without its `float_roundtrip` feature, which the server's prices
/// never go through (they are f64 from the feed).
fn raw_f64(line: &str, key: &str) -> Option<f64> {
    let at = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &line[at..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn notice(j: &Value, line: &str) -> (Notice, bool) {
    let n = Notice {
        kind: kind_of(j["kind"].as_str().unwrap()),
        alert_id: j["alert_id"].as_str().unwrap_or("").to_owned(),
        symbol: j["symbol"].as_str().unwrap().to_owned(),
        at_ns: j["at_ns"].as_i64().unwrap(),
        price: raw_f64(line, "price").unwrap(),
        from_flag_pct: raw_f64(line, "from_flag_pct"),
        reasons: Vec::new(),
        since_start_min: None,
        exec_ns: None,
        detail: None,
        spread_bp: None,
        no_quote: false,
    };
    (n, j["sent_default"].as_bool().unwrap_or(true))
}

fn f32_of(s: &str) -> f32 {
    if s == "nan" {
        f32::NAN
    } else {
        s.parse().unwrap()
    }
}

fn same(a: f32, b: f32) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

/// Every candidate row, both margins and every pick of the parity day equal the research's,
/// bit for bit (`lstack_export.py` wrote the research side).
#[test]
fn parity_with_the_research_rows_margins_and_picks() {
    let rows: Vec<Vec<String>> = include_str!("parity.rows.csv")
        .lines()
        .skip(1)
        .map(|l| l.split(',').map(str::to_owned).collect())
        .collect();
    assert!(rows.len() > 100);
    let mut l = LStack::new();
    let mut i = 0;
    let mut picks = 0;
    for line in include_str!("parity.notices.jsonl").lines() {
        let j: Value = serde_json::from_str(line).unwrap();
        let (n, sent) = notice(&j, line);
        let (row, pick) = l.observe_row(&n, sent);
        let Some(x) = row else {
            assert!(pick.is_none());
            continue;
        };
        let want = &rows[i];
        assert_eq!(want[0], n.alert_id, "row {i}");
        assert_eq!(want[1].parse::<i64>().unwrap(), n.at_ns);
        for (k, v) in x.iter().enumerate() {
            assert!(
                same(*v, f32_of(&want[2 + k])),
                "row {i} {}: {v} vs {}",
                NAMES[k],
                want[2 + k]
            );
        }
        assert!(
            same(model_a().margin(&x), f32_of(&want[2 + NF])),
            "row {i} margin a"
        );
        assert!(
            same(model_b().margin(&x), f32_of(&want[3 + NF])),
            "row {i} margin b"
        );
        let lane = pick.as_ref().map(|p| match &p.detail {
            Some(NoticeDetail::LStack(d)) => d.lane.to_string(),
            _ => panic!("pick without its facts"),
        });
        assert_eq!(lane.unwrap_or_default(), want[4 + NF], "row {i} pick");
        if let Some(p) = pick {
            picks += 1;
            assert_eq!(p.kind, NoticeKind::LStack);
            assert_eq!(
                (p.symbol.as_str(), p.at_ns, p.price),
                (n.symbol.as_str(), n.at_ns, n.price)
            );
        }
        i += 1;
    }
    assert_eq!(i, rows.len(), "every research row was produced");
    assert!(picks > 0);
}

#[test]
fn models_and_version_are_the_frozen_ones() {
    assert_eq!(model_a().n_features(), NF);
    assert_eq!(model_b().n_features(), NF);
    assert!(model_a().model_sha256.starts_with(VERSION));
    let names: Vec<&str> = model_a().features.iter().map(String::as_str).collect();
    assert_eq!(names, NAMES);
}

/// The ET clock: 04:00 ET is minute 0 in both EST and EDT (2022-01-03, 2022-07-05).
#[test]
fn time_of_day_in_both_offsets() {
    let est = 1_641_200_400_000_000_000; // 2022-01-03 09:00 UTC = 04:00 EST
    let edt = 1_657_008_000_000_000_000; // 2022-07-05 08:00 UTC = 04:00 EDT
    assert_eq!(tod_and_day(est).0, 0.0);
    assert_eq!(tod_and_day(edt).0, 0.0);
    assert_eq!(tod_and_day(edt + 330 * 60 * SEC).0, 330.0);
}

/// A sent notice, a status notice and this detector's own kind are never candidates; the day's
/// state starts again on a new ET day.
#[test]
fn only_unsent_candidates_and_a_fresh_state_each_day() {
    let mk = |kind, at_ns| Notice {
        kind,
        alert_id: "x".into(),
        symbol: "AAA".into(),
        at_ns,
        price: 2.0,
        from_flag_pct: None,
        reasons: Vec::new(),
        since_start_min: None,
        exec_ns: None,
        detail: None,
        spread_bp: None,
        no_quote: false,
    };
    let t = 1_657_008_000_000_000_000 + 6 * 3600 * SEC;
    let mut l = LStack::new();
    assert!(
        l.observe_row(&mk(NoticeKind::SignalsTrigger, t), true)
            .0
            .is_none()
    );
    assert!(l.observe_row(&mk(NoticeKind::Halted, t), false).0.is_none());
    assert!(l.observe_row(&mk(NoticeKind::LStack, t), false).0.is_none());
    let (r, _) = l.observe_row(&mk(NoticeKind::SignalsTrigger, t + SEC), false);
    assert_eq!(
        r.unwrap()[5],
        1.0,
        "one prior notice of the stock (the sent one)"
    );
    let (r, _) = l.observe_row(&mk(NoticeKind::Halt, t + 86_400 * SEC), false);
    assert_eq!(r.unwrap()[5], 0.0, "a new day starts empty");
}
