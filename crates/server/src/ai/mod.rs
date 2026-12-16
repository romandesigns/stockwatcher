//! The StockWatcher AI panel and its self-updating loop (owner decisions 2026-12-10 and
//! 2026-12-16; plan `C:/wavystack/outputs/stockwatcher-ai-panel/00-PLAN.md`, brief
//! `P2-P3-BRIEF.md`).
//!
//! The "AI" is b-good-2 (`crate::bgood`), the XGBoost model that scores every stock at every
//! minute end and picks at most 30 a day. This module adds, without changing a single decision
//! b-good makes:
//!
//! - [`registry`]: the b-good-2 model is hot-swappable (no restart), verified by checksum, applied
//!   only outside the sessions; the frozen finalist is the default;
//! - [`outcome`]: each candidate's 30-minute outcome by trade prices, tracked live;
//! - [`rows`]: every screened candidate's live features and outcome, logged for training;
//! - [`panel`]: the `ai.panel` frame (top picks, reasons, sparklines, track record, model line),
//!   pushed over the WebSocket to `ai.subscribe`d live connections (`ai.panel.v1`);
//! - [`gbdt`] and [`nightly`]: the nightly retrain, test and silent promotion/rollback, run by
//!   the `swai` binary (`ai-loop` compose service), never inside the server.
//!
//! On-disk layout, all under `<archive>/ai/` (so the nightly archive backup to the Pi carries it):
//! `rows/<date>.rows[.zst]`, `picks/<date>.json`, `models/b-good-2/{active.json, <ver>.xgb.txt,
//! <ver>.json, <ver>.report.md}`, `loop/{status.json, history.jsonl, reports/<date>.md}`.
//!
//! The panel is labelled beta and framed as attention and ranking, never as a profit signal:
//! the research showed ranking cuts losses but did not create net profit after spreads.

pub mod gbdt;
pub mod nightly;
pub mod outcome;
pub mod panel;
pub mod registry;
pub mod rows;
