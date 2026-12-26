//! The per-day `manifest.json`.

use crate::bars::BarEntry;
use market_events::Source;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Where an imported (non-fixture, non-live-recorded) file came from, so a re-run of the same
/// import can be recognized and an incomplete one is never mistaken for a full session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProvenance {
    /// e.g. `"alpaca"`.
    pub provider: String,
    /// e.g. `"trades"`.
    pub dataset: String,
    /// Endpoint path without credentials, e.g. `/v2/stocks/ABC/trades`.
    pub endpoint: String,
    /// e.g. `"sip"`.
    pub feed: String,
    /// The requested range, RFC 3339 UTC, `[start, end]` as sent to the provider.
    pub start: String,
    pub end: String,
    /// UTC RFC 3339 time the import finished.
    pub imported_at: String,
    /// Pages fetched (each one response).
    pub pages: u64,
    /// True only when every page was fetched and the provider returned no further page token.
    pub complete: bool,
    /// Counts of the provider's raw per-print update markers (Alpaca `u`), e.g. `{"canceled": 2}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub updates: BTreeMap<String, u64>,
    /// Prints whose time went backwards against the previous one (expected 0 with `sort=asc`).
    #[serde(default)]
    pub out_of_order: u64,
}

impl ImportProvenance {
    /// Same provider, dataset, endpoint, feed and range: a re-run of the same import.
    pub fn same_request(&self, other: &ImportProvenance) -> bool {
        self.provider == other.provider
            && self.dataset == other.dataset
            && self.endpoint == other.endpoint
            && self.feed == other.feed
            && self.start == other.start
            && self.end == other.end
    }
}

pub const MANIFEST_FORMAT: &str = "stockwatcher-archive";

/// One finalized symbol file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolEntry {
    pub symbol: String,
    /// File name inside the day directory, e.g. `"SMPL.swa"`.
    pub file: String,
    /// Every source seen in the file (a fixture file has exactly `["fixture"]`).
    pub sources: Vec<Source>,
    pub events: u64,
    pub trades: u64,
    pub quotes: u64,
    pub corrections: u64,
    pub cancels: u64,
    pub statuses: u64,
    /// Smallest / largest `event_ts` in the file (UTC ns); `None` for an empty file.
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub bytes: u64,
    /// Lowercase hex SHA-256 of the whole file.
    pub sha256: String,
    /// Set for files written by a provider import (absent for fixtures and live recordings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportProvenance>,
}

