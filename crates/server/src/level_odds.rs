//! Measured odds at key levels and today's **volume walls** (`levels.odds.v1`), pushed with the
//! chart's levels frame (crate::chart_context) so the clients only draw them.
//!
//! # Where the numbers come from
//!
//! The key-levels research (owner-approved 2026-12-11; branch `research/key-levels`, design frozen
//! in docs/research/key-levels/DESIGN.md there, tables in
//! `outputs/stockwatcher-key-levels/TABLES.md`): for StockWatcher's universe ($0.10-$25 movers),
//! when price comes to a level, how often does it break through and hold (BH) or turn back (RJ)
//! within 10 minutes, against a random-level control placed the same way. Train 2021-11..2025-03,
//! then ONE sealed holdout 2025-10-01..2026-03-20 (118 trading days), opened once.
//!
//! Every figure below is the **holdout** column of TABLES.md section 1 (the "train vs holdout"
//! table): `rate` the level's own rate, `random` the reweighted random-level control, `same_kind`
//! the level's own-kind placebo (the same kind and width shifted 2-10 %, rate minus the
//! "holdout own-placebo lift"), `tests` the holdout test count of section 3. Nothing here is
//! computed at run time and nothing is invented: a level or side the research did not carry to
//! the holdout has no figures (`None`), and the chart's other lines (high / low of day, opening
//! ranges of other timeframes) get no entry at all.
//!
//! Grades, from the same tables:
//! - **strong**: LULD bands (turned back ~70 % vs ~40 % random, own placebo ~42 %), high-volume
//!   nodes and the point of control (broke and held 4-17 % vs ~32 %). Robust on train AND holdout,
//!   own-placebo lift included.
//! - **weak**: everything else the chart draws that was measured: the previous close and the
//!   premarket low turn back LESS often than a random line; the premarket high, the open and the
//!   opening ranges are within a few points of random. The clients draw these fainter.
//!
//! # Volume walls
//!
//! The research's `hvn` and `poc` (DESIGN.md section 5), ported exactly: the session volume
//! profile from 04:00 over every volume-counted print (`ChartEngine::day_volume`), binned at
//! `zones::profile::bin_width` of the date's first volume-counted print; `hvn` = production's
//! volume-shelf rule (`zones::profile::Profile::zones`, frozen variant C) on that profile, `poc`
//! = the bin with the most volume. The research computes them from prints sorted by execution
//! time; this reads per-price totals, which give the same bins (integer share sums are exact in
//! f64) except in two corners the parity test measures: a tie for the most-traded bin (the
//! research keeps the bin that reached the top first, this the lowest) and a profile past
//! `MAX_BINS` (prints dropped in a different order).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use chart_engine::{DayVolume, Timeframe};
use serde::Serialize;

use crate::zones::profile::{Profile, bin_width};

/// The `welcome.features` entry: `chart.levels` frames of the live market carry `walls` and
/// `odds` (crate::chart_context module docs). Additive fields: an older client ignores them.
pub const ODDS_FEATURE: &str = "levels.odds.v1";

/// One volume wall: `kind` "hvn" (a high-volume node) or "poc" (point of control), `[lo, hi]`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Wall {
    pub kind: &'static str,
    pub lo: f64,
    pub hi: f64,
}

/// The research's price of a print (data.rs `px: micros / 1e6`), so bins match bit for bit.
fn px(p: market_events::Price) -> f64 {
    p.micros() as f64 / 1e6
}

/// Today's volume walls from the day's volume per price: the high-volume nodes, then the point
/// of control, each `[lo, hi]` (module docs).
pub fn walls(day: &DayVolume) -> Vec<Wall> {
    let w = bin_width(px(day.first));
    let mut prof = Profile::new(w);
    let mut bins: BTreeMap<i64, f64> = BTreeMap::new();
    for &(p, v) in &day.rows {
        let x = px(p);
        prof.add(x, v as f64);
        *bins.entry((x / w).floor() as i64).or_insert(0.0) += v as f64;
    }
    let mut out: Vec<Wall> = prof
        .zones()
        .into_iter()
        .map(|(lo, hi, _)| Wall {
            kind: "hvn",
            lo,
            hi,
        })
        .collect();
    // The most-traded bin; a tie keeps the lowest (module docs).
    let mut best: Option<(i64, f64)> = None;
    for (&b, &v) in &bins {
        if best.is_none_or(|(_, m)| v > m) {
            best = Some((b, v));
        }
    }
    if let Some((b, _)) = best {
        let lo = b as f64 * w;
        out.push(Wall {
            kind: "poc",
            lo,
            hi: lo + w,
        });
    }
    out
}

