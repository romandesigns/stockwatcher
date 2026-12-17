//! The HOD rows one person picked (`hod.filter.v1`). Every client subscribed to the scanner was
//! sent every row and dropped the ones outside its synced `hodFilter` categories on each render.
//! A connection that subscribes with `filtered: true` now gets only its own rows; any other keeps
//! the whole list, so an older phone and the scanner's own ledger see what they always did.
//!
//! The rule is packages/shared `hod.ts` `parseHodFilter` + `filterHodRows`: a row is kept when at
//! least one of its categories is picked. Its `cats` go out whole and the client still draws only
//! the picked tags. A filtered frame with no rows is still sent, because the client follows the
//! `prev_gen` -> `gen` chain, and `total` (how many rows there are unfiltered) keeps the panel up
//! when the filter leaves nothing: its category menu is how that is undone.

use std::collections::BTreeSet;

use serde_json::Value;

/// The welcome feature: `hod.subscribe` takes `filtered`.
pub const FEATURE: &str = "hod.filter.v1";
/// The synced settings entry of the picked categories (`{on: [id...]}`).
pub const NS: &str = "hodFilter";

/// The picked category ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter(BTreeSet<String>);

impl Filter {
    /// From the settings entry and the policy a `hod.snapshot` carries: the stored list without
    /// ids the policy does not have, else (none stored, or not a list) the policy's defaults.
    pub fn new(setting: Option<&Value>, snapshot: &Value) -> Self {
        let cats = snapshot["policy"]["categories"].as_array();
        let cats = || cats.into_iter().flatten();
        let id = |c: &Value| c["id"].as_str().map(str::to_owned);
        let Some(on) = setting.and_then(|v| v.get("on")?.as_array()) else {
            return Filter(
                cats()
                    .filter(|c| c["default_on"] == true)
                    .filter_map(id)
                    .collect(),
            );
        };
        let known: BTreeSet<String> = cats().filter_map(id).collect();
        Filter(
            on.iter()
                .filter_map(|v| v.as_str())
                .filter(|s| known.contains(*s))
                .map(str::to_owned)
                .collect(),
        )
    }

    /// `frame` (a `hod.snapshot` or `hod.update`) with only the picked rows.
    pub fn apply(&self, frame: &mut Value) {
        if let Some(rows) = frame.get_mut("rows").and_then(Value::as_array_mut) {
            rows.retain(|r| {
                r["cats"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|c| c.as_str().is_some_and(|c| self.0.contains(c)))
            });
        }
    }
}

/// One connection's filtered view: what it picked and where its list stands.
#[derive(Debug)]
pub struct View {
    filter: Filter,
    /// `date` and `gen` of the last frame sent: an update the snapshot already held is not sent
    /// again (the client would take it for a gap and ask for another snapshot).
    at: (Value, u64),
}

impl View {
    /// The view for the setting as stored now, and the snapshot that starts it.
    pub fn start(setting: Option<&Value>, snapshot: &str) -> Option<(Self, String)> {
        let mut v: Value = serde_json::from_str(snapshot).ok()?;
        let filter = Filter::new(setting, &v);
        filter.apply(&mut v);
        let at = Self::place(&v);
        Some((View { filter, at }, v.to_string()))
    }

    /// An update as this connection gets it, or `None` when its snapshot already holds it.
    pub fn update(&mut self, frame: &str) -> Option<String> {
        let mut v: Value = serde_json::from_str(frame).ok()?;
        let at = Self::place(&v);
        if at.0 == self.at.0 && at.1 <= self.at.1 {
            return None;
        }
        self.filter.apply(&mut v);
        self.at = at;
        Some(v.to_string())
    }

    fn place(v: &Value) -> (Value, u64) {
        (v["date"].clone(), v["gen"].as_u64().unwrap_or(0))
    }

    /// Whether `setting` picks something else than this view shows.
    pub fn differs(&self, setting: Option<&Value>, snapshot: &str) -> bool {
        serde_json::from_str(snapshot).is_ok_and(|v| Filter::new(setting, &v) != self.filter)
    }
}

/// Whether a settings broadcast is a change of [`NS`].
pub fn is_change(frame: &str) -> bool {
    serde_json::from_str::<Value>(frame)
        .is_ok_and(|v| v["type"] == "settings.changed" && v["ns"] == NS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(kind: &str, generation: u64, rows: Value) -> Value {
        json!({
            "type": kind, "date": "2026-12-15", "gen": generation, "total": 9, "rows": rows,
            "policy": {"categories": [
                {"id": "lf_hrv", "default_on": true},
                {"id": "sq_5_5", "default_on": false},
            ]},
        })
    }

    fn ids(text: &str) -> Vec<u64> {
        let v: Value = serde_json::from_str(text).unwrap();
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_u64().unwrap())
            .collect()
    }

    fn rows() -> Value {
        json!([
            {"id": 3, "cats": ["sq_5_5"]},
            {"id": 2, "cats": ["lf_hrv", "sq_5_5"]},
            {"id": 1, "cats": []},
        ])
    }

    #[test]
    fn the_setting_is_read_as_the_clients_read_it() {
        let snap = frame("hod.snapshot", 1, json!([]));
        let of = |v: Value| {
            Filter::new(Some(&v), &snap)
                .0
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(Filter::new(None, &snap), Filter(["lf_hrv".into()].into()));
        // Not a list: the defaults. A list is taken as stored, unknown ids and junk left out.
        for junk in [json!(null), json!([]), json!({"on": "x"}), json!({})] {
            assert_eq!(of(junk), ["lf_hrv"]);
        }
        assert_eq!(of(json!({"on": ["sq_5_5", "gone", 7]})), ["sq_5_5"]);
        assert!(of(json!({"on": []})).is_empty());
    }

    #[test]
    fn a_view_keeps_the_picked_rows_and_the_chain() {
        let on = json!({"on": ["lf_hrv"]});
        let snap = frame("hod.snapshot", 5, rows()).to_string();
        let (mut view, text) = View::start(Some(&on), &snap).unwrap();
        assert_eq!(ids(&text), [2]);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["total"], 9, "the whole count stays");
        assert_eq!(v["rows"][0]["cats"], json!(["lf_hrv", "sq_5_5"]), "whole");
        // Already in the snapshot: not sent. New but nothing picked: sent, empty.
        let up = |g: u64, r: Value| frame("hod.update", g, r).to_string();
        assert!(view.update(&up(5, rows())).is_none());
        assert!(
            ids(&view
                .update(&up(6, json!([{"id": 4, "cats": ["sq_5_5"]}])))
                .unwrap())
            .is_empty()
        );
        assert_eq!(
            ids(&view
                .update(&up(7, json!([{"id": 5, "cats": ["lf_hrv"]}])))
                .unwrap()),
            [5]
        );
        // A new day starts its own count.
        let mut next = frame("hod.update", 1, json!([]));
        next["date"] = json!("2026-12-16");
        assert!(view.update(&next.to_string()).is_some());
        assert!(!view.differs(Some(&on), &snap));
        assert!(view.differs(Some(&json!({"on": []})), &snap));
    }

    #[test]
    fn only_its_own_setting_is_a_change() {
        let f = |t: &str, ns: &str| json!({"type": t, "ns": ns}).to_string();
        assert!(is_change(&f("settings.changed", "hodFilter")));
        assert!(!is_change(&f("settings.changed", "detectors")));
        assert!(!is_change(&f("settings.rejected", "hodFilter")));
    }
}