impl SymbolEntry {
    pub fn is_fixture(&self) -> bool {
        !self.sources.is_empty() && self.sources.iter().all(|s| *s == Source::Fixture)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayManifest {
    /// Always [`MANIFEST_FORMAT`].
    pub format: String,
    pub format_version: u16,
    pub contract_version: u16,
    /// Trading date, `YYYY-MM-DD`.
    pub day: String,
    /// Union of every symbol's sources.
    pub sources: Vec<Source>,
    /// True when every file is fixture data. Fixture data is **never market evidence**.
    pub fixture: bool,
    /// Keyed by symbol, so the JSON is stably ordered.
    pub symbols: BTreeMap<String, SymbolEntry>,
    /// Provider bar datasets (never events), keyed `provider/granularity/SYMBOL`; see `bars`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bars: BTreeMap<String, BarEntry>,
    /// Present only on a live recording's manifest (`<day>/live/manifest.json`, `crate::live`):
    /// the day is **provisional**, recorded from the live stream as it arrived, and is replaced
    /// by the nightly import. Absent on an imported (final) or fixture day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveDay>,
}

/// What a live recording's manifest says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveDay {
    /// The recorder has moved on to a later day and every file was checked to end on a whole
    /// frame and recounted: nothing is appended any more, so replay may open it. Until then the
    /// per-symbol counts and `bytes` are checkpoints (at most a few seconds behind the files).
    pub sealed: bool,
}

impl DayManifest {
    /// Symbols whose file is a second copy of another symbol's day, left by a ticker change.
    ///
    /// Alpaca serves a renamed stock's whole history under both tickers, and the nightly import
    /// later fetches earlier days again under the new one (its charts need them), so a day can
    /// hold the same tape twice: on 2026-12-14, XPON and ENGY (renamed 2026-12-22). A
    /// whole-market replay must read it once, or the stock is on every board twice.
    ///
    /// Two files are the same tape when their event counts per kind and their first and last
    /// exchange timestamps (nanoseconds) all agree. One- and two-print files are left alone:
    /// too little to tell a copy from a coincidence. The copy kept is the first one imported, the
    /// ticker the stock traded under that day; the files themselves are never touched.
    pub fn renamed_copies(&self) -> BTreeSet<String> {
        let mut tapes: BTreeMap<_, Vec<&SymbolEntry>> = BTreeMap::new();
        for e in self.symbols.values() {
            if let (Some(first), Some(last)) = (e.first_ts, e.last_ts)
                && e.trades > 2
                && !e.is_fixture()
            {
                let key = (
                    (first, last),
                    (e.events, e.trades, e.quotes),
                    (e.corrections, e.cancels, e.statuses),
                );
                tapes.entry(key).or_default().push(e);
            }
        }
        let mut copies = BTreeSet::new();
        for mut same in tapes.into_values().filter(|v| v.len() > 1) {
            // RFC 3339 UTC strings of one writer: text order is time order.
            same.sort_by_key(|e| {
                (
                    e.import.as_ref().map(|i| i.imported_at.clone()),
                    e.symbol.clone(),
                )
            });
            copies.extend(same[1..].iter().map(|e| e.symbol.clone()));
        }
        copies
    }

    pub fn new(day: &str) -> Self {
        DayManifest {
            format: MANIFEST_FORMAT.to_string(),
            format_version: crate::format::FORMAT_VERSION,
            contract_version: market_events::CONTRACT_VERSION,
            day: day.to_string(),
            sources: Vec::new(),
            fixture: false,
            symbols: BTreeMap::new(),
            bars: BTreeMap::new(),
            live: None,
        }
    }

    /// Inserts or replaces a symbol and recomputes the day-level fields.
    pub fn upsert(&mut self, entry: SymbolEntry) {
        self.symbols.insert(entry.symbol.clone(), entry);
        self.recompute();
    }

    /// Recomputes the day-level fields from the symbols (after inserting many at once).
    pub fn recompute(&mut self) {
        let mut sources: Vec<Source> = self
            .symbols
            .values()
            .flat_map(|e| e.sources.iter().copied())
            .collect();
        sources.sort();
        sources.dedup();
        self.sources = sources;
        self.fixture = !self.symbols.is_empty() && self.symbols.values().all(|e| e.is_fixture());
    }

    pub fn total_events(&self) -> u64 {
        self.symbols.values().map(|e| e.events).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(symbol: &str, first: i64, trades: u64, imported_at: &str) -> SymbolEntry {
        SymbolEntry {
            symbol: symbol.into(),
            sources: vec![Source::AlpacaSip],
            events: trades,
            trades,
            first_ts: Some(first),
            last_ts: Some(first + 1_000),
            import: Some(ImportProvenance {
                imported_at: imported_at.into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_renamed_stocks_day_counts_once_under_the_ticker_it_had() {
        let mut m = DayManifest::new("2026-12-14");
        for e in [
            entry("ENGY", 5, 900, "2026-12-24T03:00:00Z"),
            entry("XPON", 5, 900, "2026-12-15T03:00:00Z"),
            // Same first and last print, another tape.
            entry("MSAI", 5, 901, "2026-12-15T03:00:00Z"),
            // Two prints are too few to tell a copy from a coincidence.
            entry("AAA", 7, 2, "2026-12-15T03:00:00Z"),
            entry("BBB", 7, 2, "2026-12-15T03:00:00Z"),
        ] {
            m.symbols.insert(e.symbol.clone(), e);
        }
        assert_eq!(m.renamed_copies(), BTreeSet::from(["ENGY".to_string()]));
    }
}
