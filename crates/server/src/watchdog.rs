//! The ingest watchdog (`INGEST_WATCHDOG_SECS`, default 30; 0 turns it off): the live market's
//! ingest must never stop silently again.
//!
//! On 2026-12-08 (`INGEST_LANES=1`) a lock cycle between a reader and the context lane
//! (`Market::refresh_detection`, see its comment) left the core lock held at ~09:55:32Z. The
//! ingest stopped there; nothing logged it. The alpaca client's event channels filled by
//! 10:31Z (one "consumer is lagging" line), each tokio task that touched the core parked a
//! worker on its lock, and only at ~11:55Z, with every worker parked, did `/api/health` stop
//! answering. Two hours of no live data with a green health check.
//!
//! So the ingest stamps each item it applies ([`IngestWatch::begin`] / [`IngestWatch::end`]: two
//! atomic stores), and a plain OS thread (not a tokio task: the workers may be the thing that
//! is stuck) looks once a second. An item in apply for longer than the limit, or a lanes hold
//! waiting that long for the lanes to park, is a stall:
//!
//! - logged at ERROR at once, with what the ingest is on, the core lock's state, the lanes'
//!   progress and the hold now waiting (where its caller took the core, on which thread), then
//!   again every minute while it lasts, and once more when it clears;
//! - reported by `/api/health` as `status: "stalled"` with HTTP 503 (read from atomics and a
//!   leaf lock, never the core's), so the container healthcheck fails within one interval
//!   instead of when the last tokio worker is gone.
//!
//! An idle ingest (no feed items: a quiet night) is not a stall: only an item that started and
//! has not finished counts. A legitimately slow item (the open's backlog behind a hold) stays
//! well under the limit: holds wait at most for the lanes' backlog.

use std::sync::atomic::{AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::market::Inner;

/// Default stall limit (`INGEST_WATCHDOG_SECS`).
pub const DEFAULT_SECS: u64 = 30;

/// How often a stall that lasts is logged again.
const REPEAT: Duration = Duration::from_secs(60);

fn mono_ns() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // +1: zero means "not in an item".
    START.get_or_init(Instant::now).elapsed().as_nanos() as i64 + 1
}

/// What kind of feed item the ingest is applying (the stall report names it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ItemKind {
    Trade = 1,
    Quote,
    OtherEvent,
    Advance,
    Clock,
    Other,
}

impl ItemKind {
    fn name(v: u8) -> &'static str {
        match v {
            1 => "trade",
            2 => "quote",
            3 => "event",
            4 => "advance",
            5 => "clock",
            6 => "other",
            _ => "none",
        }
    }

    pub fn of(item: &market_providers::FeedItem) -> Self {
        use market_events::MarketEvent;
        use market_providers::FeedItem;
        match item {
            FeedItem::Event(MarketEvent::Trade(_)) => ItemKind::Trade,
            FeedItem::Event(MarketEvent::Quote(_)) => ItemKind::Quote,
            FeedItem::Event(_) => ItemKind::OtherEvent,
            FeedItem::Advance(_) => ItemKind::Advance,
            FeedItem::Clock(_) => ItemKind::Clock,
            _ => ItemKind::Other,
        }
    }
}

/// The ingest's progress stamps and the watchdog's verdict (module docs).
#[derive(Default)]
pub struct IngestWatch {
    /// [`mono_ns`] when the item now being applied started; 0 between items.
    busy_since: AtomicI64,
    kind: AtomicU8,
    applied: AtomicU64,
    /// The stall now in force (`/api/health`), if any. A leaf lock: written once a second at
    /// most by the watchdog thread, read by the health handler.
    stall: Mutex<Option<Value>>,
}

impl IngestWatch {
    /// The ingest starts applying an item.
    pub fn begin(&self, kind: ItemKind) {
        self.kind.store(kind as u8, Ordering::Relaxed);
        self.busy_since.store(mono_ns(), Ordering::Release);
    }

    /// The ingest finished the item.
    pub fn end(&self) {
        self.busy_since.store(0, Ordering::Release);
        self.applied.fetch_add(1, Ordering::Relaxed);
    }

    /// How long the item in apply has been in it, if one is.
    pub fn busy_for(&self) -> Option<Duration> {
        let since = self.busy_since.load(Ordering::Acquire);
        (since != 0).then(|| Duration::from_nanos(mono_ns().saturating_sub(since).max(0) as u64))
    }

