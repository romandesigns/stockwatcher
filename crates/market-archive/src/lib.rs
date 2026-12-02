//! # market-archive
//!
//! The on-disk archive of normalized [`market_events::VersionedEvent`]s, one file per
//! (trading day, symbol), plus one manifest per day. Replay ([`market-replay`]) streams these files;
//! the importer, the fixture tool and the live market's recorder ([`live`]) write them. A day has
//! up to two versions, and every reader picks one the same way ([`Archive::day_data`]): the
//! nightly import (final) when it has completed the day, else the live recording (provisional,
//! in the day's `live/` directory).
//!
//! # Layout
//!
//! ```text
//! $ARCHIVE_ROOT/
//!   assets.json            # optional: symbol → {name, exchange} (crate::assets)
//!   daily-closes.json      # optional: date → symbol → official close (crate::closes)
//!   daily-bars/            # optional: provider daily bars, raw per date + split snapshots
//!                          #   (crate::daily_bars; evidence for stock-context: crate::baseline)
//!   evidence/              # append-only float/news records (crate::evidence), never pruned
//!   2026-10-15/
//!     manifest.json        # symbols, counts, first/last ts, sources, bytes, sha256 per file
//!     SMPL.swa             # one file per symbol (finalized)
//!     FXLO.swa.partial     # a writer that has not finalized (never read by replay)
//!     live/                # the live recording of the day (crate::live): manifest.json with
//!                          #   "live": {"sealed"}, quotes.json, SMPL.swa (a frame per flush)
//!   live-original/
//!     2026-10-14/          # a recording the import replaced, preserved unchanged (crate::original)
//!   coverage/
//!     2026-10-15.jsonl     # was the live market collecting? append-only (crate::coverage)
//! ```
//!
//! The day is the **trading date** of the events' sessions (`market_events::session`), so the
//! overnight session that starts at 20:00 ET the evening before belongs to the next day's file.
//!
//! # File format, version 1 (`.swa`)
//!
//! ```text
//! offset  size  field
//! 0       8     magic  b"SWARCHV\0"
//! 8       2     format version, u16 little-endian (= 1)
//! 10      2     event contract version, u16 LE (= market_events::CONTRACT_VERSION)
//! 12      4     header length H, u32 LE (≤ 64 KiB)
//! 16      H     header: UTF-8 JSON {"symbol","day","created_by"}
//! 16+H    …     ONE zstd frame whose decompressed content is a sequence of records:
//!                 u32 LE length N (1 ≤ N ≤ 1 MiB) followed by N bytes of UTF-8 JSON, one
//!                 `VersionedEvent` ({"v":1,"type":"trade",...}) per record
//! ```
//!
//! Records are in **arrival order** (the order the writer received them), never re-sorted: a live
//! recording keeps late and out-of-order prints exactly where they arrived, which is what replay
//! needs to reproduce the engine's late/out-of-order decisions. A file imported from a provider's
//! historical REST API (sorted by time) is simply a file whose arrival order equals time order.
//!
//! Why JSON records inside zstd rather than a bespoke binary encoding: the contract's persisted
//! form is already the versioned JSON (`"v":1`, readers refuse other versions), so the archive
//! adds no second serialization to keep in step; zstd removes most of JSON's redundancy (a fixture
//! day compresses ~10×); and `swarchive inspect` can show a record as-is. The length prefix gives
//! exact framing and lets the reader refuse a corrupt length before allocating. Decoding cost is
//! irrelevant next to replay pacing; if it ever matters, bump the format version.
//!
//! # Integrity and safety
//!
//! - A writer writes `<SYMBOL>.swa.partial` and on [`SymbolWriter::finalize`] finishes the zstd
//!   frame, fsyncs, and renames it to `<SYMBOL>.swa` (atomic on the same volume); then the manifest
//!   is rewritten atomically (temp file + rename). A crash leaves at most a `.partial` file and the
//!   previous manifest.
//! - The SHA-256 of every finalized file is computed while writing and stored in the manifest;
//!   [`Archive::verify`] recomputes it and decodes every record.
//! - fsync policy ([`FsyncPolicy`]): on finalize only (default), every N records, or never (tests).
//! - Free-space floor: a writer refuses to open, and refuses further writes, when the volume's
//!   available space is below [`ArchiveConfig::min_free_bytes`] (`ArchiveError::InsufficientSpace`).
//! - Retention: [`Archive::prune`] deletes day directories older than
//!   [`ArchiveConfig::retention_days`] (0 = keep forever, the default). The rolling 21-trading-day
//!   window on the VPS is not this: `swimport maintain` (market-providers) owns it, because it
//!   must ask the server which day is being replayed before deleting anything.
//! - A day being filled by a background import carries an `.importing` marker and is left out of
//!   [`Archive::ready_days`]; [`Archive::remove_day`] renames a day out of every listing before
//!   deleting it (see `lifecycle`).
//!
//! Memory: the writer holds one zstd encoder; the reader one decoder and one record buffer
//! (≤ 1 MiB). Neither ever holds a day in memory.
//!
//! [`market-replay`]: ../market_replay/index.html