/// One side of a level: how price behaved when it came from that side (module docs).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OddsStat {
    /// "reject" (turned back) or "breakHold" (broke through and held).
    pub outcome: &'static str,
    /// The level's rate, percent.
    pub rate: f64,
    /// The random-level control's rate, percent.
    pub random: f64,
    /// The level's own-kind placebo (same kind and width, shifted 2-10 %), percent.
    pub same_kind: f64,
    /// Holdout tests behind `rate`.
    pub tests: u32,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelOdds {
    /// "strong" or "weak" (module docs).
    pub grade: &'static str,
    /// The chart's mark for a strong level: "bounce" (turns price back) or "wall" (rarely broken).
    pub glyph: Option<&'static str>,
    /// Price came up to the level from under it.
    pub from_below: Option<OddsStat>,
    /// Price came down to the level from over it.
    pub from_above: Option<OddsStat>,
}

const fn rj(rate: f64, random: f64, own_lift: f64, tests: u32) -> Option<OddsStat> {
    Some(OddsStat {
        outcome: "reject",
        rate,
        random,
        same_kind: rate - own_lift,
        tests,
    })
}

const fn bh(rate: f64, random: f64, own_lift: f64, tests: u32) -> Option<OddsStat> {
    Some(OddsStat {
        outcome: "breakHold",
        rate,
        random,
        same_kind: rate - own_lift,
        tests,
    })
}

const fn strong(
    glyph: &'static str,
    below: Option<OddsStat>,
    above: Option<OddsStat>,
) -> LevelOdds {
    LevelOdds {
        grade: "strong",
        glyph: Some(glyph),
        from_below: below,
        from_above: above,
    }
}

const fn weak(below: Option<OddsStat>, above: Option<OddsStat>) -> LevelOdds {
    LevelOdds {
        grade: "weak",
        glyph: None,
        from_below: below,
        from_above: above,
    }
}

// TABLES.md section 1, holdout columns: (rate, control, own-placebo lift), n from section 3.
const LULD_UP: LevelOdds = strong("bounce", rj(70.8, 39.1, 28.7, 3482), None);
const LULD_DOWN: LevelOdds = strong("bounce", None, rj(69.7, 39.8, 26.6, 3117));
const HVN: LevelOdds = strong(
    "wall",
    bh(3.8, 32.5, -9.0, 125_234),
    bh(4.7, 31.9, -8.2, 101_634),
);
const POC: LevelOdds = strong(
    "wall",
    bh(15.4, 32.1, -5.4, 190_631),
    bh(16.6, 31.6, -3.6, 171_069),
);
const PREV_CLOSE: LevelOdds = weak(rj(33.7, 44.3, -4.9, 55_211), rj(34.9, 45.2, -7.2, 57_963));
const PM_LOW: LevelOdds = weak(rj(36.9, 39.5, 0.1, 40_162), rj(36.1, 42.5, -3.4, 47_137));
const PM_HIGH: LevelOdds = weak(bh(37.1, 34.4, 0.6, 40_387), None);
// No (open, side, outcome) had an edge on train, so the open never reached the holdout.
const OPEN: LevelOdds = weak(None, None);
const OR1: (LevelOdds, LevelOdds) = (
    weak(rj(38.9, 41.0, 1.1, 52_279), None),
    weak(None, rj(39.6, 43.1, -0.8, 55_123)),
);
const OR5: (LevelOdds, LevelOdds) = (
    weak(rj(36.8, 40.4, -0.4, 51_423), bh(31.1, 32.3, -2.5, 45_780)),
    weak(bh(31.8, 34.0, -5.5, 48_223), rj(37.6, 42.6, -1.4, 56_091)),
);
// The research also measured 15-minute ranges; no chart timeframe draws one.

/// The whole table a frame carries (`odds` in `chart.levels`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OddsWire {
    /// Sealed trading days the figures were measured on.
    days: u32,
    from: &'static str,
    to: &'static str,
    /// By the chart's line id: `pmHigh`, `pmLow`, `open`, `prevClose`, `orHigh`, `orLow` (the
    /// chart's opening range, only on the timeframes the research measured that a chart has: 1 and
    /// 5 minutes),
    /// `luldUp`, `luldDown`, `hvn`, `poc`.
    levels: BTreeMap<&'static str, LevelOdds>,
}