    /// The stall now in force, for `/api/health`.
    pub fn stall(&self) -> Option<Value> {
        self.stall.lock().ok().and_then(|g| g.clone())
    }

    fn set_stall(&self, v: Option<Value>) {
        if let Ok(mut g) = self.stall.lock() {
            *g = v;
        }
    }
}

/// One look: the stall report when the ingest or a hold has been stuck for `limit` or longer.
pub(crate) fn check(inner: &Inner, limit: Duration) -> Option<Value> {
    let w = &inner.ingest_watch;
    let busy = w.busy_for();
    let lanes = inner.lanes.get();
    let hold = lanes.and_then(|l| l.hold_waiting());
    let stuck_busy = busy.is_some_and(|b| b >= limit);
    let stuck_hold = hold.is_some_and(|h| h >= limit);
    if !stuck_busy && !stuck_hold {
        return None;
    }
    // try_lock only: if the core is free this takes it for an instant, never waits for it.
    let core_lock = match inner.core.try_lock() {
        Ok(_) => "free",
        Err(std::sync::TryLockError::WouldBlock) => "held",
        Err(std::sync::TryLockError::Poisoned(_)) => "poisoned",
    };
    Some(json!({
        "ingest_item": ItemKind::name(w.kind.load(Ordering::Relaxed)),
        "ingest_busy_ms": busy.map(|b| b.as_millis() as u64),
        "hold_waiting_ms": hold.map(|h| h.as_millis() as u64),
        "applied": w.applied.load(Ordering::Relaxed),
        "core_lock": core_lock,
        "lanes": lanes.map_or(Value::Null, |l| l.diagnostics()),
        "limit_s": limit.as_secs(),
    }))
}

/// Starts the watchdog thread for `inner`'s market (once, live only). Ends when the market is
/// dropped.
pub(crate) fn spawn(inner: Weak<Inner>, limit: Duration) {
    if limit.is_zero() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("ingest-watchdog".into())
        .spawn(move || {
            let mut since: Option<Instant> = None;
            let mut logged: Option<Instant> = None;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let Some(inner) = inner.upgrade() else { break };
                match check(&inner, limit) {
                    Some(report) => {
                        let first = since.is_none();
                        let started = *since.get_or_insert_with(Instant::now);
                        if logged.is_none_or(|t| t.elapsed() >= REPEAT) {
                            logged = Some(Instant::now());
                            tracing::error!(
                                first,
                                stalled_for_s = started.elapsed().as_secs() + limit.as_secs(),
                                report = %report,
                                "INGEST STALLED: the live ingest has made no progress; /api/health \
                                 reports it (likely a deadlock: see `lanes.hold_waiting.at` for the \
                                 line holding the core)"
                            );
                        }
                        inner.ingest_watch.set_stall(Some(report));
                    }
                    None => {
                        if let Some(s) = since.take() {
                            tracing::warn!(
                                stalled_for_s = s.elapsed().as_secs() + limit.as_secs(),
                                "ingest stall cleared: the live ingest is applying items again"
                            );
                            inner.ingest_watch.set_stall(None);
                            logged = None;
                        }
                    }
                }
            }
        });
}

/// `INGEST_WATCHDOG_SECS`: the limit, `DEFAULT_SECS` when unset, zero (off) when `0`.
pub fn limit_from(v: Option<&str>) -> Result<Duration, String> {
    match v.map(str::trim) {
        None | Some("") => Ok(Duration::from_secs(DEFAULT_SECS)),
        Some(s) => s
            .parse::<u64>()
            .map(Duration::from_secs)
            .map_err(|_| format!("INGEST_WATCHDOG_SECS: not a number of seconds: {s:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_parses() {
        assert_eq!(limit_from(None), Ok(Duration::from_secs(DEFAULT_SECS)));
        assert_eq!(limit_from(Some(" 5 ")), Ok(Duration::from_secs(5)));
        assert_eq!(limit_from(Some("0")), Ok(Duration::ZERO));
        assert!(limit_from(Some("soon")).is_err());
    }

    #[test]
    fn idle_is_not_busy_and_an_item_is() {
        let w = IngestWatch::default();
        assert!(w.busy_for().is_none());
        w.begin(ItemKind::Trade);
        std::thread::sleep(Duration::from_millis(5));
        assert!(w.busy_for().is_some_and(|b| b >= Duration::from_millis(5)));
        w.end();
        assert!(w.busy_for().is_none());
        assert_eq!(w.applied.load(Ordering::Relaxed), 1);
    }
}