pub mod admissions;
pub mod assets;
pub mod bars;
pub mod baseline;
pub mod closes;
pub mod config;
pub mod corporate_actions;
pub mod coverage;
pub mod daily_bars;
pub mod evidence;
pub mod evidence_load;
pub mod fixture;
pub mod format;
pub mod intraday;
pub mod live;
pub mod manifest;
pub mod original;
pub mod reader;
pub mod retention;
pub mod space;
pub mod warmup;
pub mod writer;

mod archive;
mod error;
mod lifecycle;

pub use archive::{Archive, VerifyReport, VerifySymbol};
pub use assets::{ASSETS_FILE, AssetMap, AssetMeta};
pub use bars::{Bar, BarDataset, BarEntry};
pub use closes::{
    CloseRef, DAILY_CLOSES_FILE, DailyCloses, PrevCloses, SplitFact, merge_daily_closes,
    splits_from_ledger,
};
pub use config::ArchiveConfig;
pub use corporate_actions::{
    ACTIONS_SCHEMA, ActionKind, ActionLedger, ActionRetrieval, CORPORATE_ACTIONS_DIR, ChunkOutcome,
    CorporateAction, CoveragePolicy, LateAction, LedgerEntry,
};
pub use coverage::{
    COVERAGE_DIR, COVERAGE_SCHEMA, Collection, CoverageBasis, CoverageEvent, CoverageGap,
    CoverageLog, CoverageRecord, CoverageReport, DropStage, GapReason, LinkStatus, Subscription,
};
pub use daily_bars::{
    Adjustment, BarFetch, DAILY_BARS_DIR, DailyBar, RawDayBars, RawMergeReport, SplitSnapshot,
    merge_raw_day,
};
pub use error::ArchiveError;
pub use evidence::{
    CoverageScope, DATED_BY_ACCEPTANCE, DATED_BY_DAILY_INDEX, EVIDENCE_DIR, EvidenceTail,
    FilingRecord, FloatRecord, NewsCoverageRecord, NewsVersionRecord, SourceNewsRecord, TailRead,
    sha256_hex,
};
pub use evidence_load::LoadedEvidence;
pub use intraday::{
    Assembled, Basis, CURVE_RULES_VERSION, CurveCoverage, CurveFidelity, CurveSource,
    CurveUnusable, INCOMPARABLE_BASIS, INTRADAY_DIR, IntradayCurveRecord, MinuteVolumeSeries,
    derive_curve, intraday_baseline,
};
pub use lifecycle::{IMPORTING_MARKER, REMOVING_PREFIX};
pub use live::{DayData, LIVE_DIR, LiveQuote, LiveSessionQuote, LiveWriter};
pub use manifest::{DayManifest, ImportProvenance, LiveDay, SymbolEntry};
pub use original::ORIGINALS_DIR;
pub use reader::SymbolReader;
pub use retention::{OriginalPolicy, Pin, RetentionState, RetentionStatus};
pub use warmup::WarmupRequest;
pub use writer::{FsyncPolicy, SymbolWriter};

/// Symbols allowed in file names: `A-Z`, `0-9`, `.` and `-`, 1–16 characters (e.g. `BRK.B`).
pub fn valid_symbol(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 16
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}