fn odds_wire(tf: Timeframe) -> OddsWire {
    let mut levels = BTreeMap::from([
        ("pmHigh", PM_HIGH),
        ("pmLow", PM_LOW),
        ("open", OPEN),
        ("prevClose", PREV_CLOSE),
        ("luldUp", LULD_UP),
        ("luldDown", LULD_DOWN),
        ("hvn", HVN),
        ("poc", POC),
    ]);
    let or = match tf {
        Timeframe::M1 => Some(OR1),
        Timeframe::M5 => Some(OR5),
        _ => None,
    };
    if let Some((h, l)) = or {
        levels.insert("orHigh", h);
        levels.insert("orLow", l);
    }
    OddsWire {
        days: 118,
        from: "2025-10-01",
        to: "2026-03-20",
        levels,
    }
}

/// The `odds` JSON for a chart of `tf`, serialized once per timeframe.
pub fn odds_json(tf: Timeframe) -> &'static str {
    static CACHE: OnceLock<std::sync::Mutex<BTreeMap<String, &'static str>>> = OnceLock::new();
    let key = format!("{tf:?}");
    let mut m = CACHE
        .get_or_init(Default::default)
        .lock()
        .expect("odds cache");
    if let Some(s) = m.get(&key) {
        return s;
    }
    let s: &'static str = Box::leak(
        serde_json::to_string(&odds_wire(tf))
            .expect("odds serialize")
            .into_boxed_str(),
    );
    m.insert(key, s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_events::Price;

    fn day(first: f64, rows: &[(f64, u64)]) -> DayVolume {
        DayVolume {
            first: Price::from_micros((first * 1e6).round() as i64),
            rows: rows
                .iter()
                .map(|&(p, v)| (Price::from_micros((p * 1e6).round() as i64), v))
                .collect(),
        }
    }

    #[test]
    fn a_heavy_band_is_a_wall_and_its_peak_the_poc() {
        // $1.00 first print -> 1 tick bins ($0.01).
        let mut rows = vec![(1.00, 100), (1.01, 100), (1.02, 5000), (1.03, 4000)];
        for i in 4..30 {
            rows.push((1.0 + i as f64 * 0.01, 100));
        }
        let w = walls(&day(1.0, &rows));
        let hvn: Vec<_> = w.iter().filter(|x| x.kind == "hvn").collect();
        assert_eq!(hvn.len(), 1, "{w:?}");
        assert!(hvn[0].lo <= 1.02 + 1e-9 && hvn[0].hi >= 1.04 - 1e-9);
        let poc = w.iter().find(|x| x.kind == "poc").unwrap();
        assert!(
            (poc.lo - 1.02).abs() < 1e-9 && (poc.hi - 1.03).abs() < 1e-9,
            "{poc:?}"
        );
    }

    #[test]
    fn the_bin_width_comes_from_the_first_print() {
        // $2.01 first -> 3 ticks: 2.01 and 2.03 share a bin [2.01, 2.04).
        let w = walls(&day(2.01, &[(2.01, 10), (2.03, 10), (2.05, 1)]));
        let poc = w.iter().find(|x| x.kind == "poc").unwrap();
        assert!((poc.hi - poc.lo - 0.03).abs() < 1e-9, "{poc:?}");
    }

    #[test]
    fn the_odds_follow_the_research_and_its_timeframes() {
        let v: serde_json::Value = serde_json::from_str(odds_json(Timeframe::M5)).unwrap();
        assert_eq!(v["days"], 118);
        let l = &v["levels"];
        assert_eq!(l["luldUp"]["grade"], "strong");
        assert_eq!(l["luldUp"]["fromBelow"]["outcome"], "reject");
        assert!((l["luldUp"]["fromBelow"]["sameKind"].as_f64().unwrap() - 42.1).abs() < 1e-9);
        assert!(l["luldUp"]["fromAbove"].is_null());
        assert_eq!(l["hvn"]["glyph"], "wall");
        assert_eq!(l["prevClose"]["grade"], "weak");
        assert!(l["orHigh"].is_object());
        assert!(l.get("hod").is_none(), "never measured: no entry");
        let v: serde_json::Value = serde_json::from_str(odds_json(Timeframe::S30)).unwrap();
        assert!(
            v["levels"].get("orHigh").is_none(),
            "30-second ranges were not measured"
        );
    }
}
