//! Yesterday's high for the charts' PDH line (owner, 2026-12-26: "it should mark all the levels").
//!
//! The candles cannot give it: a chart holds one trading date. The archive's raw daily bars do
//! (`$ARCHIVE_ROOT/daily-bars/raw/<date>.json`, regular-hours highs, written nightly), so one
//! date's file is read once into a symbol → high table (~13k entries), live and in a replay alike.
//!
//! - **Only the trading day just before the chart's**, by the NYSE calendar. When that file is not
//!   there yet the level is absent and asked for again every [`RETRY`]: the high of an older day
//!   drawn as yesterday's would be wrong without looking wrong.
//! - **On the chart day's share basis**: a split effective after that day and by the chart's day
//!   is applied, as the previous close beside it does.
//! - Read on its own thread, never under the core lock: [`PrevHighs::get`] is a map lookup. The
//!   market's 1 Hz tick asks for the days its charts need (`Market::flush_chart_zones`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use market_archive::Archive;
use market_events::session::previous_trading_day;

/// How long a day whose file was missing waits before it is read again.
pub const RETRY: Duration = Duration::from_secs(60);
/// Chart days kept: live's, the replay's, and the ones they just left.
const KEEP: usize = 4;

type Highs = HashMap<String, f64>;

#[derive(Debug, Default)]
struct State {
    /// By chart day, oldest read first.
    days: Vec<(NaiveDate, Highs)>,
    asked: HashMap<NaiveDate, Instant>,
}

#[derive(Debug)]
pub struct PrevHighs {
    archive: Archive,
    state: Mutex<State>,
}

static STORES: LazyLock<Mutex<HashMap<PathBuf, Arc<PrevHighs>>>> = LazyLock::new(Mutex::default);

/// The table of `archive`, shared by every market of the process reading it.
pub fn store(archive: &Archive) -> Arc<PrevHighs> {
    STORES
        .lock()
        .expect("previous highs")
        .entry(archive.root().to_path_buf())
        .or_insert_with(|| Arc::new(PrevHighs::new(archive.clone())))
        .clone()
}

impl PrevHighs {
    pub fn new(archive: Archive) -> Self {
        PrevHighs {
            archive,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("previous highs")
    }

    /// The high of the trading day before `day`, when its table is in memory.
    pub fn get(&self, symbol: &str, day: NaiveDate) -> Option<f64> {
        let s = self.state();
        let (_, t) = s.days.iter().find(|(d, _)| *d == day)?;
        t.get(symbol).copied()
    }

    /// Whether `day`'s table is in memory.
    pub fn has(&self, day: NaiveDate) -> bool {
        self.state().days.iter().any(|(d, _)| *d == day)
    }

    /// Whether the caller should [`PrevHighs::load`] `day` now: not in memory, and not asked for
    /// within [`RETRY`]. Says yes to one caller.
    pub fn claim(&self, day: NaiveDate, now: Instant) -> bool {
        let mut s = self.state();
        let due = s
            .asked
            .get(&day)
            .is_none_or(|t| now.duration_since(*t) >= RETRY);
        if !due || s.days.iter().any(|(d, _)| *d == day) {
            return false;
        }
        s.asked.insert(day, now);
        true
    }

    /// Reads the day before `day`. Blocking. True when the table is now in memory.
    pub fn load(&self, day: NaiveDate) -> bool {
        let prev = previous_trading_day(day);
        let bars = match self.archive.read_raw_bars(prev) {
            Ok(Some(b)) => b,
            Ok(None) => return false,
            Err(e) => {
                tracing::warn!(%prev, error = %e, "previous day's highs unreadable");
                return false;
            }
        };
        let mut highs: Highs = bars
            .bars
            .iter()
            .filter_map(|(s, b)| Some((s.clone(), b.h.filter(|h| h.is_finite() && *h > 0.0)?)))
            .collect();
        match self.archive.read_action_ledger() {
            Ok(l) => {
                let mut splits = market_archive::splits_from_ledger(&l);
                splits.retain(|s| prev < s.effective && s.effective <= day);
                splits.sort_by(|a, b| (&a.symbol, a.effective).cmp(&(&b.symbol, b.effective)));
                splits.dedup_by(|a, b| a.symbol == b.symbol && a.effective == b.effective);
                for s in splits {
                    if let Some(h) = highs.get_mut(&s.symbol) {
                        *h = (*h * s.factor * 1e4).round() / 1e4;
                    }
                }
            }
            Err(e) => {
                // A split day's high on the wrong basis would be off by the split's factor.
                tracing::warn!(error = %e, "previous day's highs: splits unreadable");
                return false;
            }
        }
        let mut s = self.state();
        s.days.retain(|(d, _)| *d != day);
        s.days.push((day, highs));
        if s.days.len() > KEEP {
            s.days.remove(0);
        }
        s.asked.remove(&day);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn raw(date: &str, h: f64) -> market_archive::RawDayBars {
        serde_json::from_value(serde_json::json!({
            "schema": 1, "date": date, "adjustment": "raw", "no_bar": [], "fetches": [],
            "bars": { "SMPL": { "o": 2.0, "h": h, "l": 1.5, "c": 2.5, "v": 100 } }
        }))
        .unwrap()
    }

    #[test]
    fn only_the_trading_day_before_counts_and_a_missing_one_is_asked_again_later() {
        let dir = tempfile::tempdir().unwrap();
        let a = Archive::new(market_archive::ArchiveConfig {
            root: dir.path().to_path_buf(),
            ..market_archive::ArchiveConfig::default()
        });
        // Thursday's file only; Friday's is what Monday needs.
        a.write_raw_bars(&raw("2026-12-17", 9.0)).unwrap();
        let p = PrevHighs::new(a.clone());
        let (mon, t) = (d("2026-12-21"), Instant::now());
        assert!(p.claim(mon, t));
        assert!(!p.load(mon));
        assert_eq!(p.get("SMPL", mon), None, "never an older day's high");
        assert!(!p.claim(mon, t + RETRY / 2));
        a.write_raw_bars(&raw("2026-12-18", 3.1)).unwrap();
        assert!(p.claim(mon, t + RETRY));
        assert!(p.load(mon));
        assert_eq!(p.get("SMPL", mon), Some(3.1));
        assert_eq!(p.get("SMPL", d("2026-12-22")), None);
        assert!(!p.claim(mon, t + 3 * RETRY), "in memory");
    }
}
