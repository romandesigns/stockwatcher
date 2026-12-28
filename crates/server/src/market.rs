//! Market data in the server: provider → one [`ChartEngine`] → broadcast to `/ws` clients.
//!
//! One ingest task owns the provider session. It applies every item to the engine under a short
//! lock, stamps a sequence number, and broadcasts the engine's increments **pre-serialized** (each
//! increment is turned into JSON once, not once per client). Each client connection filters the
//! broadcast by its subscription. The broadcast buffer is the bounded per-connection queue: a
//! client that falls behind gets `Lagged` and is resynchronized with a fresh snapshot instead of
//! growing memory.
//!
//! Snapshots are taken under the same lock as the sequence number, so a client skips every
//! broadcast increment with `seq ≤ snapshot seq` (already contained in the snapshot) and never
//! sees a candle move backwards.
//!
//! The paper broker (crates/paper-broker, docs/architecture/chart-trading-sim.md) rides on the
//! same path: every price-qualifying trade is fed to it after the engine, and its `paper.state` /
//! `paper.fill` frames go out on the same broadcast to every connection. A rebuild (`Reset`, i.e.
//! a seek or the initial catch-up) resets it, and the rebuild's re-read of the day is not fed to it:
//! orders cannot survive the tape being rewritten under them, nor fill against history replayed
//! only to rebuild candles.
//!
//! The quote board ([`crate::quotes`]) rides on it too: every trade updates its symbol's row under
//! the core lock, and one task per market ([`QUOTES_INTERVAL`], wall time) takes the rows that
//! changed and broadcasts ONE pre-serialized `quotes.update` that every opted-in connection
//! forwards (`Outbound::seq` = the engine seq at the take, so a connection skips frames already
//! contained in its `quotes.snapshot`: the chart's rule). Nothing is built while nobody is
//! subscribed or while a rebuild runs; after the rebuild every subscriber takes a fresh snapshot
//! (the `Resync` path). Names and exchanges come from the archive's optional `assets.json`, and
//! each row's previous close (the change-% reference brokers use) from its optional
//! `daily-closes.json` (market_archive::closes). The same previous close goes into every
//! `chart.snapshot` as `prevClose`, so the chart header and the "Prev close" level agree with the
//! search rows without the chart having to subscribe to the quote board.
//!
//! Switching the replay day (`replay.control {action: "day"}`, [`Command::Day`]) goes through the
//! same single provider session: the driver emits [`FeedItem::Source`] (the new day's label,
//! symbols and fixture flag, which replace [`ProviderInfo`] here, so `/api/symbols` and
//! `/api/replay/state` follow) and then the ordinary seek rebuild. Everything downstream (engine,
//! tape rings, last prices, quote board, paper account, the simulator's bar book) is therefore
//! reset by the `Reset` exactly as for a seek, and every subscriber gets fresh snapshots on the
//! `Resync` at its end. The previous day is not retained: the `Reset` replaces the whole [`Core`]
//! (the engine is where a day's candles live), the driver drops its old source and readers, and
//! the old `ProviderInfo` is released with its `Arc`. The days offered come from [`DayCatalog`].
//!
//! The live market is the archive's history plus the live tail ([`crate::history`]): the day's
//! recorded (or imported) events are loaded per symbol, on a chart's request or in the
//! background, into an engine of their own and moved into this one
//! (`ChartEngine::adopt_symbol`); until then the symbol's live events are held in `Core::unloaded`
//! rather than applied, a chart asking for it gets an empty snapshot, and `OutKind::Loaded` sends
//! the real one. History never goes through [`Market::apply`], so it never reaches the paper
//! broker.
//!
//! A rebuild (seek, day switch) does not serialize candle increments it will not send, only the
//! tape rows the history ring keeps: same state, about a third less time per rebuilt event.
//!
//! The Halt watcher's build-up board ([`crate::pressure`]) rides beside the quote board: every
//! trade (with the engine's verdict), every `chart.halt` and every `chart.luld` (from events and
//! from clock advances) update it under the core lock, and the quotes task ranks it once per
//! second and broadcasts ONE pre-serialized `pressure.update` (the whole board, at most
//! [`crate::pressure::BOARD_SIZE`] cards, often none) when it changed, to the
//! connections that sent `pressure.subscribe` (the quote board's opt-in pattern and `seq` rule).
//! The ranking runs whether or not anyone listens, so its hysteresis does not restart with the
//! first subscriber; only the frame is skipped.
//!
//! The movers (Top Gainers, Hot stocks Bull / Bear, [`crate::movers`]) are ranked from the same
//! quote board on the same tick, once for every client, and go out as ONE pre-serialized
//! `movers.update` with only the changed rows and day-line slices (`Outbound::seq` = the movers
//! generation). This replaced every dashboard holding a whole-board `quotes` subscription.
//!
//! Previous closes are put on the trading day's share basis with the splits the
//! corporate-actions ledger knows (`market_archive::PrevCloses::with_splits`, the ledger watched
//! like the closes file), and the quote board withholds a close the day plainly no longer trades
//! near (`crate::quotes::split_guard`), so a reverse split never reads as a +3,900 % gainer.

use crate::chart_context::{ContextFrame, ContextKey, ContextRegistry, LevelsKey};
use crate::context::ContextBoard;
use crate::days::{DayCatalog, DayEntry};
use crate::history::{History, Unloaded};
use crate::indicators::{ChartKey, IndicatorRegistry, Studies};
use crate::pressure::{Card, HaltInfo, PressureBoard};
use crate::quotes::{Counted, QuoteBoard, QuoteChanges, QuoteRow};
use chart_engine::luld::{LuldInputs, LuldParams, venue_code};
use chart_engine::wire::{ChartSnapshot, ChartUpdate, ClockInfo};
use chart_engine::{ChartEngine, DataQuality, Timeframe};
use chrono::{NaiveDate, Utc};
use chrono_tz::America::New_York;
use market_archive::fixture::{DEFAULT_SEED, DEFAULT_SYMBOLS, write_fixture_day};
use market_archive::{Archive, AssetMeta, PrevCloses};
use market_events::{MarketEvent, Price, PriceBand, SessionId, SessionKind, UnixNanos};
use market_providers::{
    ClockMode, ClockState, Command, CommandError as ReplayCommandError, FeedItem, LinkState,
    MarketDataMode, ProviderConfig, ProviderError, ProviderInfo, ReplayHandle, Speed,
};
use paper_broker::wire::{ModifyCommand, NoticeWire, PaperFill, PlaceCommand};
use paper_broker::{Broker, CommandError, Fill};
use provider_sim::{Sim, SimConfig};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

/// How often a big order's progress is broadcast while it fills, print by print.
const PAPER_PROGRESS: Duration = Duration::from_millis(250);
/// How long a refusal is worth a toast (the Alpaca route's rule).
const PAPER_NOTICE_FRESH_MS: i64 = 15_000;

/// What the server keeps beside the simulated account: things with a wall clock.
#[derive(Default)]
struct PaperDesk {
    notice: Option<NoticeWire>,
    /// Since when part fills wait to be broadcast.
    unsent: Option<std::time::Instant>,
}

/// Recent tape rows kept per symbol and sent after a snapshot.
/// Which market a client reads (owner, 2026-10-18: the dashboard consumes live market data). The
/// server runs both side by side, see [`Markets`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Replay,
    Live,
}

/// The live market and the replay market, running side by side. The main page (the dashboard)
/// reads live; replay is the practice feature (the chart page), with its own clock, day and paper
/// account. Each `/ws` connection picks one in its `hello` and each `/api` market route with
/// `?source=`; a client that names neither gets `default`, which is `MARKET_DATA_MODE`, so apps
/// built before the split keep seeing what they saw.
#[derive(Clone)]
pub struct Markets {
    pub replay: Market,
    pub live: Market,
    pub default: Source,
}

impl Markets {
    /// One market in the slot its mode says and an idle market in the other, defaulting to it
    /// (tests, and every caller from before the split).
    pub fn single(market: Market) -> Self {
        match market.mode() {
            ClockMode::Live => Markets {
                replay: Market::idle(ClockMode::Replay, "idle", None),
                live: market,
                default: Source::Live,
            },
            _ => Markets {
                live: Market::idle(ClockMode::Live, "idle", None),
                replay: market,
                default: Source::Replay,
            },
        }
    }

    pub fn get(&self, source: Option<Source>) -> &Market {
        match source.unwrap_or(self.default) {
            Source::Replay => &self.replay,
            Source::Live => &self.live,
        }
    }

    /// Starts both. The live market needs the Alpaca credentials (without them it is an idle
    /// "not_configured" market, as before); the replay market needs an archived day. Returns the
    /// replay's simulator when one is enabled.
    pub fn start(cfg: &MarketConfig) -> (Markets, Option<Sim>) {
        let with_mode = |mode| {
            let mut c = cfg.clone();
            c.provider.mode = mode;
            c
        };
        let (replay, sim) = Market::start(&with_mode(MarketDataMode::Replay));
        let (live, _) = Market::start(&with_mode(MarketDataMode::Live));
        let default = match cfg.provider.mode {
            MarketDataMode::Replay => Source::Replay,
            MarketDataMode::Live => Source::Live,
        };
        (
            Markets {
                replay,
                live,
                default,
            },
            sim,
        )
    }
}

pub const TAPE_HISTORY: usize = 40;
/// Broadcast capacity: how far one client may fall behind before it is resynchronized.
pub const BROADCAST_CAPACITY: usize = 16_384;
/// How often (wall time) changed quote rows are broadcast as one `quotes.update`. Wall time, not
/// replay time: at 10× a row may change many times a second, and a client wants a steady,
/// bounded frame rate rather than one that scales with the replay speed.
pub const QUOTES_INTERVAL: Duration = Duration::from_secs(1);
/// How far past each wall-second boundary the once-a-second broadcast tick runs (quotes, panels,
/// the Runners frame). The Runners *decision* no longer waits for it ([`ROCKET_SETTLE`]).
pub const TICK_PHASE: Duration = Duration::from_millis(250);
/// Live: how long after a second ends the Runners decision for it runs (the rocket task,
/// `Market::spawn_rocket_task`). Every Runners path decides on whole seconds (a fast move at the
/// end of its second, a 15 s barrier, a burst boundary 1 s after it, a shelf slot 1 s after it),
/// so nothing can be decided before the second is over; this is only the grace for that second's
/// last prints to arrive from the SIP feed and be applied. It replaces the 250 ms
/// [`TICK_PHASE`] the decision used to share with the broadcasts.
///
/// What the shorter grace costs, measured on the 2026-10-22 live recording (`receive_ts`
/// against the end of each print's second, that day's busiest Runners symbols): a print
/// arrives 50–250 ms after its second ended in 0.06–0.29 % of prints, so 0.14–0.88 % of the
/// seconds a symbol traded in (SHFS 0.88 %, POM 0.35 %, TANH 0.26 %) are now read without one
/// print the 250 ms tick would have had (100 ms: 0.20–0.57 %; 200 ms: 0.06–0.12 %). Both miss
/// the 0.4–3.7 % of prints that arrive over 250 ms late. The fast rule reads the second once
/// (`FastSym::read`), so a late print can at most delay a fire to a later second or, rarely,
/// change one; the 15 s barriers, bursts and shelves wait a second or more and are unaffected.
pub const ROCKET_SETTLE: Duration = Duration::from_millis(50);

/// A core-lock hold this long is logged with its parts: the live ingest waits on the same lock,
/// and the feed reader starts dropping after its 2 s grace once the channels are full.
pub(crate) const SLOW_HOLD: Duration = Duration::from_millis(250);
/// The least wall time between two Runners decision passes. Live they run once a second anyway;
/// this bounds a replay at speed (a new market second every 10 ms at 100×), so a pass takes the
/// core lock at most ~13 times a second.
pub const ROCKET_FLOOR: Duration = Duration::from_millis(75);
/// Replay, with no print to wake the rocket task: how often it looks at the virtual clock (a
/// paused replay stepped by `stepInterval`, a quiet stretch at speed). The 1 Hz tick it replaces
/// looked once a second.
const ROCKET_IDLE_POLL: Duration = Duration::from_millis(250);
/// Live: the provider's clock is a wall sample taken once a second; the Runners board's clock
/// carries it forward by at most this much (`Market::decision_now`), so a provider that stopped
/// ticking does not keep that clock running on its own for long.
const CLOCK_EXTRAPOLATION_MAX: Duration = Duration::from_secs(2);
/// Replay: a print at most this many seconds behind the newest print's second is a late
/// arrival and leaves the rocket task's "now" alone (`Market::wake_rocket`). A minute, the
/// tolerance the Runners board already applies to a print stamped ahead of its clock
/// (`RocketBoard::tick`).
const LATE_PRINT_WINDOW_S: i64 = 60;

/// The wait until the next tick: the first `k·QUOTES_INTERVAL + TICK_PHASE` (wall clock) that is
/// still ahead, at least 1 ms away.
fn until_next_tick() -> Duration {
    let period = QUOTES_INTERVAL.as_nanos();
    let phase = TICK_PHASE.as_nanos();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let into = (now + period - phase) % period; // how far past the last tick point we are
    let wait = (period - into).max(1_000_000);
    Duration::from_nanos(wait as u64)
}

#[cfg(test)]
mod tick_phase_tests {
    use super::*;

    #[test]
    fn the_next_tick_is_within_a_second_and_lands_on_the_phase() {
        let w = until_next_tick();
        assert!(w > Duration::ZERO && w <= QUOTES_INTERVAL, "{w:?}");
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            + w;
        let off = at.as_nanos() % QUOTES_INTERVAL.as_nanos();
        let want = TICK_PHASE.as_nanos();
        // A few ms of slack for the time between the two clock reads.
        assert!(
            off.abs_diff(want) < 20_000_000,
            "lands {off} ns past the second"
        );
    }
}

/// Market configuration (environment). Provider and simulator variables are documented on
/// [`ProviderConfig`] and [`SimConfig`]; here:
///
/// | Variable | Default | Meaning |
/// |---|---|---|
/// | `SIM_AUTOFIXTURE` | `0` | in replay mode, write a FIXTURE day when the archive is empty (dev) |
/// | `SIM_FIXTURE_DAY` | `2026-10-15` | that day |
/// | `SIM_FIXTURE_SYMBOLS` | `SMPL,FXLO,FXMD,FXHI` | its symbols |
/// | `PRICE_BAND_MIN` / `PRICE_BAND_MAX` | `0.10` / `25.00` | the candidate price band (inclusive) |
/// | `ARCHIVE_META_CHECK_SECS` | `60` | how often `assets.json` / `daily-closes.json` are checked for changes (0 = only on a day switch) |
/// | `REPLAY_FOLLOW_LATEST` | `0` | switch the running replay to a newly imported latest day (see [`Market::follow_latest`]) |
/// | `REPLAY_ON_DEMAND` | `1` | the replay's day is not read until its first client (see [`Market::wake`]) |
/// | `LIVE_HISTORY_PRELOAD` | `1` | live: load every symbol's history from the archive in the background, not only on a chart's request (`crate::history`) |
/// | `STOCK_CONTEXT` | `0` | five-pillar stock context and the Ross Panel (`crate::context`, `ross.*` / `context.get`) |
/// | `CONTEXT_EVIDENCE_CHECK_SECS` | `15` | with `STOCK_CONTEXT`: how often the archive's float, news and baseline evidence is checked for new records (`crate::evidence`; 0 = only at startup and on a replay day switch) |
/// | `ROCKET_WATCH` | `1` | the EXPERIMENTAL Rocket watch panel (`crate::rocket`, `rocket.*`): read-only, O(1) per print, one pass over the active symbols per 15 s barrier; the live market keeps its forward log under `ARCHIVE_ROOT/rocket-watch/` |
/// | `ROCKET_ALERTS_PER_DAY` | `10` | Rocket watch's daily alert budget (the adaptive threshold's target and cap) |
/// | `RUNNERS_FAST` | `1` | with `ROCKET_WATCH`: the Runners "Fast move" entry (`crate::rocket::fast`: +8 % in 60 s or +12 % in 15 s, held, with real trading), its 1 s tapes (~3.8 KB per symbol printing in $0.05–$30, twice that with the batch filter's second tape) and its phone push; `0` turns it off |
/// | `FAST_BATCH_FILTER` | `shadow` | the Fast move's trade-report batch filter (`crate::rocket::fast::batch`: FINRA TRF late reports, venue D Form T, left out of a second tape after a detected TRF opening). `shadow` alerts as before and logs what the filtered tape would do (`fast_shadow`, `trf_batch` lines in the Runners log); `on` alerts from the filtered tape; `off` keeps no second tape |
/// | `ROCKET_THRESHOLD` | unset | a fixed Rocket watch threshold (overrides the scorer's frozen one), or `budget` to force the adaptive one |
/// | `RUNNERS_SCORER` | `r0` | the Runners strategy: `r0` (`precursors-R0`), `r2` (`precursors-R2`, LightGBM) or `placeholder` (`placeholder-b2`); `crate::rocket::ScorerChoice` |
/// | `BURST_ALERTS` | `1` | live market with `ROCKET_WATCH`: buying-burst rows in the Runners panel and their phone push (`crate::rocket::burst`, the research's V3-5 detector): O(1) per print, a 5 s check over the symbols that printed in the last 15 s; never on a replay |
/// | `BURST_ALERTS_PER_DAY` | `20` | the frozen threshold to alert at: `10`, `20` or `40` (the alert counts it gave a day on the research's DEV days) |
/// | `VOLUME_SHELVES` | `1` | with `ROCKET_WATCH`: volume shelves (`crate::zones`, the zones bake-off's winner) for every symbol with a confirmed +20 % run today, in the Runners frame's `zones` and on the chart; the live market keeps its forward log under `ARCHIVE_ROOT/zones/`. Its run trigger also feeds the Runners "Run +20%" entry (`crate::rocket::run`), so `0` turns that off too |
/// | `N1_LIVE` | `1` | live market with `ROCKET_WATCH`: the N1 "early leg" detector (`crate::n1_live`, Engine A T2-c6's entrant, X 8 % since T2-c4): its own notice kind `shadow.n1` beside production (push/desktop switch `n1`, on by default) and the Runners frame's `shadow` rows; `0` turns it off |
/// | `C4_LIVE` | `1` | live market with `ROCKET_WATCH`: Engine A T2-c4's additions (`crate::c4_live`): the F1u detector (`shadow.f1u`, switch `f1u`), the HALT add-on (`halt.bull`, switch `haltBull`), both on by default, and the POST<1 prune of Runners notices; `0` turns all three off |
/// | `EARLY_CLIMB` | `1` | both markets with `ROCKET_WATCH`: ec-1 "early climb" (`crate::early_climb`): its own notice kind `v2.early` (device switch `modelPick`; detectors switch `ec-1`), and wk-1 "waking up" beside it (`v2.wake`, detectors switch `wk-1`) and fb-1 "burst from flat" (`v2.flatburst`, `fb-1`) and fl-1 "flag break" (`v2.flag`, `fl-1`) and eb-1 "early burst, thin volume" (`v2.thinburst`, `eb-1`), practice notices on the replay; `0` turns all five off |
/// | `XHALT_LIVE` | `1` | live market with `ROCKET_WATCH`: research v2's x-halt-1 "resumed up after a halt" (`crate::xhalt_live`): its own notice kind `halt.resumed_up` (device switch `resumedUp`, on by default; detectors switch `x-halt-1`, `crate::alerts::detectors`); `0` turns the detector off |
/// | `XFLOAT_LIVE` | `1` | live market with `ROCKET_WATCH`: research v2's x-float-1 "rotation ignition" (`crate::xfloat_live`): its own notice kind `v2.xfloat` beside production (push/desktop switch `xFloat`, on by default; runtime switch `detectors."x-float-1"`, no restart). Needs `STOCK_CONTEXT` for the float; `0` turns it off |
/// | `GAP_CTX_LIVE` | `1` | live market with `ROCKET_WATCH`: the v2 finalists x-gap-1 (`v2.xgap`, switch `xGap`) and x-ctx-1 (`v2.xctx`, switch `xCtx`), both on by default (`crate::gap_ctx`); they also write the per-session time-of-day baselines under `ARCHIVE_ROOT/tod/`. Held without a restart by the synced `detectors` settings (`{"x-gap-1": {"on": false}}`); `0` removes them |
/// | `RW2_LIVE` | `1` | live market with `ROCKET_WATCH`: the v2 rework-2 finalists rw2-vwapr-1 "VWAP reclaim" (`v2.vwapr`, switch `vwapReclaim`) and rw2-level-1 "20-day high break" (`v2.level`, switch `levelBreak`), both on by default (`crate::rw2_live`); they read x-gap-1's time-of-day files (so need `GAP_CTX_LIVE`) and write the per-session HI20 presence under `ARCHIVE_ROOT/rw2/`. Held without a restart by the synced `detectors` settings (`{"rw2-vwapr-1": {"on": false}}`); `0` removes them |
/// | `HOD_SCANNER` | `1` | with `ROCKET_WATCH`: the HOD Momentum scanner (`crate::hod`): a row for every new high of day that matches one of its categories, to the HOD panel only (`hod.subscribe`); no notice, push or alert. Held without a restart by the synced `detectors` settings (`{"hod-1": {"on": false}}`); `0` removes it |
/// | `PENDING_CARD` | `1` | live market with `ROCKET_WATCH`: the News pending card (`crate::pending`): one card per T1 (news pending) halt in the band, walked from the halt through the news and the resumption to the reopen, to the card's clients only (`pending.subscribe`); `0` removes it |
/// | `PREWATCH` | `1` | live market with `ROCKET_WATCH` and `GAP_CTX_LIVE`: the pre-open Watch card (`crate::prewatch`): 04:00–09:30 ET, stocks matching the AKAN profile B (gap, pre-market volume vs float, float, a recent +50 % day), to the card's clients only (`prewatch.subscribe`); no notice, sound or push. Needs `STOCK_CONTEXT` for the float; `0` removes it |
/// | `PENDING_GRACE_SECS` | `120` | how long a resumed News pending card stays before it is removed (0..=3600) |
/// | `BGOOD_LIVE` | `1` | live market with `ROCKET_WATCH`: research v2 b-good (`crate::bgood`): b-good-2's model picks (`model.pick`, switch `modelPick`, on by default) and b-good-1's high-confidence tag on B0-kind alerts 30 s after them (`runners.confidence`). Each also has a runtime switch in the synced `detectors` settings (`b-good-1`, `b-good-2`; no restart). It sends nothing until its inputs are complete (`crate::bgood` docs: `DAILY_BARS_KEEP_DAYS=0` with ≥ 826 dates, 20 time-of-day sessions). `0` turns it off (a restart) |
/// | `BURST_THRESHOLD` | unset | a burst model probability threshold in (0, 1), overriding `BURST_ALERTS_PER_DAY`'s |
/// | `WIRES_NEWS` | `0` | live market with `STOCK_CONTEXT`: press-release wires as a news source (`crate::wires`): polls each `WIRES_FEEDS` feed (`id=https-url`, comma-separated; **no default feed**: the 2026-11-23 source check approved none) at most once per `WIRES_POLL_SECS` (default and floor 60), archives every entry to `evidence/wires/`, hands exchange-qualified, universe-mapped releases to the news pillar; `1` turns it on |
/// | `ADMISSION_JOURNAL` | `0` | live with a recorder: write the admission journal beside the recording (`crate::admit`; ~190–270 B per print, so off for whole-market SIP: see `Market::init_history`) |
#[derive(Clone, Debug)]
pub struct MarketConfig {
    pub provider: ProviderConfig,
    pub sim: SimConfig,
    pub autofixture: bool,
    pub fixture_day: NaiveDate,
    pub fixture_symbols: Vec<String>,
    /// Only stocks whose latest price-qualifying trade is inside this band are let through.
    pub band: PriceBand,
    /// Period of the archive metadata check ([`Market::refresh_archive_meta`]); zero = only on a
    /// day switch.
    pub meta_check: Duration,
    /// `REPLAY_FOLLOW_LATEST` (off by default: a switch resets the paper account).
    pub follow_latest: bool,
    /// `REPLAY_ON_DEMAND` ([`Market::wake`]). Off in [`MarketConfig::default`] (tests drive a
    /// replay without a client), on from the environment.
    pub replay_on_demand: bool,
    /// Where the simulated accounts outlive a restart (`crate::practice_state`); set by `main`
    /// (`DATA_DIR/paper-trades`), unset = in memory only (tests, tools).
    pub practice_dir: Option<std::path::PathBuf>,
    /// `LIVE_HISTORY_PRELOAD` (default on): the live market loads every symbol's recorded history
    /// in the background, busiest first, not only the ones a chart asks for (`crate::history`).
    pub history_preload: bool,
    /// `STOCK_CONTEXT` (off by default): stock context and the Ross Panel (`crate::context`).
    pub stock_context: bool,
    /// `DETECTION_PANEL` (off by default): independent experimental discovery, not Ross admission.
    pub detection_panel: bool,
    /// `ROCKET_WATCH` (on by default): the experimental Rocket watch (`crate::rocket`).
    pub rocket_watch: bool,
    /// `ROCKET_ALERTS_PER_DAY` / `ROCKET_THRESHOLD` (`crate::rocket::Policy`).
    pub rocket_policy: crate::rocket::Policy,
    /// `BURST_ALERTS` / `BURST_ALERTS_PER_DAY` / `BURST_THRESHOLD` (`crate::rocket::burst`).
    pub burst_policy: crate::rocket::burst::BurstPolicy,
    /// `VOLUME_SHELVES` (on by default, needs `ROCKET_WATCH`): `crate::zones`.
    pub volume_shelves: bool,
    /// `N1_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): the N1 shadow detector
    /// (`crate::n1_live`); `0` is its kill switch.
    pub n1_live: bool,
    /// `EARLY_CLIMB` (on by default, needs `ROCKET_WATCH`, both markets): ec-1
    /// (`crate::early_climb`); `0` is its kill switch at start, the detectors switch `ec-1` the
    /// no-restart one.
    pub early_climb: bool,
    /// `C4_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): Engine A T2-c4's F1u,
    /// HALT add-on and POST<1 prune (`crate::c4_live`); `0` is their kill switch.
    pub c4_live: bool,
    /// `XHALT_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): research v2's
    /// x-halt-1 (`crate::xhalt_live`); `0` is its kill switch at start. The no-restart switch is
    /// the detectors namespace (`crate::alerts::detectors`).
    pub xhalt_live: bool,
    /// `XFLOAT_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): research v2's
    /// x-float-1 (`crate::xfloat_live`); `0` is its kill switch at start. The runtime switch
    /// that needs no restart is the alerts task's (`crate::alerts::detectors`).
    pub xfloat_live: bool,
    /// `GAP_CTX_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): the v2 finalists
    /// x-gap-1 and x-ctx-1 (`crate::gap_ctx`); `0` removes them (the `detectors` settings hold
    /// them without a restart).
    pub gap_ctx_live: bool,
    /// `RW2_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): the v2 rework-2
    /// finalists rw2-vwapr-1 and rw2-level-1 (`crate::rw2_live`); `0` removes them (the
    /// `detectors` settings hold them without a restart).
    pub rw2_live: bool,
    /// `HOD_SCANNER` (on by default, needs `ROCKET_WATCH`, live market only): the HOD Momentum
    /// scanner (`crate::hod`); `0` removes it (the `detectors` entry `hod-1` holds it without a
    /// restart).
    pub hod_scanner: bool,
    /// `PENDING_CARD` (on by default, needs `ROCKET_WATCH`, live market only): the News pending
    /// card (`crate::pending`); `0` removes it.
    pub pending_card: bool,
    /// `PREWATCH` (on by default, needs `ROCKET_WATCH` and `GAP_CTX_LIVE`, live market only): the
    /// pre-open Watch card (`crate::prewatch`); `0` removes it.
    pub prewatch: bool,
    /// `PENDING_GRACE_SECS`: how long a resumed News pending card stays.
    pub pending_grace_secs: i64,
    /// `BGOOD_LIVE` (on by default, needs `ROCKET_WATCH`, live market only): research v2 b-good
    /// (`crate::bgood`); `0` turns it off at the next start (the runtime switches are in the
    /// `detectors` settings, `crate::alerts`).
    pub bgood_live: bool,
    /// `ADMISSION_JOURNAL` (off by default): the live admission journal (`crate::admit`). Its
    /// size and the reader's record cap make it unusable for a whole-market day; see
    /// `Market::init_history`.
    pub admission_journal: bool,
    /// Optional locally provisioned causal reference JSONL; never fetched from a provider.
    pub detection_quiet_references: Option<std::path::PathBuf>,
    /// `CONTEXT_EVIDENCE_CHECK_SECS`: period of the evidence check (`crate::evidence`); zero =
    /// only at startup and on a replay day switch.
    pub evidence_check: Duration,
    /// `WIRES_NEWS` / `WIRES_FEEDS` / `WIRES_POLL_SECS` (live market with `STOCK_CONTEXT`):
    /// press-release wires as a news source (`crate::wires`). Off by default; no built-in feed.
    pub wires: crate::wires::WiresConfig,
    /// `INGEST_LANES` (off by default; live market only): the per-print boards and the stock
    /// context board on their own cores (`crate::lanes`, docs/perf/multicore-ingest.md). Off,
    /// the ingest is the single-threaded one, unchanged.
    pub ingest_lanes: bool,
    /// `INGEST_WATCHDOG_SECS` (default 30; 0 = off; live market only): a feed item in apply,
    /// or a lanes hold waiting, this long is a stall: logged at ERROR with a diagnostic report
    /// and reported by `/api/health` as 503 `stalled` (`crate::watchdog`).
    pub ingest_watchdog: Duration,
}

impl Default for MarketConfig {
    fn default() -> Self {
        MarketConfig {
            provider: ProviderConfig::default(),
            sim: SimConfig::default(),
            autofixture: false,
            fixture_day: NaiveDate::from_ymd_opt(2026, 10, 15).expect("valid"),
            fixture_symbols: DEFAULT_SYMBOLS.iter().map(|s| s.to_string()).collect(),
            band: PriceBand::DEFAULT,
            meta_check: Duration::from_secs(60),
            follow_latest: false,
            replay_on_demand: false,
            practice_dir: None,
            history_preload: true,
            stock_context: false,
            detection_panel: false,
            rocket_watch: true,
            rocket_policy: crate::rocket::Policy::default(),
            burst_policy: crate::rocket::burst::BurstPolicy::default(),
            volume_shelves: true,
            n1_live: true,
            early_climb: true,
            c4_live: true,
            xhalt_live: true,
            xfloat_live: true,
            gap_ctx_live: true,
            rw2_live: true,
            hod_scanner: true,
            pending_card: true,
            prewatch: true,
            pending_grace_secs: crate::pending::DEFAULT_GRACE_SECS,
            bgood_live: true,
            admission_journal: false,
            detection_quiet_references: None,
            evidence_check: Duration::from_secs(crate::evidence::DEFAULT_CHECK_SECS),
            wires: crate::wires::WiresConfig::default(),
            ingest_lanes: false,
            ingest_watchdog: Duration::from_secs(crate::watchdog::DEFAULT_SECS),
        }
    }
}

impl MarketConfig {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let var = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let mut c = MarketConfig {
            provider: ProviderConfig::from_lookup(&get)?,
            sim: SimConfig::from_lookup(&get)?,
            ..MarketConfig::default()
        };
        let on = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on");
        if let Some(v) = var("SIM_AUTOFIXTURE") {
            c.autofixture = on(&v);
        }
        c.replay_on_demand = var("REPLAY_ON_DEMAND").is_none_or(|v| on(&v));
        if let Some(v) = var("REPLAY_FOLLOW_LATEST") {
            c.follow_latest = on(&v);
        }
        if let Some(v) = var("LIVE_HISTORY_PRELOAD") {
            c.history_preload = on(&v);
        }
        if let Some(v) = var("STOCK_CONTEXT") {
            c.stock_context = on(&v);
        }
        if let Some(v) = var("DETECTION_PANEL") {
            c.detection_panel = on(&v);
        }
        if let Some(v) = var("ROCKET_WATCH") {
            c.rocket_watch = on(&v);
        }
        if let Some(v) = var("VOLUME_SHELVES") {
            c.volume_shelves = on(&v);
        }
        if let Some(v) = var("N1_LIVE") {
            c.n1_live = on(&v);
        }
        if let Some(v) = var("EARLY_CLIMB") {
            c.early_climb = on(&v);
        }
        if let Some(v) = var("C4_LIVE") {
            c.c4_live = on(&v);
        }
        if let Some(v) = var("XHALT_LIVE") {
            c.xhalt_live = on(&v);
        }
        if let Some(v) = var("XFLOAT_LIVE") {
            c.xfloat_live = on(&v);
        }
        if let Some(v) = var("GAP_CTX_LIVE") {
            c.gap_ctx_live = on(&v);
        }
        if let Some(v) = var("HOD_SCANNER") {
            c.hod_scanner = on(&v);
        }
        if let Some(v) = var("PENDING_CARD") {
            c.pending_card = on(&v);
        }
        if let Some(v) = var("PREWATCH") {
            c.prewatch = on(&v);
        }
        if let Some(v) = var("PENDING_GRACE_SECS") {
            c.pending_grace_secs = v
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|s| (0..=3600).contains(s))
                .ok_or_else(|| format!("PENDING_GRACE_SECS must be 0..=3600 seconds, got {v:?}"))?;
        }
        if let Some(v) = var("RW2_LIVE") {
            c.rw2_live = on(&v);
        }
        if let Some(v) = var("BGOOD_LIVE") {
            c.bgood_live = on(&v);
        }
        c.rocket_policy = crate::rocket::Policy::from_lookup(&get)?;
        c.burst_policy = crate::rocket::burst::BurstPolicy::from_lookup(&get)?;
        c.wires = crate::wires::WiresConfig::from_lookup(&get)?;
        if let Some(v) = var("ADMISSION_JOURNAL") {
            c.admission_journal = on(&v);
        }
        c.ingest_lanes = crate::lanes::lanes_from(var("INGEST_LANES").as_deref());
        c.ingest_watchdog = crate::watchdog::limit_from(var("INGEST_WATCHDOG_SECS").as_deref())?;
        c.detection_quiet_references = var("DETECTION_QUIET_REFERENCES").map(Into::into);
        if let Some(v) = var("ARCHIVE_META_CHECK_SECS") {
            c.meta_check = Duration::from_secs(v.parse().map_err(|_| {
                format!("ARCHIVE_META_CHECK_SECS is not a whole number of seconds: {v:?}")
            })?);
        }
        if let Some(v) = var("CONTEXT_EVIDENCE_CHECK_SECS") {
            c.evidence_check = Duration::from_secs(v.parse().map_err(|_| {
                format!("CONTEXT_EVIDENCE_CHECK_SECS is not a whole number of seconds: {v:?}")
            })?);
        }
        if let Some(d) = var("SIM_FIXTURE_DAY") {
            c.fixture_day = NaiveDate::parse_from_str(&d, "%Y-%m-%d")
                .map_err(|_| format!("SIM_FIXTURE_DAY is not YYYY-MM-DD: {d:?}"))?;
        }
        if let Some(s) = var("SIM_FIXTURE_SYMBOLS") {
            c.fixture_symbols = s
                .split(',')
                .map(|x| x.trim().to_ascii_uppercase())
                .filter(|x| !x.is_empty())
                .collect();
        }
        let price = |k: &str, d: Price| -> Result<Price, String> {
            match var(k) {
                Some(v) => v
                    .parse::<Price>()
                    .map_err(|e| format!("{k} is not a price: {v:?} ({e})")),
                None => Ok(d),
            }
        };
        c.band = PriceBand::new(
            price("PRICE_BAND_MIN", PriceBand::DEFAULT.min)?,
            price("PRICE_BAND_MAX", PriceBand::DEFAULT.max)?,
        )?;
        Ok(c)
    }
}

/// One broadcast item.
#[derive(Debug)]
pub struct Outbound {
    /// Engine sequence after the change this item belongs to.
    pub seq: u64,
    pub kind: OutKind,
}

#[derive(Debug)]
pub enum OutKind {
    /// A chart increment or tape row (`timeframe` is `None` for tape rows).
    Chart {
        symbol: String,
        timeframe: Option<Timeframe>,
        update: Box<ChartUpdate>,
        json: String,
    },
    /// A `chart.indicator` increment (or, after a deep revision, a `chart.indicators` snapshot)
    /// for one chart key (crate::indicators), published right after the chart frames of the
    /// apply that moved it, with the same seq. Forwarded once per connection that has a slot
    /// holding studies on that (symbol, timeframe, rth), whatever its profile bin.
    Indicator {
        symbol: String,
        timeframe: Timeframe,
        rth: bool,
        json: String,
        /// What `json` says, for a connection that merges increments (crate::chart_flow);
        /// `None` for a whole `chart.indicators`.
        increment: Option<crate::indicators::Increment>,
    },
    /// A `chart.levels` frame (crate::chart_context, `levels.v1`) for one chart (symbol,
    /// timeframe): the whole state, broadcast when it changed, after the chart frames of the apply
    /// that changed it. Forwarded once per connection with a slot on that chart that asked for
    /// levels and has not already got this state in its own levels snapshot.
    Levels {
        key: crate::chart_context::LevelsKey,
        json: String,
    },
    /// A `chart.zones` frame (crate::chart_context, `zones.v1`) for one chart key: the whole set,
    /// broadcast when it changed. Forwarded like `Levels`, to slots that asked for zones.
    Zones { key: ChartKey, json: String },
    /// A `replay.clock` frame.
    Clock(String),
    /// A rebuild (seek) finished: every subscriber must take a fresh snapshot.
    Resync,
    /// A pre-serialized `paper.state` or `paper.fill` frame for every connection, whatever it
    /// subscribes to. Not filtered by `seq` (the frame carries the broker's own `seq`); its
    /// `Outbound::seq` is 0.
    Paper(String),
    /// A pre-serialized `quotes.update` for the connections that sent `quotes.subscribe`; every
    /// other connection drops it unread. `Outbound::seq` is the engine seq when it was taken.
    Quotes(String),
    /// Live: a symbol's history was just loaded into the engine (`crate::history`): every
    /// connection showing it takes a fresh snapshot (it had an empty or partial chart).
    Loaded(String),
    /// A pre-serialized `pressure.update` (the Halt watcher's whole board) for the connections
    /// that sent `pressure.subscribe`. `Outbound::seq` is the engine seq when it was ranked.
    Pressure(String),
    /// A pre-serialized `ross.update` (the Ross Panel, `crate::context`) for the connections that
    /// sent `ross.subscribe`. `Outbound::seq` is the engine seq when it was taken.
    Ross(String),
    /// A pre-serialized `rocket.update` (the Rocket watch panel, `crate::rocket`) for the
    /// connections that sent `rocket.subscribe`. `Outbound::seq` is the engine seq when taken.
    Rocket(String),
    /// A pre-serialized `runners.event` (crate::time_marks) for the connections that sent
    /// `rocket.subscribe`, whatever their snapshot's seq: a toast is a moment, never contained in
    /// a snapshot, and the events memory is primed afresh for a first subscriber.
    RunnersEvent(String),
    /// A pre-serialized `practice.notice` (`crate::practice`): a notice the REPLAY market decided,
    /// for every connection reading this market (the practice page). Only the replay market ever
    /// sends one, and only on its own channel, so a live connection never sees it. A moment, never
    /// in a snapshot; `Outbound::seq` is the engine seq when it was offered.
    Practice(String),
    /// A pre-serialized `favorites.update` (`crate::favorites`) for the connections that sent
    /// `favorites.subscribe`. `Outbound::seq` is the favorites generation, not the engine seq.
    Favorites(String),
    /// A pre-serialized `movers.update` (`crate::movers`) for the connections that sent
    /// `movers.subscribe`. `Outbound::seq` is the movers generation, not the engine seq.
    Movers(String),
    /// A pre-serialized `symbols.update` (`crate::symbols`) for the connections that sent
    /// `symbols.subscribe`. `Outbound::seq` is the list's `rev`, not the engine seq.
    Symbols(String),
    /// A pre-serialized `hod.update` (the HOD Momentum scanner's new rows, `crate::hod`) for the
    /// connections that sent `hod.subscribe`. `Outbound::seq` is the scanner's row generation.
    Hod(String),
    /// A pre-serialized `ai.panel` (the AI panel's whole state, `crate::ai::panel`) for the
    /// connections that sent `ai.subscribe`. Live market only.
    Ai(String),
    /// A pre-serialized `pending.update` (the News pending cards, `crate::pending`) for the
    /// connections that sent `pending.subscribe`.
    Pending(String),
    /// A pre-serialized `opportunities.snapshot` (`crate::opportunity`) for the connections that
    /// sent `opportunities.subscribe`.
    Opportunities(String),
    /// A pre-serialized `prewatch.snapshot` (the pre-open Watch cards, `crate::prewatch`) for the
    /// connections that sent `prewatch.subscribe`.
    Prewatch(String),
    /// A pre-serialized `movers.session.update` (Top Gainers by session, `crate::movers`) for the
    /// connections that follow session `kind`. `Outbound::seq` is that session's generation.
    MoversSession { kind: SessionKind, frame: String },
    /// Full bounded replacement; its cursor is independent of the chart engine sequence.
    Detection {
        epoch: String,
        cursor: u64,
        frame: String,
        /// The same frame as pieces: a connection that takes delta frames
        /// (`detection.delta.v1`) sends only what it does not hold yet (crate::detection).
        parts: Arc<crate::detection::FrameParts>,
    },
}

/// A symbol's latest price-qualifying print: its price and execution time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LastPrice {
    pub price: Price,
    pub at: UnixNanos,
}

/// The practice account's message about an order its cash could not cover.
fn paper_notice(what: &str, id: &str) -> NoticeWire {
    let why = CommandError::Invalid(paper_broker::RejectReason::InsufficientBuyingPower).message();
    NoticeWire {
        at: crate::observe::wall_now().div_euclid(1_000_000),
        text: format!("{what}: {why}"),
        order_id: Some(id.to_owned()),
        fresh: true,
    }
}

/// Records a price-qualifying print, unless the symbol already has a later one. Prints arrive out
/// of execution order (late reports, a history load finishing behind the live tail); letting an
/// older print win moved a stock across the $0.10-$25 band on a price it had already left. The
/// quote board has always ignored them for its last price; this is the same rule. Of two prints
/// with one execution time, the one that arrived last wins.
pub(crate) fn note_last_price(
    last: &mut HashMap<String, LastPrice>,
    symbol: &str,
    price: Price,
    at: UnixNanos,
) {
    match last.get_mut(symbol) {
        Some(p) if at < p.at => {}
        Some(p) => *p = LastPrice { price, at },
        None => {
            last.insert(symbol.to_string(), LastPrice { price, at });
        }
    }
}

pub(crate) struct Core {
    pub(crate) engine: ChartEngine,
    pub(crate) seq: u64,
    pub(crate) tape: HashMap<String, VecDeque<TapeEntry>>,
    /// How many chart slots (any connection) show each symbol ([`ChartWatch`]). A chart
    /// increment of a symbol no slot shows is never serialized or broadcast: every connection
    /// dropped it unread, and ~7 such frames per print (one per timeframe, plus the tape row)
    /// were most of the event path's serialization and all of the broadcast's chart traffic.
    /// The tape row is still serialized for [`Core::tape`]. Survives a rebuild, like the slots.
    pub(crate) chart_watch: HashMap<String, u32>,
    /// Latest price-qualifying trade per symbol at the engine clock; drives the price band.
    /// Each symbol's latest price-qualifying print, by execution time: what the price band and
    /// the pressure cards read. Written only through [`note_last_price`].
    pub(crate) last_price: HashMap<String, LastPrice>,
    /// Last / open / volume per symbol for the ticker search (`quotes.*`).
    pub(crate) quotes: QuoteBoard,
    /// The Halt watcher's per-symbol pressure and halt risk and its board (`pressure.*`).
    pub(crate) pressure: PressureBoard,
    /// The cards of the last ranking: what `pressure.snapshot` sends, and what the next ranking
    /// is compared with (an unchanged board sends nothing).
    pressure_cards: Vec<PressureCardWire>,
    rebuilding: bool,
    /// Live: symbols whose recorded history is in the archive but not in the engine yet
    /// (`crate::history`). Their live events are counted or held here instead of applied.
    pub(crate) unloaded: HashMap<String, Unloaded>,
    /// The latest trading date of a price-qualifying print (labels the last session shown).
    pub(crate) latest_trade_day: Option<NaiveDate>,
    /// Stock context and the Ross Panel (`STOCK_CONTEXT=1`, `crate::context`); `None` when off.
    pub(crate) context: Option<ContextBoard>,
    /// Rocket watch (`ROCKET_WATCH`, `crate::rocket`): per-symbol 15 s state, alerts, outcomes.
    pub(crate) rocket: crate::rocket::RocketBoard,
    /// Volume shelves (`VOLUME_SHELVES`, `crate::zones`): fed the same prints as `rocket`,
    /// ticked just before it, published in its frame.
    pub(crate) zones: crate::zones::ZoneBoard,
    /// rw-mp5-1's per-bucket shares and its daily table (`crate::mp5_gate`): fed the same
    /// prints as `rocket`, ticked with it; off unless the live market runs the Detection Panel.
    pub(crate) mp5: crate::mp5_gate::Mp5Live,
    /// The HOD Momentum scanner (`crate::hod`): fed the same prints as `rocket`, ticked with it;
    /// off unless the live market runs it (`HOD_SCANNER`).
    pub(crate) hod: crate::hod::HodScanner,
    /// The News pending cards (`crate::pending`): fed every trading status and the delivered
    /// news, ticked with `rocket`; off unless the live market runs it (`PENDING_CARD`).
    pub(crate) pending: crate::pending::PendingBoard,
    /// The chart indicators the connected charts asked for (crate::indicators), fed every
    /// engine increment under this lock. Unlike the boards above it survives a `Reset` (the
    /// slots' demand does), with its series cleared.
    pub(crate) indicators: IndicatorRegistry,
    /// The key levels, opening ranges and zones the connected charts (and the Runners mark) asked
    /// for (crate::chart_context). Survives a `Reset` like `indicators`, its values cleared.
    pub(crate) chart_context: ContextRegistry,
}

/// The LULD model's inputs from the archive metadata (`chart_engine::luld`): the previous
/// close, which picks the band percentage for the whole day under the Plan (`daily-closes.json`,
/// on the day's share basis), and the listing venue, whose opening print is the first reference
/// (`assets.json`). A snapshot of both files; [`Market::refresh_archive_meta`] hands the engine a
/// new one when either changes (it applies from the next session a symbol starts).
pub(crate) struct LuldMeta {
    assets: Arc<HashMap<String, AssetMeta>>,
    closes: Arc<PrevCloses>,
}

/// A close older than this is not "the previous trading day" (a symbol that stopped trading and
/// came back): the model falls back to the session's first reference instead.
const LULD_PREV_CLOSE_MAX_AGE_DAYS: i64 = 10;

impl LuldMeta {
    pub(crate) fn shared(
        assets: Arc<HashMap<String, AssetMeta>>,
        closes: Arc<PrevCloses>,
    ) -> Arc<dyn LuldInputs> {
        Arc::new(LuldMeta { assets, closes })
    }
}

impl std::fmt::Debug for LuldMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LuldMeta")
            .field("assets", &self.assets.len())
            .field("closes", &self.closes.symbols())
            .finish()
    }
}

impl LuldInputs for LuldMeta {
    fn params(&self, symbol: &str, date: NaiveDate) -> LuldParams {
        let close = self
            .closes
            .lookup(symbol, date)
            .filter(|c| (date - c.date).num_days() <= LULD_PREV_CLOSE_MAX_AGE_DAYS);
        LuldParams {
            prev_close: close.map(|c| c.price),
            // Not adjusted: the model checks it against the day's first print, the same guard
            // change % applies (`crate::quotes::split_guard`).
            prev_close_split_adjusted: close.is_some_and(|c| c.split_adjusted),
            listing_venue: self
                .assets
                .get(symbol)
                .and_then(|a| venue_code(&a.exchange))
                .map(str::to_string),
        }
    }
}

impl Core {
    fn new(closes: Arc<PrevCloses>, luld: Arc<dyn LuldInputs>) -> Self {
        let mut engine = ChartEngine::default();
        engine.set_luld_inputs(Some(luld));
        Core {
            engine,
            seq: 0,
            tape: HashMap::new(),
            chart_watch: HashMap::new(),
            last_price: HashMap::new(),
            quotes: QuoteBoard::with_closes(closes),
            pressure: PressureBoard::new(),
            pressure_cards: Vec::new(),
            rebuilding: false,
            unloaded: HashMap::new(),
            latest_trade_day: None,
            context: None,
            rocket: crate::rocket::RocketBoard::disabled(),
            zones: crate::zones::ZoneBoard::disabled(),
            mp5: crate::mp5_gate::Mp5Live::new(),
            hod: crate::hod::HodScanner::new(),
            pending: crate::pending::PendingBoard::new(),
            indicators: IndicatorRegistry::default(),
            chart_context: ContextRegistry::default(),
        }
    }

    /// Keeps the last [`TAPE_HISTORY`] tape rows of a symbol.
    pub(crate) fn record_tape(&mut self, symbol: &str, row: TapeEntry) {
        let ring = match self.tape.get_mut(symbol) {
            Some(r) => r,
            None => self.tape.entry(symbol.to_string()).or_default(),
        };
        if ring.len() == TAPE_HISTORY {
            ring.pop_front();
        }
        ring.push_back(row);
    }

    /// [`Core::record_tape`] of a tape increment not serialized yet (anything else is ignored).
    fn record_tape_update(&mut self, u: ChartUpdate) {
        let ChartUpdate::Tape(t) = &u else { return };
        let ring = match self.tape.get_mut(t.symbol.as_str()) {
            Some(r) => r,
            None => self.tape.entry(t.symbol.clone()).or_default(),
        };
        if ring.len() == TAPE_HISTORY {
            ring.pop_front();
        }
        ring.push_back(TapeEntry::Row(Box::new(u)));
    }
}

/// One row of a symbol's tape history: its wire JSON, or (a symbol no chart showed when it
/// printed) the increment itself, serialized only if a snapshot ever sends it. Every print of the
/// market used to be serialized here for a history that is read only when a chart opens the
/// symbol (low-latency program, 2026-12-01); the JSON a snapshot sends is the same bytes.
#[derive(Debug)]
pub(crate) enum TapeEntry {
    Json(String),
    Row(Box<ChartUpdate>),
}

impl TapeEntry {
    pub(crate) fn json(&self) -> String {
        match self {
            TapeEntry::Json(s) => s.clone(),
            TapeEntry::Row(u) => serde_json::to_string(u).expect("wire types serialize"),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            TapeEntry::Json(s) => s.capacity(),
            TapeEntry::Row(_) => std::mem::size_of::<ChartUpdate>(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderStatus {
    /// `starting`, `running`, `reconnecting` (live: link down, retrying), `no_data`,
    /// `not_configured`, `error`, `stopped`, `idle`.
    pub state: &'static str,
    pub detail: Option<String>,
}

pub(crate) struct Inner {
    /// Tests only: what [`Market::spike_facts`] returns for a symbol instead of reading the
    /// engine. The engine keeps no print outside a session, and the alerts task judges a notice's
    /// age by the wall clock, so an end-to-end test that printed at "now" passed only on weekdays
    /// 04:00-20:00 ET (B3's first test failed on Saturday 2026-11-28).
    #[cfg(test)]
    spike_facts_for_tests: Mutex<HashMap<String, crate::alerts::spike::Facts>>,
    mode: ClockMode,
    /// What is being replayed. Behind a lock because a day switch replaces it (on
    /// [`FeedItem::Source`]); readers clone the `Arc` out and never hold this lock while taking
    /// another one.
    info: Mutex<Option<Arc<ProviderInfo>>>,
    /// The archive's selectable days (replay mode with an archive; `None` for test sessions and
    /// live mode, which then offer no days).
    days: Option<DayCatalog>,
    status: Mutex<ProviderStatus>,
    pub(crate) core: Mutex<Core>,
    clock: Mutex<Option<ClockState>>,
    pub(crate) tx: broadcast::Sender<Arc<Outbound>>,
    control: Option<ReplayHandle>,
    /// The replay's quick "this stock" mode ([`ReplayScope`]); whole market when unset.
    scope: Mutex<ReplayScope>,
    /// Where the quick mode's choice is kept across restarts ([`Market::restore_scope`]).
    scope_file: std::sync::OnceLock<std::path::PathBuf>,
    bin: Price,
    band: PriceBand,
    /// The one paper account (single-user app). Never locked while `core` is held, or the other
    /// way round, so the two locks cannot deadlock.
    paper: Mutex<Broker>,
    /// What it finished, which no reset touches ([`crate::trade_log`]). Locked inside `paper`.
    trades: crate::trade_log::TradeLog,
    /// Beside it: the latest refusal, and part fills not broadcast yet ([`PaperDesk`]).
    paper_desk: Mutex<PaperDesk>,
    /// Where the account is kept across a restart (`crate::practice_state`), and its write lock.
    practice_file: std::sync::OnceLock<std::path::PathBuf>,
    /// The replay has not been opened since the start ([`Market::wake`]).
    asleep: AtomicBool,
    woken: tokio::sync::Notify,
    practice_writing: Mutex<()>,
    /// Quotes for the simulator's spread ([`Market::paper_submit`]). None: prints alone.
    paper_quotes: std::sync::OnceLock<crate::spread::QuoteSource>,
    /// The live market's order route when the owner picked his Alpaca paper account
    /// (crate::trading, docs/architecture/alpaca-paper.md). While set, chart orders go to Alpaca
    /// paper and this market's `paper.state` is Alpaca's; the simulator keeps matching silently
    /// and comes back as it was when the route is cleared. Never set on the replay market
    /// ([`Market::set_paper_route`] refuses): replay orders are never routed to a broker.
    paper_route: std::sync::RwLock<Option<alpaca_paper::Service>>,
    /// `assets.json` (name, exchange); empty when the file is missing. Replaced whole when the
    /// file changes ([`Market::refresh_archive_meta`]); readers clone the `Arc` and let go.
    assets: Mutex<Arc<HashMap<String, AssetMeta>>>,
    /// `daily-closes.json` indexed per symbol; empty when the file is missing (change % then
    /// falls back to the open everywhere). Every rebuild's board starts from the current one, and
    /// a reload is handed to the running board too.
    closes: Mutex<Arc<PrevCloses>>,
    /// Where those two files are, and how they looked when last read (`None` in tests that pass
    /// them in directly).
    meta_files: Option<MetaFiles>,
    /// `REPLAY_FOLLOW_LATEST`, and the latest ready day already seen (so a day is followed once,
    /// and a user who switches back to an older day is not dragged forward again).
    follow_latest: bool,
    latest_seen: Mutex<Option<NaiveDate>>,
    /// Connections that sent `quotes.subscribe`. While 0, the quotes task builds nothing.
    quote_subs: AtomicUsize,
    /// Connections that sent `pressure.subscribe`. While 0, no `pressure.update` is serialized.
    pressure_subs: AtomicUsize,
    /// `STOCK_CONTEXT` (`MarketConfig::stock_context`): every `Core` this market makes gets a
    /// context board.
    context_on: AtomicBool,
    /// The Halt watcher has ranked once: its gauges from then on are new (a push notice), not
    /// the board as found at start.
    pressure_primed: AtomicBool,
    detection_on: AtomicBool,
    detection_subs: AtomicUsize,
    pub(crate) detection: std::sync::OnceLock<Arc<crate::detection::Runtime>>,
    detection_published: Mutex<Option<(String, u64)>>,
    /// Acquired before core; orders off-core captures from publisher and ingest. Never held by
    /// a file writer, so serialization cannot overtake and discard an older drained transition.
    detection_delivery: Mutex<()>,
    detection_quiet_refs: Mutex<Arc<Vec<stock_context::QuietReference>>>,
    detection_directory: Mutex<Option<std::path::PathBuf>>,
    detection_error_recovery: AtomicBool,
    detection_link_down: AtomicBool,
    /// The last per-pillar readiness summary (`crate::context::Readiness`), taken on the evidence
    /// task and sent with every `ross` frame so an empty panel says why. A whole-market pass
    /// belongs nowhere near the publish path, so it is cached rather than computed per frame.
    pub(crate) readiness: Mutex<Option<crate::context::Readiness>>,
    /// Connections that sent `ross.subscribe`. While 0, no `ross.update` is serialized.
    ross_subs: AtomicUsize,
    /// The owner's favorites and what the last `favorites.update` carried (`crate::favorites`).
    /// Locked after the core lock, never before it.
    favorites: Mutex<crate::favorites::Board>,
    /// Connections that sent `favorites.subscribe`.
    favorites_subs: AtomicUsize,
    /// Top Gainers and Hot stocks Bull / Bear (`crate::movers`): the last ranking, the day lines the
    /// last update carried, the frames' generation. Locked after the core lock, never before it.
    movers: Mutex<crate::movers::Board>,
    /// Connections that sent `movers.subscribe`.
    movers_subs: AtomicUsize,
    /// The price-band candidate list the last `symbols.*` frame published (`crate::symbols`).
    /// Locked before core (inside `refresh_symbols`), never after it.
    symbols: Mutex<crate::symbols::Published>,
    /// Connections that sent `symbols.subscribe`.
    symbols_subs: AtomicUsize,
    /// Connections following each session's Top Gainers (`movers.session`), by kind index.
    movers_session_subs: [AtomicUsize; 4],
    /// `ROCKET_WATCH` and its policy: every `Core` this market makes gets a board built from them.
    rocket_on: AtomicBool,
    rocket_policy: Mutex<crate::rocket::Policy>,
    /// Connections that sent `rocket.subscribe`.
    rocket_subs: AtomicUsize,
    /// Connections subscribed to the HOD scanner (`hod.subscribe`).
    hod_subs: AtomicUsize,
    /// `ai.subscribe` connections (`crate::ai::panel`).
    ai_subs: AtomicUsize,
    /// The AI loop's training-row writer (`crate::ai::rows`), live b-good only.
    ai_rows: std::sync::OnceLock<crate::ai::rows::Writer>,
    /// The synced switch "Ross Panel: require a news catalyst" (`detectors."ross-require-news"`,
    /// default on; `crate::context::follow_news_switch`): which panel policy every context board
    /// runs, ross-panel-v1 (on) or ross-panel-v2 (news optional). Held here so a board built later
    /// (a replay seek, a day switch, a Detection Panel toggle) starts under the owner's choice.
    ross_news_required: AtomicBool,
    /// Connections subscribed to the News pending cards (`pending.subscribe`).
    pending_subs: AtomicUsize,
    /// The Opportunities list (`crate::opportunity`). Its own lock, a leaf.
    opportunities: crate::opportunity::Desk,
    /// Connections subscribed to the pre-open Watch cards (`prewatch.subscribe`).
    prewatch_subs: AtomicUsize,
    /// The body of the last `rocket.*` frame broadcast (an unchanged panel sends nothing).
    rocket_published: Mutex<Option<serde_json::Value>>,
    /// The Runners rows' day lines the last `rocket.update` carried (`crate::day_line`).
    rocket_lines: Mutex<crate::day_line::Published>,
    /// The Runners toasts' memory (`runners.event`, crate::time_marks): primed again whenever
    /// nobody is subscribed, so a first subscriber never gets the day's earlier rows.
    runner_events: Mutex<crate::time_marks::Events>,
    /// The Runners rows' automatic zones, recomputed once a minute per symbol
    /// (`crate::auto_zones`, the demand-zone mark).
    rocket_auto_zones: Mutex<crate::auto_zones::ZoneCache>,
    /// Live: the forward log (`crate::rocket::log`), set once at start.
    rocket_log: std::sync::OnceLock<Arc<crate::rocket::RocketLog>>,
    /// Wakes the rocket task (`Market::spawn_rocket_task`) when a print opens a new market
    /// second. Its own `Arc` so the task can wait on it holding only a weak reference to the
    /// market.
    rocket_wake: Arc<tokio::sync::Notify>,
    /// The market second (epoch s) of the newest applied print: the wake fires when it changes,
    /// once a second rather than once a print; a replay's rocket task also reads it as the
    /// market's "now" between clock frames. Not a plain running max: a seek resets it, and a
    /// replay print further back than a late arrival is followed down (`Market::wake_rocket`).
    rocket_print_sec: AtomicI64,
    /// Live: how far behind the wall the newest applied event was when the ingest applied it
    /// (wall at apply minus the reader's read time, ns; `i64::MIN` before the first).
    /// [`Market::ingest_lag_ms`].
    ingest_lag_ns: AtomicI64,
    /// The live latency budget's histograms (`crate::latency`), logged once a minute.
    pub(crate) latency: crate::latency::Budget,
    /// Profile reads and finished candle frames shared by the connections watching a chart
    /// (crate::profile_frames). Locked on its own, never while core is held.
    frame_cache: Mutex<crate::profile_frames::FrameCache>,
    /// When `clock` was last set, for `Market::decision_now` (live extrapolation).
    clock_set: Mutex<Option<std::time::Instant>>,
    /// A replay switched day: the `Reset` behind it loads that day's evidence.
    evidence_due: AtomicBool,
    /// The replay rebuild under way ([`ReplayLoading`]); always `None` live.
    loading: Mutex<Option<ReplayLoading>>,
    /// `VOLUME_SHELVES` (with `ROCKET_WATCH`): every `Core` gets an enabled `crate::zones` board.
    zones_on: AtomicBool,
    /// Live: the volume shelves' forward log (`ARCHIVE_ROOT/zones`), set once at start.
    zones_log: std::sync::OnceLock<Arc<crate::rocket::RocketLog>>,
    /// Bursts on: the archive the burst detector's ADV30 is read from, once a day
    /// (`crate::rocket::burst::facts`; read only, and only days before the one decided).
    burst_archive: std::sync::OnceLock<Archive>,
    /// Bursts on: the policy every Runners board built later gets ([`Market::new_rocket_board`]).
    /// A replay builds a new board on every seek and day switch (`FeedItem::Reset`), which would
    /// otherwise drop the detector after the first one.
    burst_policy: std::sync::OnceLock<crate::rocket::burst::BurstPolicy>,
    /// The archive the N1 shadow reads its daily facts from (`crate::n1_live::load_facts`).
    n1_archive: std::sync::OnceLock<Archive>,
    /// ec-1 on: every Runners board built later gets it ([`Market::new_rocket_board`]).
    early_climb_on: AtomicBool,
    /// The last facts table read, for the board a replay's seek builds. A leaf lock.
    early_facts: Mutex<Option<Arc<crate::n1_live::FactsTable>>>,
    /// Which stocks rang in the last hour (`crate::early_climb::Quiet`). A leaf lock.
    early_quiet: Mutex<crate::early_climb::Quiet>,
    /// The archive x-gap-1 / x-ctx-1 read their facts and ToD files from and write the
    /// session's ToD file to (`crate::gap_ctx`).
    gap_ctx_archive: std::sync::OnceLock<Archive>,
    /// The archive rw2-vwapr-1 / rw2-level-1 read their facts, ToD and presence files from and
    /// write the session's presence file to (`crate::rw2_live`).
    rw2_archive: std::sync::OnceLock<Archive>,
    /// The archive the HOD scanner reads its daily facts from and writes its ledger under.
    hod_archive: std::sync::OnceLock<Archive>,
    /// The archive rw-mp5-1 reads its table from and writes its day files under
    /// (`crate::mp5_gate`).
    mp5_archive: std::sync::OnceLock<Archive>,
    /// The archive research v2 b-good reads its inputs from and writes its time-of-day files to
    /// (`crate::bgood::load_inputs`, `crate::bgood::write_tod`).
    bgood_archive: std::sync::OnceLock<Archive>,
    /// The input-driven v2 detectors' readiness as of the last rocket pass
    /// (`crate::rocket::RocketBoard::readiness`), for `/api/health`. Its own small lock, never
    /// the core's: the container healthcheck reads it and must not wait on a busy pass.
    detector_readiness: Mutex<serde_json::Value>,
    /// The archive the Runners running entry's facts are read from, once a day
    /// (`crate::rocket::running::facts`); live and replay.
    running_archive: std::sync::OnceLock<Archive>,
    /// The day's cue transitions on the archive (`crate::oplog`, "Cue transitions"); live only.
    transition_log: std::sync::OnceLock<crate::oplog::DailyLog>,
    /// Live: the archive root whose notice ledger and journals a new context board reads back
    /// (`crate::notice_memory`, [`Market::init_notice_memory`]).
    notice_memory_root: std::sync::OnceLock<std::path::PathBuf>,
    /// Baseline observation/latency capture for the context panel (`crate::observe`): a bounded
    /// queue filled under the core lock and absorbed off it, with counted drops. Measurement
    /// scaffolding, not a latency claim.
    observations: crate::observe::ObservationSink,
    /// Shadow measurement capture (`crate::shadow`), set once at start when a context board
    /// exists. Filled under the core lock with a bounded `try_send`; folded and appended off it.
    pub(crate) shadow: std::sync::OnceLock<std::sync::Arc<crate::shadow::ShadowSink>>,
    /// The admission journal's bounded queue (`crate::admit`), set once at start for a live
    /// market with an archive to write into; `None` for replays and test sessions.
    ///
    /// What it is for: a restart has to be able to prove it replayed the same inputs in the same
    /// order this run admitted them, and a recording cannot answer that
    /// (`market_archive::admissions`). Filling it is one atomic and a bounded `try_send` under
    /// the core lock; a disk write never happens there.
    pub(crate) admissions: std::sync::OnceLock<Arc<crate::admit::AdmissionSink>>,
    /// Live with `LIVE_QUOTES=1`: the quote recording's recorder
    /// (`market_providers::alpaca_stream::quotes`), held only so a shutdown closes it cleanly.
    /// The market never reads quotes; nothing else touches it.
    pub(crate) quote_recorder: std::sync::OnceLock<market_providers::Recorder>,
    /// Live: the archive history this market loads from (`crate::history`); set once at start.
    pub(crate) history: std::sync::OnceLock<History>,
    /// With `STOCK_CONTEXT`: the archive evidence every context board is fed from
    /// (`crate::evidence`); set once at start.
    pub(crate) evidence: std::sync::OnceLock<crate::evidence::Evidence>,
    /// Live: the price alerts' input channel (`crate::alerts`), set once at start. Offered every
    /// eligible print, halt, resume and LULD change with `try_send`, never awaited.
    alerts: std::sync::OnceLock<Arc<crate::alerts::AlertSink>>,
    /// The alerts task's status lane (B1, [`Market::offer_status_first`]). Beside the sink, not
    /// in it: `AlertSink`'s field list is the contest referee's frozen hook contract.
    status_first: std::sync::OnceLock<tokio::sync::mpsc::Sender<crate::alerts::eval::Input>>,
    /// l-stack-1's day state (`crate::lstack`): every offered notice, in offer order. Its own
    /// small lock, taken only in [`Market::offer_notices`], never with the core's.
    lstack: Mutex<crate::lstack::LStack>,
    /// `INGEST_LANES`: the per-print boards and the stock context board on their own cores
    /// (`crate::lanes`, docs/perf/multicore-ingest.md); set once, before the ingest starts.
    pub(crate) lanes: std::sync::OnceLock<crate::lanes::Lanes>,
    /// The ingest's progress stamps and the watchdog's verdict (`crate::watchdog`).
    pub(crate) ingest_watch: crate::watchdog::IngestWatch,
    /// Benches only ([`Market::bench_freeze_clock`]): no wall-time extrapolation of the live
    /// clock, so a replayed decision does not depend on how long the bench took to get there.
    clock_frozen: AtomicBool,
    /// Benches only, with the clock frozen: the wall time since it was set, in the bench's own
    /// (virtual) time.
    bench_since_ns: AtomicI64,
}

/// The core, locked, with every lane's state checked in (`crate::lanes`): what every reader of
/// `Core` takes ([`Inner::core`]). Without lanes it is the plain lock.
pub(crate) struct CoreGuard<'a> {
    g: std::sync::MutexGuard<'a, Core>,
    lanes: Option<&'a crate::lanes::Lanes>,
}

impl Drop for CoreGuard<'_> {
    fn drop(&mut self) {
        if let Some(l) = self.lanes {
            l.release(&mut self.g);
        }
    }
}

impl std::ops::Deref for CoreGuard<'_> {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.g
    }
}

impl std::ops::DerefMut for CoreGuard<'_> {
    fn deref_mut(&mut self) -> &mut Core {
        &mut self.g
    }
}

/// The lanes held without the core lock (`Market::apply` running an unusual item through the
/// single-threaded code, which takes the lock itself, as often as it needs).
struct LaneHold<'a>(&'a Inner, &'a crate::lanes::Lanes);

impl Drop for LaneHold<'_> {
    fn drop(&mut self) {
        let mut g = self.0.core.lock().expect("core lock");
        self.1.release(&mut g);
    }
}

impl Inner {
    /// Locks the core for a reader: with lanes, first holds them, so every field is the state
    /// the single-threaded ingest would have at this point (`crate::lanes`, "Readers").
    /// `#[track_caller]`: a hold that cannot complete names the line that took it
    /// (`Lanes::diagnostics`).
    #[track_caller]
    pub(crate) fn core(&self) -> CoreGuard<'_> {
        let at = std::panic::Location::caller();
        let mut g = self.core.lock().expect("core lock");
        let lanes = self.lanes.get();
        if let Some(l) = lanes {
            l.hold(&mut g, at);
        }
        CoreGuard { g, lanes }
    }

    #[track_caller]
    fn hold_lanes(&self) -> Option<LaneHold<'_>> {
        let at = std::panic::Location::caller();
        let l = self.lanes.get()?;
        let mut g = self.core.lock().expect("core lock");
        l.hold(&mut g, at);
        Some(LaneHold(self, l))
    }
}

/// What the market reads from the archive besides the replayed day itself: the root's optional
/// `assets.json` and `daily-closes.json`, and the catalog of days a replay can switch to. Grouped
/// because they share a lifecycle (read at startup from one archive root, the two files re-read
/// when they change; tests pass them empty).
#[derive(Default)]
struct ArchiveMeta {
    assets: HashMap<String, AssetMeta>,
    closes: Arc<PrevCloses>,
    days: Option<DayCatalog>,
    files: Option<MetaFiles>,
    follow_latest: bool,
}

/// A file's identity for change detection: a rewrite (the maintainer's temp file + rename)
/// changes the length or the mtime. A missing file is `(0, None)`.
type FileStamp = (u64, Option<std::time::SystemTime>);

fn file_stamp(path: &std::path::Path) -> FileStamp {
    std::fs::metadata(path)
        .map(|m| (m.len(), m.modified().ok()))
        .unwrap_or((0, None))
}

/// The archive root's `assets.json`, `daily-closes.json` and the corporate-actions ledger (the
/// splits the previous closes are adjusted by) as last read. The archive maintainer
/// (`swimport maintain`, a separate process) rewrites them after every session; checking costs
/// two `stat`s, and a file is re-read only when its stamp moved.
struct MetaFiles {
    archive: Archive,
    /// `[assets, closes, corporate-actions ledger]`.
    stamps: Mutex<[FileStamp; 3]>,
}

impl MetaFiles {
    /// Stamps taken BEFORE the first read: a rewrite between the stamp and the read is then seen
    /// as a change on the next check (one extra reload) rather than missed.
    fn new(archive: Archive) -> Self {
        let stamps = [
            file_stamp(&archive.assets_path()),
            file_stamp(&archive.daily_closes_path()),
            file_stamp(&ledger_path(&archive)),
        ];
        MetaFiles {
            archive,
            stamps: Mutex::new(stamps),
        }
    }

    /// Which files changed since the last call: `[assets, closes, ledger]`.
    fn changed(&self) -> [bool; 3] {
        let now = [
            file_stamp(&self.archive.assets_path()),
            file_stamp(&self.archive.daily_closes_path()),
            file_stamp(&ledger_path(&self.archive)),
        ];
        let mut last = self.stamps.lock().expect("meta stamps lock");
        let out = [now[0] != last[0], now[1] != last[1], now[2] != last[2]];
        *last = now;
        out
    }
}

/// Shared market state; cheap to clone.
#[derive(Clone)]
pub struct Market(pub(crate) Arc<Inner>);

/// The `replay.clock` message.
#[derive(Serialize)]
struct ClockMessage<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    clock: &'a ClockInfo,
    /// A replay's mode ([`ReplayScope`], `replay.scope.v1`): `"chart"` or `"market"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'static str>,
    /// A seek or day switch still rebuilding ([`ReplayLoading`]); absent once it is done.
    #[serde(skip_serializing_if = "Option::is_none")]
    loading: Option<ReplayLoading>,
}

/// Where a replay's running rebuild is headed: `loading` in `replay.clock` and in
/// `GET /api/replay/state`. A whole-market day takes minutes to rebuild, and until its closing
/// `Clock` the visible clock deliberately stays on the old instant, so without this the replay
/// read as running, at the old time, on every client but the one that asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ReplayLoading {
    /// The day being rebuilt, `YYYY-MM-DD`.
    day: Option<String>,
    /// The instant it will be at, epoch ms.
    to: i64,
    #[serde(skip)]
    target: UnixNanos,
}

/// A snapshot's session schedule (`sessions.v1`) extended to the market clock's trading date
/// and the next one. The engine's schedule covers the dates its candles span, so a symbol with
/// none yet today (the empty chart a symbol gets before its first print or history load, or one
/// whose last candles are from an earlier day) carried no schedule for the day its increments
/// then fill: an early close there read as the fixed 09:30-16:00 all day, and the regular-hours
/// candles stopped lining up with the server's indicators. Unchanged when it already reaches
/// that date (or a later one: a weekend's next trading date).
pub fn schedule_through(
    sessions: Vec<chart_engine::wire::SessionInfo>,
    now: UnixNanos,
) -> Vec<chart_engine::wire::SessionInfo> {
    let today = market_events::session::trading_date(now);
    let date_of = |s: &chart_engine::wire::SessionInfo| {
        s.id.split('/')
            .next()
            .and_then(|d| d.parse::<NaiveDate>().ok())
    };
    if sessions.iter().filter_map(date_of).any(|d| d >= today) {
        return sessions;
    }
    let mut dates: Vec<NaiveDate> = sessions.iter().filter_map(date_of).collect();
    dates.push(today);
    chart_engine::session_schedule(dates.into_iter(), None)
}

pub fn clock_info(c: &ClockState) -> ClockInfo {
    ClockInfo {
        mode: c.mode.as_str().to_string(),
        now: c.now.millis(),
        now_ns: Some(c.now.0),
        speed: c.speed.as_wire(),
        playing: c.playing,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SnapshotError {
    UnknownSymbol,
    /// Known, but its latest price is outside the candidate band (or it has not traded yet).
    OutsidePriceBand,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ControlError {
    NotReplay,
    BadRequest(String),
    /// `day`: not one of the archive's replayable days ([`DayCatalog`]). Nothing changed.
    UnknownDay(String),
    /// The driver refused the command (e.g. the day's files could not be opened). Nothing changed.
    Rejected(String),
    Failed(String),
}

/// What a slot's `chart.snapshot` leaves out; the default is the frame every client used to get.
#[derive(Clone, Copy, Debug, Default)]
pub struct SnapshotShape {
    /// `wire.compact.v1` (crate::wire_compact).
    pub compact: bool,
    /// The slot takes no trade rows (`tape: false`, crate::chart_flow).
    pub no_tape: bool,
}

pub struct SnapshotOut {
    pub seq: u64,
    pub json: String,
    pub tape: Vec<String>,
    /// The slot's `chart.indicators` at the same seq, when it asked for studies.
    pub indicators: Option<String>,
}

fn mode_of(cfg: &ProviderConfig) -> ClockMode {
    match cfg.mode {
        MarketDataMode::Replay => ClockMode::Replay,
        MarketDataMode::Live => ClockMode::Live,
    }
}

/// No provider has supplied a run clock yet. Use its configured replay instant (or ET day
/// start) and actual admission now for live; never create a fictitious 1970 interruption.
fn unavailable_detection_clock(cfg: &MarketConfig, mode: ClockMode) -> UnixNanos {
    if mode == ClockMode::Live {
        return UnixNanos(crate::observe::wall_now());
    }
    let day = cfg
        .provider
        .day
        .unwrap_or_else(|| Utc::now().with_timezone(&New_York).date_naive());
    let time = cfg
        .provider
        .start_et
        .unwrap_or_else(|| chrono::NaiveTime::from_hms_opt(4, 0, 0).expect("valid hour"));
    market_events::session::et_instant(day, time)
        .or_else(|| market_events::session::et(day, 4, 0, 0, 0))
        .unwrap_or_else(|| UnixNanos(crate::observe::wall_now()))
}

/// The Practice page's quick "this stock" mode (`replay.control {action: "scope"}`, owner
/// 2026-12-03: "clicking the play button takes a long time for things to start happening").
///
/// A whole-market day switch rebuilds every symbol's day up to the start time before anything
/// moves: measured 2026-12-03, ~45 s for an imported day and ~3 min for a recorded one on a
/// desktop, minutes more in production, and whole-market play at the open runs at about real
/// time whatever speed is asked, so no background catch-up could join a replay already playing
/// at 10x. Scoped, the replay reads only the stocks on the charts ([`market_replay::Scope`]), so
/// a day switch, a seek or a new stock rebuilds in milliseconds and Play moves at once. What it
/// costs is the market-wide panels: they see only the scoped stocks.
///
/// The scope follows the charts: a chart that asks for a stock of the day outside the scope gets
/// an empty chart at once, the scope grows by that stock (one `Scope` command), and the rebuild's
/// closing resync sends the real one. A rescope of the same day keeps the paper account (time
/// did not move, the scoped stocks' tape is the same); a day switch still resets it.
/// `welcome.features`: the replay takes `replay.control {action: "scope"}` and names its mode in
/// `replay.clock` ([`ReplayScope`]).
pub const SCOPE_FEATURE: &str = "replay.scope.v1";

#[derive(Default)]
struct ReplayScope {
    /// The stocks the replay reads; `None` = the whole market.
    symbols: Option<Arc<BTreeSet<String>>>,
    /// Stocks a chart asked for that the scope does not read yet (each asked once).
    asked: BTreeSet<String>,
    /// The `Reset` behind a same-day rescope's `Source`: the paper account stays.
    keep_paper: bool,
}

impl Market {
    fn build(
        mode: ClockMode,
        info: Option<ProviderInfo>,
        status: ProviderStatus,
        control: Option<ReplayHandle>,
        band: PriceBand,
        meta: ArchiveMeta,
    ) -> Self {
        let ArchiveMeta {
            assets,
            closes,
            days,
            files,
            follow_latest,
        } = meta;
        let latest_seen = days
            .as_ref()
            .filter(|_| follow_latest)
            .and_then(|d| d.list().last().map(|e| e.day));
        let assets = Arc::new(assets);
        let luld = LuldMeta::shared(assets.clone(), closes.clone());
        let market = Market(Arc::new(Inner {
            #[cfg(test)]
            spike_facts_for_tests: Mutex::new(HashMap::new()),
            mode,
            info: Mutex::new(info.map(Arc::new)),
            days,
            status: Mutex::new(status),
            core: Mutex::new(Core::new(closes.clone(), luld)),
            clock: Mutex::new(None),
            tx: broadcast::channel(BROADCAST_CAPACITY).0,
            control,
            scope: Mutex::new(ReplayScope::default()),
            scope_file: std::sync::OnceLock::new(),
            bin: ChartEngine::default().config().profile_bin,
            band,
            paper: Mutex::new(Broker::new()),
            trades: crate::trade_log::TradeLog::default(),
            paper_desk: Mutex::new(PaperDesk::default()),
            practice_file: std::sync::OnceLock::new(),
            asleep: AtomicBool::new(false),
            woken: tokio::sync::Notify::new(),
            practice_writing: Mutex::new(()),
            paper_quotes: std::sync::OnceLock::new(),
            paper_route: std::sync::RwLock::new(None),
            assets: Mutex::new(assets),
            closes: Mutex::new(closes),
            meta_files: files,
            follow_latest,
            latest_seen: Mutex::new(latest_seen),
            quote_subs: AtomicUsize::new(0),
            pressure_subs: AtomicUsize::new(0),
            context_on: AtomicBool::new(false),
            pressure_primed: AtomicBool::new(false),
            detection_on: AtomicBool::new(false),
            detection_subs: AtomicUsize::new(0),
            detection: std::sync::OnceLock::new(),
            detection_published: Mutex::new(None),
            detection_delivery: Mutex::new(()),
            detection_quiet_refs: Mutex::new(Arc::new(Vec::new())),
            detection_directory: Mutex::new(None),
            detection_error_recovery: AtomicBool::new(false),
            detection_link_down: AtomicBool::new(false),
            readiness: Mutex::new(None),
            ross_subs: AtomicUsize::new(0),
            favorites: Mutex::new(crate::favorites::Board::default()),
            favorites_subs: AtomicUsize::new(0),
            movers: Mutex::new(crate::movers::Board::default()),
            movers_subs: AtomicUsize::new(0),
            symbols: Mutex::new(crate::symbols::Published::default()),
            symbols_subs: AtomicUsize::new(0),
            movers_session_subs: Default::default(),
            rocket_on: AtomicBool::new(true),
            rocket_policy: Mutex::new(crate::rocket::Policy::default()),
            rocket_subs: AtomicUsize::new(0),
            hod_subs: AtomicUsize::new(0),
            ai_subs: AtomicUsize::new(0),
            ai_rows: std::sync::OnceLock::new(),
            ross_news_required: AtomicBool::new(true),
            pending_subs: AtomicUsize::new(0),
            opportunities: crate::opportunity::Desk::default(),
            prewatch_subs: AtomicUsize::new(0),
            rocket_published: Mutex::new(None),
            rocket_lines: Mutex::new(crate::day_line::Published::default()),
            runner_events: Mutex::new(crate::time_marks::Events::default()),
            rocket_auto_zones: Mutex::new(crate::auto_zones::ZoneCache::default()),
            rocket_log: std::sync::OnceLock::new(),
            rocket_wake: Arc::new(tokio::sync::Notify::new()),
            rocket_print_sec: AtomicI64::new(i64::MIN),
            ingest_lag_ns: AtomicI64::new(i64::MIN),
            latency: crate::latency::Budget::default(),
            frame_cache: Mutex::new(crate::profile_frames::FrameCache::default()),
            clock_set: Mutex::new(None),
            evidence_due: AtomicBool::new(false),
            loading: Mutex::new(None),
            zones_on: AtomicBool::new(true),
            zones_log: std::sync::OnceLock::new(),
            burst_archive: std::sync::OnceLock::new(),
            burst_policy: std::sync::OnceLock::new(),
            n1_archive: std::sync::OnceLock::new(),
            early_climb_on: AtomicBool::new(false),
            early_facts: Mutex::default(),
            early_quiet: Mutex::default(),
            gap_ctx_archive: std::sync::OnceLock::new(),
            rw2_archive: std::sync::OnceLock::new(),
            hod_archive: std::sync::OnceLock::new(),
            mp5_archive: std::sync::OnceLock::new(),
            bgood_archive: std::sync::OnceLock::new(),
            detector_readiness: Mutex::new(serde_json::Value::Object(Default::default())),
            running_archive: std::sync::OnceLock::new(),
            transition_log: std::sync::OnceLock::new(),
            notice_memory_root: std::sync::OnceLock::new(),
            observations: crate::observe::ObservationSink::new(crate::observe::QUEUE_CAPACITY),
            admissions: std::sync::OnceLock::new(),
            quote_recorder: std::sync::OnceLock::new(),
            shadow: std::sync::OnceLock::new(),
            history: std::sync::OnceLock::new(),
            evidence: std::sync::OnceLock::new(),
            alerts: std::sync::OnceLock::new(),
            status_first: std::sync::OnceLock::new(),
            lstack: Mutex::new(crate::lstack::LStack::new()),
            lanes: std::sync::OnceLock::new(),
            ingest_watch: Default::default(),
            clock_frozen: AtomicBool::new(false),
            bench_since_ns: AtomicI64::new(0),
        }));
        let board = market.new_context_board();
        let rocket = market.new_rocket_board();
        {
            let mut core = market.0.core();
            core.context = board;
            core.rocket = rocket;
            core.zones = market.new_zone_board();
        }
        market
    }

    /// A fresh volume-shelf board (`crate::zones`) for a new `Core`: off with `ROCKET_WATCH=0`
    /// or `VOLUME_SHELVES=0` (the shelves ride in the Runners frame).
    fn new_zone_board(&self) -> crate::zones::ZoneBoard {
        let mut z = crate::zones::ZoneBoard::new(
            self.0.rocket_on.load(Ordering::Relaxed) && self.0.zones_on.load(Ordering::Relaxed),
        );
        // The Runners "Run +20%" entry fires within seconds (crate::zones, "Early fire").
        z.set_early(true);
        z
    }

    /// Turns the volume shelves on or off from now (production reads `VOLUME_SHELVES` once at
    /// start; tests). Rebuilds the board: its state starts over.
    pub fn set_volume_shelves(&self, on: bool) {
        self.0.zones_on.store(on, Ordering::Relaxed);
        let board = self.new_zone_board();
        self.0.core().zones = board;
    }

    /// Live: opens the volume shelves' forward log in `dir` (`ARCHIVE_ROOT/zones`), prunes it to
    /// the archive's retention window and reads today's keys back, so a restart logs nothing
    /// twice (`crate::zones`, "After a restart").
    pub fn init_zones_log(&self, dir: std::path::PathBuf, retention_days: u32, now: UnixNanos) {
        let log = Arc::new(crate::rocket::RocketLog::new(dir, retention_days));
        let today = market_events::session::trading_date(now);
        log.prune(today);
        let keys = crate::zones::logged_keys(log.dir(), today);
        tracing::info!(dir = %log.dir().display(), logged = keys.len(), "volume shelves: forward log opened");
        let mut core = self.0.core();
        if !core.zones.enabled() {
            return;
        }
        core.zones.enable_log(keys);
        drop(core);
        let _ = self.0.zones_log.set(log);
    }

    /// A fresh Rocket watch board (`crate::rocket`) for a new `Core`: off with `ROCKET_WATCH=0`.
    fn new_rocket_board(&self) -> crate::rocket::RocketBoard {
        if !self.0.rocket_on.load(Ordering::Relaxed) {
            return crate::rocket::RocketBoard::disabled();
        }
        let policy = self.0.rocket_policy.lock().expect("rocket policy").clone();
        let scorer = crate::rocket::production_scorer(policy.scorer);
        let mut board = crate::rocket::RocketBoard::new(true, Arc::from(scorer), policy);
        if let Some(burst) = self.0.burst_policy.get() {
            board.enable_burst(burst.clone());
        }
        if self.0.early_climb_on.load(Ordering::Relaxed) {
            board.enable_early_climb();
            let kept = self.0.early_facts.lock().expect("early facts").clone();
            if let Some(table) = kept {
                board.keep_early_climb_facts(table);
            }
        }
        board
    }

    /// Turns Rocket watch on or off with a policy from now (production reads `ROCKET_WATCH` once
    /// at start; tests). Rebuilds the board: its state starts over.
    pub fn set_rocket_watch(&self, on: bool, policy: crate::rocket::Policy) {
        self.0.rocket_on.store(on, Ordering::Relaxed);
        *self.0.rocket_policy.lock().expect("rocket policy") = policy;
        let board = self.new_rocket_board();
        let zones = self.new_zone_board();
        {
            let mut core = self.0.core();
            core.rocket = board;
            core.zones = zones;
        }
        *self.0.rocket_published.lock().expect("rocket published") = None;
        *self.0.rocket_lines.lock().expect("rocket lines") = Default::default();
    }

    /// Turns on the buying-burst detector on the Runners board (`crate::rocket::burst`), with
    /// `archive` for its daily ADV30, and on every board built after it (a replay's seeks). Call
    /// after `set_rocket_watch` (which rebuilds the board) and, live, before `init_rocket_log`
    /// (which restores today's burst rows into it).
    ///
    /// The replay market runs it too (practice parity, owner 2026-11-23), with no file writes:
    /// the forward log is `init_rocket_log`'s, which a replay never calls, so nothing restores
    /// into or appends to the archive, and ADV30 reads only the days before the replayed one. Its
    /// notices become practice frames (`Market::offer_practice`), never a push.
    /// Live: levels frames carry today's volume walls and the key-levels research's odds
    /// (`levels.odds.v1`, crate::level_odds). The replay market's frames stay as they were.
    pub fn enable_level_odds(&self) {
        self.0.core().chart_context.enable_odds();
    }

    pub fn enable_burst(
        &self,
        policy: crate::rocket::burst::BurstPolicy,
        archive: Option<Archive>,
    ) {
        if !policy.enabled || !self.0.rocket_on.load(Ordering::Relaxed) {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.burst_archive.set(a);
        }
        let _ = self.0.burst_policy.set(policy.clone());
        tracing::info!(
            mode = self.0.mode.as_str(),
            per_day = policy.per_day,
            threshold = policy.threshold,
            "buying bursts: detector on ({} {})",
            crate::rocket::burst::STRATEGY,
            crate::rocket::burst::VERSION
        );
        self.0.core().rocket.enable_burst(policy);
    }

    /// Live: turns on the N1 shadow detector (`crate::n1_live`) with `archive` for its daily
    /// facts. Call after `set_rocket_watch` (which rebuilds the board). A replay never calls
    /// this: N1 is a live-market shadow alert.
    pub fn enable_n1(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.n1_archive.set(a);
        }
        tracing::info!(
            config = crate::n1_live::logic::CONFIG,
            "n1 shadow: detector on (Engine A T2-c6 entrant N1, shadow beside production; N1_LIVE=0 turns it off)"
        );
        self.0.core().rocket.enable_n1();
    }

    /// Turns on ec-1 (`crate::early_climb`), live and replay, on this Runners board and on every
    /// board built after it (a replay's seeks), with `archive` for the daily facts it shares with
    /// N1. Call after `set_rocket_watch`. The replay's notices are practice frames.
    pub fn enable_early_climb(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.n1_archive.set(a);
        }
        self.0.early_climb_on.store(true, Ordering::Relaxed);
        tracing::info!(
            mode = self.0.mode.as_str(),
            version = crate::early_climb::VERSION,
            "ec-1: detector on (early climb; EARLY_CLIMB=0 turns it off, the detectors switch holds its notices)"
        );
        self.0.core().rocket.enable_early_climb();
    }

    /// Live: turns on Engine A T2-c4's additions (`crate::c4_live`) with `archive` for the daily
    /// facts F1u shares with N1. Call after `set_rocket_watch`. A replay never calls this.
    pub fn enable_c4(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.n1_archive.set(a);
        }
        tracing::info!(
            config = crate::c4_live::logic::CONFIG,
            "c4: Engine A T2-c4 on (F1u, HALT add-on 09:30-11:30 ET, POST<1 prune; C4_LIVE=0 turns it off)"
        );
        self.0.core().rocket.enable_c4();
    }

    /// Live: turns on research v2's x-halt-1 (`crate::xhalt_live`) with `archive` for the daily
    /// facts it shares with N1. Call after `set_rocket_watch`. A replay never calls this.
    pub fn enable_xhalt(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.n1_archive.set(a);
        }
        tracing::info!(
            config = crate::xhalt_live::logic::CONFIG,
            version = crate::xhalt_live::logic::VERSION,
            "x-halt-1: detector on (research v2 resumed-up after a halt; XHALT_LIVE=0 turns it off, the detectors switch holds its notices)"
        );
        self.0.core().rocket.enable_xhalt();
    }

    /// Live: turns on research v2's x-float-1 (`crate::xfloat_live`) with `archive` for the
    /// security types it reads from N1's facts table. Call after `set_rocket_watch`. A replay
    /// never calls this.
    pub fn enable_xfloat(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        if let Some(a) = archive {
            let _ = self.0.n1_archive.set(a);
        }
        let mut core = self.0.core();
        // Without the stock-context engine there is no float, and x-float-1 never fires.
        tracing::info!(
            config = crate::xfloat_live::logic::CONFIG,
            stock_context = core.context.is_some(),
            "x-float-1: detector on (research v2, beside production; XFLOAT_LIVE=0 turns it off, detectors.x-float-1 switches it at runtime)"
        );
        core.rocket.enable_xfloat();
    }

    /// Live: turns on the v2 finalists x-gap-1 / x-ctx-1 (`crate::gap_ctx`) with `archive` for
    /// their facts and ToD files. Call after `set_rocket_watch`. A replay never calls this.
    pub fn enable_gap_ctx(&self, archive: Archive) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        let _ = self.0.gap_ctx_archive.set(archive);
        tracing::info!(
            x_gap = crate::gap_ctx::logic::XGAP_CONFIG,
            x_ctx = crate::gap_ctx::logic::XCTX_CONFIG,
            "gap/ctx: v2 finalists x-gap-1 and x-ctx-1 on (switch them in the `detectors` settings; GAP_CTX_LIVE=0 removes them)"
        );
        self.0.core().rocket.enable_gap_ctx();
    }

    /// Whether each input-driven v2 detector sends today (`/api/health` `detectors`): as of the
    /// last rocket pass, keyed by detector id, `{}` when none is on (replay, `ROCKET_WATCH=0`).
    pub fn detector_readiness(&self) -> serde_json::Value {
        self.0
            .detector_readiness
            .lock()
            .expect("readiness lock")
            .clone()
    }

    /// Loads a trading date's x-gap / x-ctx table (`crate::gap_ctx::load_table`) on a blocking
    /// thread, then hands it to the board. Never under the core lock. The board decides the
    /// bars that waited for it at the next rocket pass (within a second).
    fn load_gap_ctx(&self, date: NaiveDate) {
        let Some(archive) = self.0.gap_ctx_archive.get().cloned() else {
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let table = crate::gap_ctx::load_table(&archive, date);
            tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "gap/ctx: table read");
            market.0.core().rocket.set_gap_ctx_table(table);
        });
    }

    /// Writes a finished session's ToD file (`crate::gap_ctx::write_tod`) on a blocking thread.
    fn write_gap_ctx_tod(&self, date: NaiveDate, v: serde_json::Value) {
        let Some(archive) = self.0.gap_ctx_archive.get().cloned() else {
            return;
        };
        std::thread::spawn(
            move || match crate::gap_ctx::write_tod(archive.root(), date, &v) {
                Ok(p) => {
                    tracing::info!(%date, path = %p.display(), "gap/ctx: session ToD file written")
                }
                Err(e) => {
                    tracing::warn!(%date, error = %e, "gap/ctx: session ToD file NOT written; the next 20 sessions read this one as absent")
                }
            },
        );
    }

    /// Live: turns on the v2 rework-2 finalists rw2-vwapr-1 / rw2-level-1 (`crate::rw2_live`)
    /// with `archive` for their facts, ToD and presence files. Call after `set_rocket_watch`. A
    /// replay never calls this.
    pub fn enable_rw2(&self, archive: Archive) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        let _ = self.0.rw2_archive.set(archive);
        tracing::info!(
            vwapr = crate::rw2_live::logic::VWAPR_CONFIG,
            level = crate::rw2_live::logic::LEVEL_CONFIG,
            "rw2: v2 finalists rw2-vwapr-1 and rw2-level-1 on (switch them in the `detectors` settings; RW2_LIVE=0 removes them)"
        );
        self.0.core().rocket.enable_rw2();
    }

    /// Turns on the HOD Momentum scanner (`crate::hod`) with `archive` for its daily facts and,
    /// live, its ledger. Call after `set_rocket_watch` (it ticks on the Runners board's clock).
    pub fn enable_hod(&self, archive: Archive) {
        if !self.0.rocket_on.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.0.hod_archive.set(archive);
        let mut core = self.0.core();
        core.hod.enable();
        tracing::info!(
            policy = core.hod.policy().id.as_str(),
            version = core.hod.policy().version,
            "hod: HOD Momentum scanner on (rows to the HOD panel only; `detectors` -> hod-1 holds it; HOD_SCANNER=0 removes it)"
        );
    }

    /// The `detectors."hod-1"` runtime switch (`crate::hod::follow`).
    pub fn set_hod_runtime_on(&self, on: bool) {
        let mut core = self.0.core();
        if core.hod.enabled() {
            tracing::info!(on, "hod: runtime switch");
        }
        core.hod.set_runtime_on(on);
    }

    /// The `detectors."ross-require-news"` switch (`crate::context::follow_news_switch`): the
    /// running board takes the matching panel policy now and decides every symbol again at the
    /// next 15 s barrier; boards built later start under it.
    pub fn set_ross_news_required(&self, required: bool) {
        let before = self.0.ross_news_required.swap(required, Ordering::Relaxed);
        let mut core = self.0.core();
        let changed = core
            .context
            .as_mut()
            .is_some_and(|cx| cx.set_news_required(required));
        if changed || before != required {
            tracing::info!(
                required,
                panel_policy = if required {
                    "ross-panel-v1"
                } else {
                    "ross-panel-v2"
                },
                "ross: news catalyst {} for the Ross Panel (synced switch ross-require-news)",
                if required { "required" } else { "optional" }
            );
        }
    }

    /// Whether the Ross Panel requires a news catalyst (the synced switch).
    pub fn ross_news_required(&self) -> bool {
        self.0.ross_news_required.load(Ordering::Relaxed)
    }

    /// Live: turns on the News pending cards (`crate::pending`) in the market's band. Call after
    /// `set_rocket_watch` (they tick on the Runners board's clock). A replay never calls this.
    pub fn enable_pending(&self, grace_secs: i64) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        let band = (self.0.band.min.to_f64(), self.0.band.max.to_f64());
        self.0.core().pending.enable(band, grace_secs);
        tracing::info!(
            band_min = band.0,
            band_max = band.1,
            grace_secs,
            "pending: News pending cards on (pending.subscribe; PENDING_CARD=0 removes them)"
        );
    }

    /// Live: turns on the pre-open Watch cards (`crate::prewatch`). Call after `enable_gap_ctx`
    /// (P5 comes from its facts table). A replay never calls this.
    pub fn enable_prewatch(&self) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        let mut core = self.0.core();
        core.rocket.enable_prewatch();
        if core.rocket.prewatch().enabled() {
            tracing::info!(
                stock_context = core.context.is_some(),
                "prewatch: pre-open Watch cards on (prewatch.subscribe; PREWATCH=0 removes them)"
            );
        } else {
            tracing::info!("prewatch: off (needs GAP_CTX_LIVE)");
        }
    }

    /// The pre-open Watch cards as a `prewatch.snapshot` frame.
    pub fn prewatch_snapshot(&self) -> String {
        self.0.core().rocket.prewatch().snapshot_frame()
    }

    pub fn prewatch_subscribe(&self) -> PrewatchGuard {
        self.0.prewatch_subs.fetch_add(1, Ordering::Relaxed);
        PrewatchGuard(self.0.clone())
    }

    /// Broadcasts a `prewatch.snapshot` to its subscribers (none: dropped; a later subscriber
    /// gets the snapshot on subscribing).
    pub(crate) fn prewatch_publish(&self, frame: Option<String>) {
        if let Some(frame) = frame
            && self.0.prewatch_subs.load(Ordering::Relaxed) > 0
        {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Prewatch(frame),
            }));
        }
    }

    pub fn opportunities(&self) -> &crate::opportunity::Desk {
        &self.0.opportunities
    }

    pub(crate) fn downgrade(&self) -> WeakMarket {
        WeakMarket(Arc::downgrade(&self.0))
    }

    /// The Opportunities list as an `opportunities.snapshot` frame.
    pub fn opportunities_snapshot(&self) -> String {
        self.0.opportunities.snapshot_frame(self.clock_ns())
    }

    pub fn opportunities_subscribe(&self) -> OpportunitiesGuard {
        self.0.opportunities.subs.fetch_add(1, Ordering::Relaxed);
        OpportunitiesGuard(self.0.clone())
    }

    pub(crate) fn opportunities_publish(&self, frame: String) {
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq: 0,
            kind: OutKind::Opportunities(frame),
        }));
    }

    /// This market's own time, epoch ns; 0 before any clock.
    pub(crate) fn clock_ns(&self) -> i64 {
        self.clock().map_or(0, |c| c.now.0)
    }

    pub(crate) fn is_fund(&self, symbol: &str) -> bool {
        self.assets()
            .get(symbol)
            .is_some_and(|a| market_events::universe::is_fund_name(&a.name))
    }

    /// What `crate::opportunity` asks of the tape at `at_ns`: the dollars traded in the five
    /// minutes before, and the lowest print of the ten.
    pub(crate) fn dip_facts(&self, symbol: &str, at_ns: i64) -> (f64, Option<f64>) {
        use market_providers::dip::{BASE_NS, VOLUME_NS};
        let core = self.0.core();
        let window = |ns: i64| {
            core.engine
                .trade_window(symbol, UnixNanos(at_ns - ns), UnixNanos(at_ns))
        };
        (
            window(VOLUME_NS).map_or(0.0, |w| w.dollars),
            window(BASE_NS).and_then(|w| w.low).map(|p| p.to_f64()),
        )
    }

    /// `GET /api/trade-check`: the spread and the last five minutes' trading of `symbol` at this
    /// market's own clock, and what they say ([`market_providers::dip::tradable`]).
    pub async fn trade_check(&self, symbol: &str) -> Value {
        use market_providers::dip;
        let at = self.clock_ns();
        let (shares, dollars) = {
            let core = self.0.core();
            core.engine
                .trade_window(symbol, UnixNanos(at - dip::VOLUME_NS), UnixNanos(at))
                .map_or((0, 0.0), |w| (w.shares, w.dollars))
        };
        let bp = match self.0.paper_quotes.get() {
            Some(q) => q.spread_at(symbol, at).await.bp(),
            None => None,
        };
        json!({
            "symbol": symbol, "tradable": dip::tradable(bp, dollars), "spreadBp": bp,
            "shares5m": shares, "dollars5m": dollars.round(),
            "maxSpreadBp": dip::MAX_SPREAD_BP, "minDollars5m": dip::MIN_DOLLARS_5M,
        })
    }

    /// The News pending cards as a `pending.snapshot` frame.
    pub fn pending_snapshot(&self) -> String {
        self.0.core().pending.snapshot_frame()
    }

    pub fn pending_subscribe(&self) -> PendingGuard {
        self.0.pending_subs.fetch_add(1, Ordering::Relaxed);
        PendingGuard(self.0.clone())
    }

    /// Broadcasts a `pending.update` to its subscribers (none subscribed: dropped; a later
    /// subscriber gets the snapshot, which holds every card).
    pub(crate) fn pending_publish(&self, frame: Option<String>) {
        if let Some(frame) = frame
            && self.0.pending_subs.load(Ordering::Relaxed) > 0
        {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Pending(frame),
            }));
        }
    }

    /// The HOD panel as a `hod.snapshot` frame.
    pub fn hod_snapshot(&self) -> String {
        self.0.core().hod.snapshot_frame()
    }

    /// The AI panel's whole frame now (`ai.panel`): live b-good's, or why there is none.
    pub fn ai_snapshot(&self) -> String {
        if self.0.mode != ClockMode::Live {
            return crate::ai::panel::unavailable("the AI panel is live only");
        }
        let core = self.0.core();
        match core.rocket.bgood() {
            Some(b) => b.panel_frame(),
            None => crate::ai::panel::unavailable("b-good is off on this server"),
        }
    }

    pub fn ai_subscribe(&self) -> AiGuard {
        self.0.ai_subs.fetch_add(1, Ordering::Relaxed);
        AiGuard(self.0.clone())
    }

    /// The AI panel's work after a tick (never under the core lock): rows to the writer, a
    /// finished day's picks file and the track record on blocking threads, the frame broadcast.
    fn ai_work(&self, w: crate::bgood::AiWork) {
        if let Some(f) = w.frame
            && self.0.ai_subs.load(Ordering::Relaxed) > 0
        {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Ai(f),
            }));
        }
        if let Some(wr) = self.0.ai_rows.get() {
            for (date, buf) in w.rows {
                wr.send(date, buf);
            }
        }
        let Some(archive) = self.0.bgood_archive.get().cloned() else {
            return;
        };
        let root = archive.root().to_path_buf();
        if w.day_picks.is_empty() && w.history_wanted.is_none() {
            return;
        }
        let market = self.clone();
        std::thread::spawn(move || {
            for (dir, date, cards) in w.day_picks {
                match crate::ai::panel::write_day(&dir(&root), &date, &cards) {
                    Ok(()) => {
                        tracing::info!(day = %date, picks = cards.len(), "ai: day's picks written")
                    }
                    Err(e) => {
                        tracing::warn!(day = %date, error = %e, "ai: day's picks NOT written")
                    }
                }
            }
            if let Some(before) = w.history_wanted {
                let h =
                    crate::ai::panel::load_history(&crate::ai::panel::panel_dir(&root), &before);
                tracing::info!(sessions = h.days.len(), "ai: track record read");
                market.0.core().rocket.set_ai_history(h);
            }
        });
    }

    pub fn hod_subscribe(&self) -> HodGuard {
        self.0.hod_subs.fetch_add(1, Ordering::Relaxed);
        HodGuard(self.0.clone())
    }

    /// What one decide step of the HOD scanner left to do off the lock: read the day's facts,
    /// append its ledger lines, broadcast its new rows.
    fn hod_work(&self, w: (Option<NaiveDate>, Vec<(NaiveDate, String)>, Option<String>)) {
        let (wanted, ledger, update) = w;
        if let Some(frame) = update
            && self.0.hod_subs.load(Ordering::Relaxed) > 0
        {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Hod(frame),
            }));
        }
        let Some(archive) = self.0.hod_archive.get().cloned() else {
            return;
        };
        // The ledger is what live showed: a replayed day never adds to it.
        if !ledger.is_empty() && self.0.mode == ClockMode::Live {
            let root = archive.root().to_path_buf();
            std::thread::spawn(move || {
                if let Err(e) = crate::hod::append_ledger(&root, &ledger) {
                    tracing::warn!(error = %e, lines = ledger.len(), "hod: ledger lines NOT written");
                }
            });
        }
        if let Some(date) = wanted {
            let market = self.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                let policy = crate::hod::Policy::shipped();
                let table = crate::hod::load_table(&archive, &policy, date);
                tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "hod: facts read");
                market.0.core().hod.set_table(table);
            });
        }
    }

    /// The replayed day's facts for the HOD scanner, before the rebuild that needs them. Blocking,
    /// like the evidence beside it: read on a thread, the first highs would be decided without.
    fn load_hod_facts(&self, day: Option<NaiveDate>) {
        let (Some(day), Some(archive)) = (day, self.0.hod_archive.get()) else {
            return;
        };
        if !self.0.core().hod.needs_table(day) {
            return;
        }
        let table = crate::hod::load_table(archive, &crate::hod::Policy::shipped(), day);
        self.0.core().hod.set_table(table);
    }

    /// Decides the new highs a replay's rebuild has run over, as the Runners pass (refused while
    /// rebuilding) would have at that second.
    fn tick_hod_rebuilding(core: &mut Core, ns: i64) {
        if !core.hod.due(ns) {
            return;
        }
        let Core {
            hod,
            quotes,
            context,
            ..
        } = core;
        hod.tick(ns, |s| crate::hod::Inputs {
            c1: quotes.get(s).and_then(|r| r.prev_close).map(|p| p.to_f64()),
            float: context.as_ref().and_then(|cx| cx.float_shares(s)),
            tod5_base: None,
        });
        hod.take_ledger();
    }

    /// Loads a trading date's rw2 table (`crate::rw2_live::load_table`) on a blocking thread,
    /// then hands it to the board. Never under the core lock.
    fn load_rw2(&self, date: NaiveDate) {
        let Some(archive) = self.0.rw2_archive.get().cloned() else {
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let table = crate::rw2_live::load_table(&archive, date);
            tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "rw2: table read");
            market.0.core().rocket.set_rw2_table(table);
        });
    }

    /// Writes a finished session's HI20 presence file (`crate::rw2_live::write_member`) on a
    /// blocking thread.
    fn write_rw2_member(&self, date: NaiveDate, v: serde_json::Value) {
        let Some(archive) = self.0.rw2_archive.get().cloned() else {
            return;
        };
        std::thread::spawn(
            move || match crate::rw2_live::write_member(archive.root(), date, &v) {
                Ok(p) => {
                    tracing::info!(%date, path = %p.display(), "rw2: session presence file written")
                }
                Err(e) => {
                    tracing::warn!(%date, error = %e, "rw2: session presence file NOT written; HI20 reads that session from the daily bar")
                }
            },
        );
    }

    /// Live with the Detection Panel: turns on rw-mp5-1's inputs (`crate::mp5_gate`): the
    /// per-bucket shares from every counted print, the 20:00 ET day file and the 03:30 ET table.
    /// The gate itself runs in the alerts task. Needs the Runners board's clock (`ROCKET_WATCH`).
    pub fn enable_mp5(&self, archive: Archive) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        let _ = self.0.mp5_archive.set(archive);
        tracing::info!(
            detector = crate::mp5_gate::logic::DETECTOR,
            config = crate::mp5_gate::logic::CONFIG_SHA256,
            "rw-mp5-1: Signals crossings gated (A-G9 in play or prior runner, 5 s B0 dedup); switch `detectors` -> rw-mp5-1"
        );
        self.0.core().mp5.enable();
    }

    /// The anti-spike guard's facts for a notice of `symbol` at `at_ns` (`crate::alerts::spike`):
    /// the lowest print of the last minute and the VWAP of the last five, both from the engine's
    /// retained prints up to and including `at_ns` (nothing later), the float from the
    /// stock-context engine and the session. Takes the core lock for one range walk over at most
    /// five minutes of one stock's prints, from the alerts task, never from ingest.
    pub fn spike_facts(&self, symbol: &str, at_ns: i64) -> crate::alerts::spike::Facts {
        use crate::alerts::spike::{LOW_WINDOW_NS, VWAP_WINDOW_NS};
        #[cfg(test)]
        if let Some(f) = self
            .0
            .spike_facts_for_tests
            .lock()
            .expect("test facts")
            .get(symbol)
        {
            return *f;
        }
        let to = UnixNanos(at_ns);
        let core = self.0.core();
        let low = core
            .engine
            .trade_window(symbol, UnixNanos(at_ns - LOW_WINDOW_NS), to)
            .and_then(|w| w.low)
            .map(|p| p.to_f64());
        let vwap = core
            .engine
            .trade_window(symbol, UnixNanos(at_ns - VWAP_WINDOW_NS), to)
            .filter(|w| w.covered)
            .and_then(|w| w.vwap());
        let float = core
            .context
            .as_ref()
            .and_then(|cx| cx.float_shares(symbol))
            .map(|f| f as f64);
        drop(core);
        let regular = market_events::classify(to)
            .is_some_and(|s| s.kind == market_events::SessionKind::Regular);
        crate::alerts::spike::Facts {
            low_60s: low,
            vwap_5m: vwap,
            float,
            regular,
        }
    }

    /// rw-mp5-1's G9 verdict on a crossing of `symbol` at `price` decided at `a_ns`, and the
    /// day's 04:00 ET (for the ledger's session). Takes the core lock for one lookup (at most
    /// 192 additions), from the alerts task, never from ingest.
    pub fn mp5_verdict(
        &self,
        symbol: &str,
        price: f64,
        a_ns: i64,
    ) -> (crate::mp5_gate::Verdict, Option<i64>) {
        let v = self.0.core().mp5.verdict(symbol, price, a_ns);
        let t0 = crate::mp5_gate::day_of(market_events::session::trading_date(
            market_events::UnixNanos(a_ns),
        ))
        .map(|d| d.t0);
        (v, t0)
    }

    /// Reads rw-mp5-1's table for `date` (`crate::mp5_gate::load_table`, which may rebuild
    /// missing baseline days from the archive's tape: minutes, so never under the lock) on a
    /// blocking thread, then hands it to the core.
    fn load_mp5_table(&self, date: NaiveDate) {
        let Some(archive) = self.0.mp5_archive.get().cloned() else {
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let table = crate::mp5_gate::load_table(&archive, date);
            tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "rw-mp5-1: table read");
            market.0.core().mp5.set_table(std::sync::Arc::new(table));
        });
    }

    /// Writes a finished day's bucket figures (`crate::mp5_gate::write_day`) on a blocking thread.
    fn write_mp5_day(&self, f: crate::mp5_gate::Finished) {
        let Some(archive) = self.0.mp5_archive.get().cloned() else {
            return;
        };
        std::thread::spawn(move || {
            let dir = crate::mp5_gate::tod_dir(archive.root());
            match crate::mp5_gate::write_day(&dir, f.date, f.complete, "live", &f.syms) {
                Ok(()) => {
                    tracing::info!(date = %f.date, symbols = f.syms.len(), complete = f.complete, "rw-mp5-1: day file written")
                }
                Err(e) => {
                    tracing::warn!(date = %f.date, error = %e, "rw-mp5-1: day file not written; that session is missing from later baselines")
                }
            }
        });
    }

    /// Live: turns on research v2 b-good (`crate::bgood`) with `archive` for its inputs and its
    /// time-of-day files. Call after `set_rocket_watch`. A replay never calls this.
    pub fn enable_bgood(&self, archive: Option<Archive>) {
        if !self.0.rocket_on.load(Ordering::Relaxed) || self.0.mode != ClockMode::Live {
            return;
        }
        if let Some(a) = archive {
            let root = a.root().to_path_buf();
            let _ = self.0.bgood_archive.set(a);
            // The AI panel (crate::ai): the hot-swappable model and the loop's training rows.
            crate::ai::registry::spawn_poller(root.clone());
            let _ = self.0.ai_rows.set(crate::ai::rows::Writer::spawn(
                root,
                crate::bgood::logic::NF,
            ));
        }
        tracing::info!(
            tag = crate::bgood::version(crate::bgood::model1()),
            pick = crate::bgood::version(&crate::bgood::model2()),
            "b-good: on (research v2 b-good-1 confidence tag, b-good-2 model picks; BGOOD_LIVE=0 turns it off, the `detectors` settings switch each at runtime)"
        );
        self.0.core().rocket.enable_bgood();
    }

    /// b-good's work after a tick (never under the core lock): tags to the confidence stage
    /// (live only), the day's inputs read on a blocking thread, a finished day's time-of-day file
    /// written on one.
    fn bgood_work(
        &self,
        tags: Vec<crate::bgood::TagRequest>,
        inputs: Option<NaiveDate>,
        tod: Option<crate::bgood::TodDay>,
    ) {
        if !tags.is_empty()
            && self.0.mode == ClockMode::Live
            && let Some(sink) = self.alert_sink()
        {
            for t in tags {
                sink.offer_tag(t);
            }
        }
        let Some(archive) = self.0.bgood_archive.get().cloned() else {
            return;
        };
        if let Some(day) = tod {
            let root = archive.root().to_path_buf();
            std::thread::spawn(move || match crate::bgood::write_tod(&root, &day) {
                Ok(()) => {
                    tracing::info!(date = ?day.date, rows = day.rows.len(), present = day.present.len(), "b-good: time-of-day file written")
                }
                Err(e) => {
                    tracing::warn!(date = ?day.date, error = %e, "b-good: time-of-day file not written")
                }
            });
        }
        if let Some(date) = inputs {
            let market = self.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                let splits = load_splits(&archive);
                let inputs = crate::bgood::load_inputs(&archive, date, &splits);
                tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "b-good: inputs read");
                market.0.core().rocket.set_bgood_inputs(inputs);
            });
        }
    }

    /// Loads a trading date's N1 facts (`crate::n1_live::load_facts`) on a blocking thread, then
    /// hands them to the board. Never under the core lock.
    fn load_n1_facts(&self, date: NaiveDate) {
        let Some(archive) = self.0.n1_archive.get().cloned() else {
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let table = Arc::new(crate::n1_live::load_facts(&archive, date));
            *market.0.early_facts.lock().expect("early facts") = Some(table.clone());
            tracing::info!(%date, ms = t.elapsed().as_millis() as u64, "n1 shadow: facts read");
            market.0.core().rocket.set_n1_facts(table);
        });
    }

    /// Live with bursts on: the symbols the burst detector holds and how many of them still wait
    /// for their day to be rebuilt after a restart (`crate::rocket::burst`, "After a restart").
    pub fn burst_symbols(&self) -> Option<(usize, usize)> {
        let core = self.0.core();
        core.rocket.burst().map(|b| (b.symbols(), b.unrestored()))
    }

    /// What the market's per-symbol structures hold right now (counts and estimated bytes), for
    /// the server's `MEM_STATS_SECS` log line and the memory bench. Cheap (one pass over the
    /// boards' symbol lists) but under the core lock, so it is meant for once a minute, not per
    /// tick. It is an attribution aid, not the heap: the chart engine's candles are counted in
    /// symbols, not bytes.
    pub fn memory_report(&self) -> Value {
        let core = self.0.core();
        let (zone_syms, zone_confirmed, zone_bytes) = core.zones.cost();
        let held: usize = core.unloaded.values().map(|u| u.held_len()).sum();
        serde_json::json!({
            "engine_symbols": core.engine.symbols().count(),
            "engine": core.engine.cost(),
            "context": core.context.as_ref().map(|c| c.cost()),
            // Frames still in the broadcast ring: a slot is released only once every receiver
            // has read it, so one stalled session keeps the whole ring full.
            "broadcast": {"held": self.0.tx.len(), "receivers": self.0.tx.receiver_count()},
            "tape_symbols": core.tape.len(),
            "tape_rows": core.tape.values().map(VecDeque::len).sum::<usize>(),
            "tape_bytes": core.tape.values().flatten().map(TapeEntry::bytes).sum::<usize>(),
            "last_price": core.last_price.len(),
            "unloaded": core.unloaded.len(),
            "unloaded_held_events": held,
            "rocket": core.rocket.cost(),
            "zones": {"symbols": zone_syms, "confirmed": zone_confirmed, "bytes": zone_bytes},
            "movers": self.movers_cost(),
        })
    }

    /// Read-only Runners adoption/facts readiness, independent of strategy thresholds.
    pub fn runner_readiness(&self) -> Value {
        self.0.core().rocket.readiness()
    }

    /// Counted expired sided prints, separate from history/readiness provenance.
    pub fn pressure_expired_prints_dropped(&self) -> u64 {
        self.0.core().pressure.expired_prints_dropped()
    }

    /// Loads a trading date's running-entry facts (`crate::rocket::running::facts`) on a
    /// blocking thread, then hands them to the board. Never under the core lock. Without an
    /// archive the rule runs on its defaults (the cap, no volume ratio).
    fn load_running_facts(&self, date: NaiveDate) {
        let Some(archive) = self.0.running_archive.get().cloned() else {
            // Known absent differs from not loaded. Preserve the documented fallback only
            // after explicitly completing this date's facts request.
            self.0.core().rocket.set_running_facts(date, HashMap::new());
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let facts = crate::rocket::running::facts(&archive, date);
            tracing::info!(%date, symbols = facts.len(), ms = t.elapsed().as_millis() as u64, "runners running entry: facts loaded");
            market.0.core().rocket.set_running_facts(date, facts);
        });
    }

    /// Loads a trading date's ADV30 for the burst detector on a blocking thread (30 small
    /// archive files), then hands it to the board. Never under the core lock.
    fn load_burst_adv(&self, date: NaiveDate) {
        let Some(archive) = self.0.burst_archive.get().cloned() else {
            return;
        };
        let market = self.clone();
        std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let adv = crate::rocket::burst::facts::adv30(&archive, date);
            tracing::info!(%date, symbols = adv.len(), ms = t.elapsed().as_millis() as u64, "buying bursts: ADV30 loaded");
            market.0.core().rocket.set_burst_adv(date, adv);
        });
    }

    /// Starts the day's cue-transition log under `dir` (`crate::oplog`): the micro-pullback
    /// transitions the context engine drains (Ross members, Runners rows, favorites) were counted
    /// and dropped before, so a missed or late cue could not be traced afterwards. Live only; a
    /// second call is ignored.
    pub fn init_transition_log(&self, dir: std::path::PathBuf) {
        let _ = self.0.transition_log.set(crate::oplog::DailyLog::start(
            "transitions",
            crate::oplog::DailyLogConfig {
                dir,
                prefix: "",
                retention_days: crate::oplog::TRANSITIONS_DAYS,
                cap_bytes: crate::oplog::TRANSITIONS_CAP,
            },
        ));
    }

    /// Live: what a previous process of this run already announced and numbered today, read back
    /// from the logs under `archive_root` (`crate::notice_memory`) into the current context board,
    /// and into every board built later in this process (a Detection Panel toggle rebuilds the
    /// engine, which would otherwise restart its episode numbers too). Before the ingest starts;
    /// a second call is ignored.
    pub fn init_notice_memory(&self, archive_root: std::path::PathBuf) {
        if self.0.mode != ClockMode::Live || self.0.notice_memory_root.set(archive_root).is_err() {
            return;
        }
        let run = {
            let core = self.0.core();
            core.context.as_ref().map(|c| c.run_id().to_string())
        };
        let Some(run) = run else {
            return;
        };
        let Some(m) = self.notice_memory(&run) else {
            return;
        };
        let mut core = self.0.core();
        if let Some(cx) = core.context.as_mut().filter(|c| c.run_id() == run) {
            cx.restore_notice_memory(&m);
        }
    }

    /// Reads today's notice memory of run `run` (off the core lock), when this market has a
    /// notice-memory root.
    fn notice_memory(&self, run: &str) -> Option<crate::notice_memory::NoticeMemory> {
        let root = self.0.notice_memory_root.get()?;
        let now = crate::history::wall_now().0;
        let t = std::time::Instant::now();
        let m = crate::notice_memory::read(root, run, now);
        tracing::info!(
            run,
            date = ?m.date,
            episode_floors = m.floors.len(),
            announced = m.seen.len(),
            setups_today = m.setup_days.len(),
            ms = t.elapsed().as_millis() as u64,
            "notice memory: restored what earlier processes announced today"
        );
        Some(m)
    }

    /// Live: opens the forward log in `dir` (`ARCHIVE_ROOT/rocket-watch`), prunes it to the
    /// archive's retention window and restores today's alerts and the record into the board.
    /// Reads a few small files once, before the ingest starts.
    pub fn init_rocket_log(&self, dir: std::path::PathBuf, retention_days: u32, now: UnixNanos) {
        if !self.0.rocket_on.load(Ordering::Relaxed) {
            return;
        }
        let log = Arc::new(crate::rocket::RocketLog::new(dir, retention_days));
        let today = market_events::session::trading_date(now);
        let pruned = log.prune(today);
        if !pruned.is_empty() {
            tracing::info!(days = ?pruned, "rocket watch: forward log pruned");
        }
        let loaded = log.load(today);
        tracing::info!(
            dir = %log.dir().display(),
            today = loaded.today.len(),
            days = loaded.days.len(),
            "rocket watch: forward log opened"
        );
        self.0.core().rocket.restore(today, loaded);
        let _ = self.0.rocket_log.set(log);
    }

    /// A fresh context board for this market's current day, or `None` with `STOCK_CONTEXT` off.
    /// Takes the `info` lock, then the evidence log's (nobody holding either takes another), so
    /// call it before locking `core`. The board starts with every evidence record already loaded
    /// for the day (`crate::evidence`): a seek's rebuild decides with the same evidence as the
    /// first pass, each record still joining only from its own `observed_at`.
    fn new_context_board(&self) -> Option<ContextBoard> {
        if !self.0.context_on.load(Ordering::Relaxed)
            && !self.0.detection_on.load(Ordering::Relaxed)
        {
            return None;
        }
        let day = self
            .0
            .info
            .lock()
            .expect("info lock")
            .as_ref()
            .and_then(|i| i.day);
        let mut board = if self.0.detection_on.load(Ordering::Relaxed)
            && self.detection_source() == "fixture"
        {
            ContextBoard::new_labeled(
                self.0.mode == ClockMode::Live,
                day,
                self.0.band.min,
                self.0.band.max,
                true,
            )
        } else {
            ContextBoard::new(
                self.0.mode == ClockMode::Live,
                day,
                self.0.band.min,
                self.0.band.max,
            )
        }?;
        // Enabling a board during a lazy restore must not briefly assess the held tail as a
        // whole day's trustworthy history. This guard exists before any print or barrier.
        let pending: Vec<String> = self.0.core().unloaded.keys().cloned().collect();
        for symbol in pending {
            board.set_history_pending(&symbol, true);
        }
        // The owner's news switch, before any barrier is decided.
        board.set_news_required(self.0.ross_news_required.load(Ordering::Relaxed));
        // A board built after startup (a Detection Panel toggle) starts with fresh episode
        // counters and notice memory: give it what this run already announced today.
        if let Some(m) = self.notice_memory(board.run_id()) {
            board.restore_notice_memory(&m);
        }
        if let Some(ev) = self.0.evidence.get()
            && let Some(batch) = ev.log.lock().expect("evidence log lock").since(None)
        {
            board.add_evidence(batch);
        }
        if self.0.detection_on.load(Ordering::Relaxed) {
            let _delivery = self
                .0
                .detection_delivery
                .lock()
                .expect("detection delivery");
            board = board.with_detection();
            // Provenance comes from the actual configured engine, rather than independently
            // guessing which profile current() means in a second component.
            let policy = board.detection_policy_tag()?;
            let directory = self
                .0
                .detection_directory
                .lock()
                .expect("detection directory")
                .clone();
            let runtime = self.0.detection.get_or_init(|| {
                Arc::new(crate::detection::Runtime::new(
                    self.0.mode.as_str(),
                    directory.as_deref(),
                    policy,
                ))
            });
            let epoch = runtime.reset(true, self.detection_source());
            board.set_detection_epoch(epoch);
            let refs = self
                .0
                .detection_quiet_refs
                .lock()
                .expect("quiet references")
                .clone();
            for reference in refs.iter() {
                board.add_detection_quiet_reference(reference.clone());
            }
        }
        // Detection-only monitoring does not opt the run into Ross's separate shadow study.
        if !self.0.context_on.load(Ordering::Relaxed) {
            return Some(board);
        }
        // One capture for the life of the market, shared by every board it rebuilds: a replay
        // seek replaces the board, and the sessions it had already observed are still the
        // sessions it observed.
        let sink = self.0.shadow.get_or_init(|| {
            // A segment of this boot's own, reserved so two boots on one date cannot share a
            // file: the header names the build and the epoch, and a second boot appending under
            // the first one's header would attribute its records to the wrong build.
            let (log, epoch) = match self.shadow_log_dir() {
                Some(dir) => crate::shadow::reserve_segment(&dir),
                None => (None, 0),
            };
            let sink = std::sync::Arc::new(crate::shadow::ShadowSink::new(
                crate::shadow::QUEUE_CAPACITY,
                log,
                crate::COMMIT.to_string(),
                // The same executable fingerprint the admission journal uses, warmed off any
                // lock at startup rather than hashed on a hot path.
                crate::admit::code_id_for_records().to_string(),
                epoch,
            ));
            // The capture folds and appends on a thread of its own: no disk on a runtime worker,
            // and no report waiting behind a file write.
            crate::shadow::ShadowSink::spawn_absorber(sink.clone());
            sink
        });
        Some(board.with_shadow(sink.clone()))
    }

    /// Where the shadow capture's segments live, when there is an archive to write beside.
    ///
    /// `None` leaves the capture in memory only, and the report then says so and withholds every
    /// figure: a cohort a restart would lose is not a forward corpus.
    ///
    /// **In production this is `None`**, and that is deliberate (review, 2026-10-21): `start`
    /// turns the board on before `init_history` sets the archive, and the capture is created
    /// once per process, so a live server keeps it in memory (bounded at
    /// [`crate::shadow::SESSIONS_TRACKED`]) and writes no `shadow/` files. Making it durable as it
    /// stands would write every decision of the whole market, unrotated and never pruned, for a
    /// cohort whose session bound is below the market's daily symbol count — so it could never
    /// report itself complete anyway. Persisting it needs a narrower capture (band/Ross
    /// candidates) and retention first. Tests that build the history first do get a log.
    fn shadow_log_dir(&self) -> Option<std::path::PathBuf> {
        let h = self.0.history.get()?;
        Some(h.archive_root().join("shadow"))
    }

    /// Turns stock context on or off for this market from now (tests; production reads
    /// `STOCK_CONTEXT` once at start). Rebuilds the board for the current day.
    pub fn set_stock_context(&self, on: bool) {
        self.0.context_on.store(on, Ordering::Relaxed);
        let board = self.new_context_board();
        self.0.core().context = board;
        self.refresh_detection(true);
    }

    /// Local/test feature switch. Production reads flags once at startup. Reconfiguration is
    /// an explicit new epoch, so old state is never relabeled as a newly detected event.
    pub fn set_detection_panel(&self, on: bool) {
        self.configure_detection(on, None);
    }

    /// A strictly labeled local demonstration seam. It has no provider, credentials, recording
    /// acquisition or live slot; all inputs still pass through the real Market admission path.
    pub fn detection_fixture(day: NaiveDate, log_directory: Option<&std::path::Path>) -> Market {
        let market = Market::build(
            ClockMode::Replay,
            Some(ProviderInfo {
                mode: ClockMode::Replay,
                label: "Detection fixture (synthetic, not market evidence)".into(),
                day: Some(day),
                symbols: Vec::new(),
                fixture: true,
            }),
            ProviderStatus {
                state: "running",
                detail: Some("labeled synthetic detector fixture".into()),
            },
            None,
            PriceBand::DEFAULT,
            ArchiveMeta::default(),
        );
        market.configure_detection(true, log_directory);
        if tokio::runtime::Handle::try_current().is_ok() {
            market.spawn_quotes_task();
        }
        market
    }

    pub fn apply_detection_fixture(&self, item: FeedItem) -> Result<(), &'static str> {
        if self.0.mode != ClockMode::Replay || !self.info().is_some_and(|i| i.fixture) {
            return Err("fixture input requires an explicitly labeled replay fixture market");
        }
        if let FeedItem::Source(source) = &item
            && !source.fixture
        {
            return Err("fixture source cannot become market evidence");
        }
        if let FeedItem::Event(event) = &item {
            let source = match event {
                MarketEvent::Trade(e) => e.source,
                MarketEvent::Quote(e) => e.source,
                MarketEvent::Correction(e) => e.source,
                MarketEvent::Cancel(e) => e.source,
                MarketEvent::Status(e) => e.source,
            };
            if source != market_events::Source::Fixture {
                return Err("fixture seam accepts only normalized fixture events");
            }
        }
        self.apply(item);
        Ok(())
    }

    /// Drives the core owner's adversarial script through real Market trades/revisions/clocks.
    /// Supplemental documentary gaps are explicit fixture inputs, never inferred from silence.
    pub fn apply_detection_fixture_step(
        &self,
        step: &stock_context::detect::fixture::FixtureStep,
    ) -> Result<(), String> {
        use stock_context::detect::fixture::FixtureStep;
        match step {
            FixtureStep::Print {
                symbol,
                exec,
                admit,
                price,
                size,
                seq,
            } => {
                let mut trade = market_events::Trade::new(
                    symbol.as_str(),
                    UnixNanos(*exec),
                    Price::from_micros(*price),
                    *size,
                    *seq,
                );
                trade.receive_ts = Some(UnixNanos(*admit));
                self.apply_detection_fixture(FeedItem::Event(MarketEvent::Trade(trade)))
                    .map_err(str::to_string)
            }
            FixtureStep::Cancel {
                symbol,
                seq,
                price,
                size,
                admit,
            } => self
                .apply_detection_fixture(FeedItem::Event(MarketEvent::Cancel(
                    market_events::Cancel {
                        symbol: symbol.clone(),
                        event_ts: UnixNanos(*admit),
                        receive_ts: Some(UnixNanos(*admit)),
                        source: market_events::Source::Fixture,
                        exchange: String::new(),
                        tape: Default::default(),
                        trade_id: *seq,
                        price: Price::from_micros(*price),
                        size: *size,
                        action: market_events::CancelAction::Cancel,
                    },
                )))
                .map_err(str::to_string),
            FixtureStep::Advance(at) => self
                .apply_detection_fixture(FeedItem::Advance(UnixNanos(*at)))
                .map_err(str::to_string),
            FixtureStep::QuietReference(reference) => self
                .provision_detection_quiet_references(vec![reference.clone()])
                .map(|_| ()),
            FixtureStep::Interrupt { symbol, at, reason } => {
                self.fixture_detection_status(symbol.as_deref(), *at, false, reason)
            }
            FixtureStep::Resume { symbol, at } => {
                self.fixture_detection_status(symbol.as_deref(), *at, true, "resume")
            }
        }
    }

    fn fixture_detection_status(
        &self,
        symbol: Option<&str>,
        at: i64,
        up: bool,
        reason: &'static str,
    ) -> Result<(), String> {
        if self.0.mode != ClockMode::Replay || self.detection_source() != "fixture" {
            return Err("documentary fixture status requires a fixture market".into());
        }
        {
            let mut core = self.0.core();
            if let Some(board) = core.context.as_mut() {
                board.detection_status(symbol, UnixNanos(at), up, reason);
            }
            core.seq += 1;
        }
        self.refresh_detection(false);
        Ok(())
    }

    pub fn run_detection_fixture(
        scenario: &str,
        log_directory: Option<&std::path::Path>,
    ) -> Result<Market, String> {
        let steps = stock_context::detect::fixture::script(scenario)
            .ok_or_else(|| format!("unknown detection fixture {scenario}"))?;
        let market = Self::detection_fixture(stock_context::detect::fixture::day(), log_directory);
        for step in &steps {
            market.apply_detection_fixture_step(step)?;
        }
        market.publish_detection();
        Ok(market)
    }

    /// A bounded local input seam. The core validates prior-only date/segment/basis/observed_at
    /// on every join; provisioning a file cannot declare that those inputs are valid.
    pub fn load_detection_quiet_references(&self, path: &std::path::Path) -> Result<usize, String> {
        use std::io::Read;
        const MAX_BYTES: u64 = 16 * 1024 * 1024;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("quiet references exceed 16MiB".into());
        }
        let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let mut refs = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if line.len() > 1024 * 1024 || refs.len() >= 16_384 {
                return Err("quiet reference line/record bound".into());
            }
            refs.push(
                serde_json::from_str::<stock_context::QuietReference>(line)
                    .map_err(|e| e.to_string())?,
            );
        }
        self.provision_detection_quiet_references(refs)
    }

    /// Also used by labeled Rust fixtures; no HTTP path can inject research references.
    pub fn provision_detection_quiet_references(
        &self,
        refs: Vec<stock_context::QuietReference>,
    ) -> Result<usize, String> {
        if !self.0.detection_on.load(Ordering::Relaxed) {
            return Err("detection is disabled".into());
        }
        if refs.len() > 16_384 {
            return Err("quiet reference record bound".into());
        }
        if self.detection_source() != "fixture" && refs.iter().any(|r| r.synthetic) {
            return Err("synthetic quiet references require a fixture market".into());
        }
        let mut prior = self
            .0
            .detection_quiet_refs
            .lock()
            .expect("quiet references")
            .as_ref()
            .clone();
        let key = |r: &stock_context::QuietReference| {
            (
                r.symbol.clone(),
                r.trading_date,
                format!("{:?}", r.segment),
                r.id.clone(),
                r.version,
            )
        };
        let mut known: std::collections::BTreeMap<_, _> =
            prior.iter().enumerate().map(|(i, r)| (key(r), i)).collect();
        let mut added = Vec::new();
        for reference in refs {
            if let Some(index) = known.get(&key(&reference)) {
                if prior[*index] != reference {
                    return Err("conflicting quiet reference identity/version".into());
                }
                continue;
            }
            if prior.len() >= 16_384 {
                return Err("quiet reference lifetime bound".into());
            }
            known.insert(key(&reference), prior.len());
            prior.push(reference.clone());
            added.push(reference);
        }
        let count = added.len();
        *self
            .0
            .detection_quiet_refs
            .lock()
            .expect("quiet references") = Arc::new(prior);
        if let Some(board) = self.0.core().context.as_mut() {
            for reference in added {
                board.add_detection_quiet_reference(reference);
            }
        }
        self.refresh_detection(true);
        Ok(count)
    }

    fn configure_detection(&self, on: bool, directory: Option<&std::path::Path>) {
        self.0.detection_on.store(on, Ordering::Relaxed);
        if on {
            if let Some(directory) = directory {
                *self
                    .0
                    .detection_directory
                    .lock()
                    .expect("detection directory") = Some(directory.into());
            }
        } else if let Some(runtime) = self.0.detection.get() {
            runtime.reset(false, self.detection_source());
        }
        let board = self.new_context_board();
        self.0.core().context = board;
        self.refresh_detection(true);
    }

    /// Connects the price alerts (crate::alerts) to this market. Only the live market gets one:
    /// alerts watch the live market only. A second call is ignored.
    /// Runs this market's ingest on lanes from now on (`crate::lanes`, `INGEST_LANES`): once,
    /// before the first item, after the features are configured. Doing nothing a second time.
    pub fn enable_ingest_lanes(&self) {
        if self.0.lanes.get().is_some() {
            return;
        }
        let mut core = self.0.core.lock().expect("core lock");
        let lanes = crate::lanes::Lanes::start(self, &mut core);
        if self.0.lanes.set(lanes).is_err() {
            unreachable!("checked above, under the core lock");
        }
        tracing::info!("ingest lanes on: boards and stock context on their own cores");
    }

    /// Whether this market's ingest runs on lanes.
    pub fn ingest_lanes(&self) -> bool {
        self.0.lanes.get().is_some()
    }

    pub fn attach_alerts(&self, sink: Arc<crate::alerts::AlertSink>) {
        let _ = self.0.alerts.set(sink);
    }

    /// The alerts task's end of the status lane (set once, beside [`Market::attach_alerts`]).
    pub fn attach_status_lane(&self, tx: tokio::sync::mpsc::Sender<crate::alerts::eval::Input>) {
        let _ = self.0.status_first.set(tx);
    }

    /// A halt or resumption from the status lane ([`status_lane`]), ahead of the ordered inputs:
    /// the alerts task reads these first and feeds them to the halt notices only (the price
    /// alerts take the ordered copy, so a halt rule cannot fire twice). Never blocks; a full or
    /// missing lane drops the copy and the ordered one still comes.
    pub fn offer_status_first(&self, input: crate::alerts::eval::Input) {
        if let Some(tx) = self.0.status_first.get()
            && tx.try_send(input).is_err()
        {
            tracing::debug!("alerts: status lane full; the ordered copy still comes");
        }
    }

    pub fn alert_sink(&self) -> Option<&Arc<crate::alerts::AlertSink>> {
        self.0.alerts.get()
    }

    /// What the engine already holds for `symbol`, for an alert that starts watching it mid-day
    /// (crate::alerts::eval::Seed): the latest trading date's 15 s candles give the last price,
    /// the regular open, the high since 04:00 and the last 15 minutes' buckets; the snapshot's
    /// halts and modelled LULD bands give the rest. None while the symbol's history is not in the
    /// engine (live: not loaded yet). Called rarely (a newly watched symbol), off the ingest task.
    pub(crate) fn alert_seed(&self, symbol: &str) -> Option<crate::alerts::eval::Seed> {
        use market_events::SessionKind;
        let snap = {
            let core = self.0.core();
            core.engine
                .snapshot(symbol, Timeframe::S15, Some(self.0.bin))?
        };
        let last = snap.candles.last()?;
        let session = |t: i64| market_events::classify(UnixNanos::from_millis(t));
        let date = session(last.t).map(|s| s.date)?;
        let mut seed = crate::alerts::eval::Seed {
            date: Some(date),
            last: Some((last.t, last.c)),
            halted: snap.halts.last().is_some_and(|h| h.end.is_none()),
            luld: snap.luld.last().and_then(|p| p.up.zip(p.down)),
            ..Default::default()
        };
        for c in &snap.candles {
            let Some(s) = session(c.t).filter(|s| s.date == date) else {
                continue;
            };
            if matches!(
                s.kind,
                SessionKind::Pre | SessionKind::Regular | SessionKind::After
            ) {
                seed.high = Some(seed.high.map_or(c.h, |h: f64| h.max(c.h)));
            }
            if s.kind == SessionKind::Regular && seed.open.is_none() {
                seed.open = Some(c.o);
            }
            if c.t >= last.t - 15 * 60_000 {
                seed.buckets.push((c.t, c.l, c.h));
            }
        }
        Some(seed)
    }

    /// The chart's slot times for a sloped drawing alert (crate::alerts::geometry): the engine's
    /// candles and gap runs of `symbol` at the timeframe of `tf_ms`, merged as chart-core
    /// `buildSlots` merges the snapshot a chart opens with, extended hours shown. None for an
    /// unknown timeframe or a symbol not in the engine. Called by the alerts task at most once
    /// per new candle per (symbol, timeframe) a sloped drawing alert watches.
    pub(crate) fn alert_slots(&self, symbol: &str, tf_ms: i64) -> Option<Vec<i64>> {
        let tf = Timeframe::ALL
            .into_iter()
            .find(|t| t.secs() * 1000 == tf_ms)?;
        let snap = {
            let core = self.0.core();
            core.engine.snapshot(symbol, tf, Some(self.0.bin))?
        };
        let candles: Vec<i64> = snap.candles.iter().map(|c| c.t).collect();
        let gaps: Vec<i64> = snap.gaps.iter().map(|g| g.t).collect();
        Some(crate::alerts::geometry::build_slots(&candles, &gaps))
    }

    /// Hands this event to the price alerts, if attached (the live market). Eligible prints only,
    /// by the same rule as the candles and the last price (`Trade::effect().updates_ohlc`), so an
    /// alert can only fire on a price the chart shows. `ups` are the engine's increments for it
    /// (the modelled LULD band changes come from there), `revision` the engine's account of a
    /// correction (its replacement print, if eligible, is a late print).
    fn offer_alerts(
        &self,
        e: &MarketEvent,
        ups: &[ChartUpdate],
        revision: Option<&chart_engine::Revision>,
    ) {
        use crate::alerts::eval::Input;
        let Some(sink) = self.0.alerts.get() else {
            return;
        };
        match e {
            MarketEvent::Trade(t) if t.effect().updates_ohlc => sink.offer(Input::Trade {
                symbol: t.symbol.clone(),
                price: t.price.to_f64(),
                ts: t.event_ts.millis(),
                session: t.session.map(|s| (s.date, s.kind)),
            }),
            MarketEvent::Status(s) => {
                if let Some(i) = status_input(s) {
                    sink.offer(i);
                }
            }
            MarketEvent::Correction(c) => {
                if let Some(added) = revision.and_then(|r| r.added.as_ref()).filter(|a| a.ohlc) {
                    sink.offer(Input::Corrected {
                        symbol: c.symbol.clone(),
                        price: added.price.to_f64(),
                        ts: c.event_ts.millis(),
                        session: revision.map(|r| (r.session.date, r.session.kind)),
                    });
                }
            }
            _ => {}
        }
        for u in ups {
            if let ChartUpdate::Luld(l) = u {
                sink.offer(Input::Luld {
                    symbol: l.symbol.clone(),
                    ts: l.point.t,
                    up: l.point.up,
                    down: l.point.down,
                });
            }
        }
    }

    /// No provider (tests, or a provider that could not start).
    pub fn idle(mode: ClockMode, state: &'static str, detail: Option<String>) -> Self {
        Market::build(
            mode,
            None,
            ProviderStatus { state, detail },
            None,
            PriceBand::DEFAULT,
            ArchiveMeta::default(),
        )
    }

    /// Starts the configured provider and the ingest task. Never fails: a provider that cannot
    /// start leaves an idle market whose status says why (the server, health and web app still
    /// run). Returns the simulator when replay mode has one enabled.
    pub fn start(cfg: &MarketConfig) -> (Market, Option<Sim>) {
        let mode = mode_of(&cfg.provider);
        let archive = Archive::new(cfg.provider.archive.clone());
        if mode == ClockMode::Replay {
            let today = Utc::now().with_timezone(&New_York).date_naive();
            match archive.prune(today) {
                Ok(d) if !d.is_empty() => {
                    tracing::info!(days = ?d, "archive retention pruned days")
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "archive prune failed"),
            }
            if cfg.autofixture && archive.days().map(|d| d.is_empty()).unwrap_or(false) {
                match write_fixture_day(
                    &archive,
                    cfg.fixture_day,
                    &cfg.fixture_symbols,
                    DEFAULT_SEED,
                ) {
                    Ok(m) => tracing::warn!(
                        day = %cfg.fixture_day, symbols = m.symbols.len(), events = m.total_events(),
                        root = %archive.root().display(),
                        "SIM_AUTOFIXTURE: wrote a FIXTURE day (synthetic, not market data)"
                    ),
                    Err(e) => tracing::error!(error = %e, "SIM_AUTOFIXTURE failed"),
                }
            }
        }
        let files = MetaFiles::new(archive.clone());
        let assets = load_assets(&archive);
        let closes = Arc::new(load_closes(&archive));
        // The account and the replay's place as a restart left them (crate::practice_state).
        let practice_file = cfg
            .practice_dir
            .as_deref()
            .map(|d| crate::practice_state::file(d, mode.as_str()));
        let mut kept = practice_file
            .as_deref()
            .and_then(crate::practice_state::read);
        let mut provider = cfg.provider.clone();
        if mode == ClockMode::Replay
            && let Some(saved) = kept.take()
            && let Some(place) = saved.place
            // `REPLAY_DAY` is a decision made after the file was; a day no longer kept is gone.
            && provider.day.is_none_or(|d| d == place.day)
            && archive.ready_days().is_ok_and(|d| d.contains(&place.day))
        {
            provider.day = Some(place.day);
            if !saved.broker.untouched() {
                provider.start_at = Some(UnixNanos(place.at_ns));
                provider.autoplay = false;
                kept = Some(saved);
            }
        }
        let started = market_providers::from_config(&provider).and_then(|p| p.start());
        let mut session = match started {
            Ok(s) => s,
            Err(e) => {
                let state = match &e {
                    ProviderError::NotConfigured(_) => "not_configured",
                    ProviderError::NoData(_) => "no_data",
                    ProviderError::Failed(_) => "error",
                };
                tracing::warn!(mode = mode.as_str(), error = %e, "market data provider not running");
                let market = Market::idle(mode, state, Some(e.to_string()));
                if cfg.stock_context {
                    market.set_stock_context(true);
                }
                if cfg.detection_panel {
                    market.configure_detection(true, Some(&archive.root().join("detection")));
                    let at = unavailable_detection_clock(cfg, mode);
                    if let Some(cx) = market.0.core().context.as_mut() {
                        cx.detection_status(None, at, false, "provider_unavailable");
                    }
                    market.refresh_detection(true);
                    market.spawn_detection_task();
                }
                return (market, None);
            }
        };
        tracing::info!(mode = mode.as_str(), source = %session.info.label, symbols = session.info.symbols.len(), "market data provider started");
        let sim = (mode == ClockMode::Replay && cfg.sim.enabled)
            .then_some(session.info.day)
            .flatten()
            .map(|day| {
                Sim::new(
                    cfg.sim.clone(),
                    archive.clone(),
                    day,
                    session.info.symbols.clone(),
                    session.info.fixture,
                    session.clock.clone(),
                )
            });
        // Only a controllable replay can switch days, so only it gets the catalog.
        let days = session
            .control
            .is_some()
            .then(|| DayCatalog::new(archive.clone()));
        let market = Market::build(
            mode,
            Some(session.info.clone()),
            ProviderStatus {
                state: "running",
                detail: None,
            },
            session.control.clone(),
            cfg.band,
            ArchiveMeta {
                assets,
                closes,
                days,
                files: Some(files),
                follow_latest: cfg.follow_latest,
            },
        );
        // Before the first item is applied: the replay opens with a `Reset`, which keeps the account
        // this once (time stands where the account left it).
        if let Some(saved) = kept {
            tracing::info!(mode = mode.as_str(), place = ?saved.place, "practice account restored");
            *market.0.paper.lock().expect("paper lock") = saved.broker;
            if mode == ClockMode::Replay {
                market.0.scope.lock().expect("scope lock").keep_paper = true;
            }
        }
        if let Some(file) = practice_file {
            let _ = market.0.practice_file.set(file);
            market.spawn_practice_keeper();
        }
        market.configure_features(cfg, mode, &archive, session.recorder.clone());
        if let Some(q) = session.quote_recorder.clone() {
            let _ = market.0.quote_recorder.set(q);
        }
        if cfg.ingest_lanes && mode == ClockMode::Live {
            market.enable_ingest_lanes();
        }
        if mode == ClockMode::Live {
            crate::watchdog::spawn(Arc::downgrade(&market.0), cfg.ingest_watchdog);
        }
        if let Some(lane) = session.statuses.take() {
            tokio::spawn(status_lane(lane, market.clone()));
        }
        // With the simulator too (on by default, production included): its REST side reads the
        // archive itself, and its stream starts with the replay.
        if mode == ClockMode::Replay && cfg.replay_on_demand {
            market.0.asleep.store(true, Ordering::Release);
            tracing::info!("replay: its day loads when it is first opened");
        }
        tokio::spawn(ingest(session.items, market.clone(), sim.clone()));
        market.spawn_quotes_task();
        if !cfg.meta_check.is_zero() {
            market.spawn_meta_task(cfg.meta_check);
        }
        (market, sim)
    }

    /// Everything [`Market::start`] turns on for a running market, without spawning the ingest
    /// or the background tasks: production calls it from `start`; the ingest bench
    /// (`market_ingest_bench.rs`) calls it to build the same live market and drive it by hand.
    pub(crate) fn configure_features(
        &self,
        cfg: &MarketConfig,
        mode: ClockMode,
        archive: &Archive,
        recorder: Option<market_providers::Recorder>,
    ) {
        let market = self;
        if cfg.stock_context {
            market.set_stock_context(true);
        }
        market.set_rocket_watch(cfg.rocket_watch, cfg.rocket_policy.clone());
        let _ = market.0.running_archive.set(archive.clone());
        market.set_volume_shelves(cfg.volume_shelves);
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.volume_shelves {
            market.init_zones_log(
                archive.root().join("zones"),
                archive.config().retention_days,
                crate::history::wall_now(),
            );
        }
        if mode == ClockMode::Live {
            market.enable_level_odds();
        }
        if cfg.rocket_watch {
            // Both markets: the replay's bursts are practice notices (enable_burst's docs).
            market.enable_burst(cfg.burst_policy.clone(), Some(archive.clone()));
        }
        if cfg.rocket_watch && cfg.early_climb {
            // Both markets, as the bursts: a practice notice on the replay.
            market.enable_early_climb(Some(archive.clone()));
        } else if !cfg.early_climb {
            tracing::info!("ec-1: off (EARLY_CLIMB=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.n1_live {
            market.enable_n1(Some(archive.clone()));
        } else if mode == ClockMode::Live && !cfg.n1_live {
            tracing::info!("n1 shadow: off (N1_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.detection_panel {
            market.enable_mp5(archive.clone());
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.c4_live {
            market.enable_c4(Some(archive.clone()));
        } else if mode == ClockMode::Live && !cfg.c4_live {
            tracing::info!("c4: off (C4_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.xhalt_live {
            market.enable_xhalt(Some(archive.clone()));
        } else if mode == ClockMode::Live && !cfg.xhalt_live {
            tracing::info!("x-halt-1: off (XHALT_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.xfloat_live {
            market.enable_xfloat(Some(archive.clone()));
        } else if mode == ClockMode::Live && !cfg.xfloat_live {
            tracing::info!("x-float-1: off (XFLOAT_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.gap_ctx_live {
            market.enable_gap_ctx(archive.clone());
        } else if mode == ClockMode::Live && !cfg.gap_ctx_live {
            tracing::info!("gap/ctx: off (GAP_CTX_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.gap_ctx_live && cfg.prewatch {
            market.enable_prewatch();
        } else if mode == ClockMode::Live && !cfg.prewatch {
            tracing::info!("prewatch: off (PREWATCH=0)");
        }
        if cfg.rocket_watch && cfg.hod_scanner {
            market.enable_hod(archive.clone());
        } else if mode == ClockMode::Live && !cfg.hod_scanner {
            tracing::info!("hod: off (HOD_SCANNER=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.pending_card {
            market.enable_pending(cfg.pending_grace_secs);
        } else if mode == ClockMode::Live && !cfg.pending_card {
            tracing::info!("pending: off (PENDING_CARD=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.rw2_live {
            market.enable_rw2(archive.clone());
        } else if mode == ClockMode::Live && !cfg.rw2_live {
            tracing::info!("rw2: off (RW2_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch && cfg.bgood_live {
            market.enable_bgood(Some(archive.clone()));
        } else if mode == ClockMode::Live && !cfg.bgood_live {
            tracing::info!("b-good: off (BGOOD_LIVE=0)");
        }
        if mode == ClockMode::Live && cfg.rocket_watch {
            // Before the ingest: today's alerts and the record come back after a restart.
            market.init_rocket_log(
                archive.root().join("rocket-watch"),
                archive.config().retention_days,
                crate::history::wall_now(),
            );
        }
        if cfg.detection_panel {
            market.configure_detection(true, Some(&archive.root().join("detection")));
            if let Some(path) = cfg.detection_quiet_references.as_deref()
                && let Err(error) = market.load_detection_quiet_references(path)
            {
                tracing::warn!(%error, "Detection quiet references unavailable; price-only families remain enabled");
            }
        }
        if mode == ClockMode::Live && (cfg.stock_context || cfg.detection_panel) {
            market.init_transition_log(archive.root().join(crate::oplog::TRANSITIONS_DIR));
            // Before the ingest: a restart must not re-announce or renumber today's episodes.
            market.init_notice_memory(archive.root().to_path_buf());
        }
        if cfg.stock_context || cfg.detection_panel {
            // Before the ingest starts: a replay's first load runs here (the feed waits on disk,
            // nothing is lost), a live one in the background (crate::evidence).
            market.init_evidence(archive.clone(), cfg.band.max, cfg.evidence_check);
        }
        if mode == ClockMode::Live && cfg.stock_context {
            // Press-release wires (`crate::wires`; off unless WIRES_NEWS=1 with WIRES_FEEDS).
            // `LogSink` until the shared news seam from ross/news is merged: items are archived
            // and logged, and reach no pillar yet.
            crate::wires::start(
                cfg.wires.clone(),
                archive.clone(),
                std::sync::Arc::new(crate::wires::LogSink),
            );
        }
        if mode == ClockMode::Live {
            // Before the first event: the history decides which symbols the ingest holds back.
            market.init_history(
                archive.clone(),
                recorder,
                crate::history::wall_now(),
                cfg.history_preload,
                cfg.admission_journal,
            );
        }
    }

    /// A live market on a running session that loads its history from `archive` as if started
    /// at `now` (tests; [`Market::start`] does the same with the wall clock).
    ///
    /// Writes the admission journal, unlike production's default (`ADMISSION_JOURNAL=0`): the
    /// restart tests built on this are what exercise the journal's proven-order restore, and a
    /// test session is small enough for its cost not to matter.
    pub fn from_live_session(
        session: market_providers::ProviderSession,
        archive: Archive,
        now: UnixNanos,
        preload: bool,
    ) -> Market {
        let market = Market::build(
            ClockMode::Live,
            Some(session.info.clone()),
            ProviderStatus {
                state: "running",
                detail: None,
            },
            None,
            PriceBand::DEFAULT,
            ArchiveMeta::default(),
        );
        market.init_history(archive, session.recorder.clone(), now, preload, true);
        tokio::spawn(ingest(session.items, market.clone(), None));
        market.spawn_quotes_task();
        market
    }

    /// Starts on an already-running provider session (tests).
    pub fn from_session(session: market_providers::ProviderSession, sim: Option<Sim>) -> Market {
        Self::from_session_with_assets(session, sim, HashMap::new())
    }

    /// [`Market::from_session`] with asset metadata (tests of names and exchanges).
    pub fn from_session_with_assets(
        session: market_providers::ProviderSession,
        sim: Option<Sim>,
        assets: HashMap<String, AssetMeta>,
    ) -> Market {
        Self::from_session_with(session, sim, assets, PrevCloses::default())
    }

    /// [`Market::from_session`] with asset metadata and previous closes (tests).
    pub fn from_session_with(
        session: market_providers::ProviderSession,
        sim: Option<Sim>,
        assets: HashMap<String, AssetMeta>,
        closes: PrevCloses,
    ) -> Market {
        let market = Market::build(
            session.info.mode,
            Some(session.info.clone()),
            ProviderStatus {
                state: "running",
                detail: None,
            },
            session.control.clone(),
            PriceBand::DEFAULT,
            ArchiveMeta {
                assets,
                closes: Arc::new(closes),
                ..ArchiveMeta::default()
            },
        );
        tokio::spawn(ingest(session.items, market.clone(), sim));
        market.spawn_quotes_task();
        market
    }

    /// The once-per-[`QUOTES_INTERVAL`] broadcaster. Holds only a weak reference, so it ends with
    /// the market instead of keeping it alive.
    fn spawn_quotes_task(&self) {
        self.spawn_detection_task();
        self.spawn_rocket_task();
        if self.0.mode == ClockMode::Live {
            self.spawn_latency_log();
        }
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut n = 0u64;
            loop {
                // Phase-locked to the wall clock: TICK_PHASE after each second boundary, not
                // whenever the server happened to start, so a frame carries the second that just
                // ended. Each tick waits for a later boundary than the last, so it still fires at
                // most once per wall second (the ws protocol's promise); a tick that overruns a
                // second skips that boundary instead of firing twice. The Runners decision is not
                // here any more: it runs on its own task as soon as a second is over
                // (`spawn_rocket_task`); this tick only sends the panel the clients see.
                tokio::time::sleep(until_next_tick()).await;
                let Some(inner) = weak.upgrade() else { break };
                let market = Market(inner);
                market.publish_quotes();
                // Before the Runners frame, whose demand-zone mark reads the same zones.
                market.flush_chart_zones();
                market.flush_daily_charts();
                market.publish_pressure();
                market.broadcast_rocket();
                // Before the broadcast, and whether or not anyone is subscribed: the context
                // engine's output journals are drained so an unattended run stays bounded.
                market.drain_context();
                market.publish_context();
                market.publish_favorites();
                market.publish_movers();
                // The candidate list, pushed when it changes (crate::symbols).
                market.publish_symbols(n);
                n += 1;
                // Live: the quote rows go into the archive's recording now and then, the
                // startup summary of the next restart (`crate::history`).
                if n.is_multiple_of(crate::history::QUOTES_CHECKPOINT_TICKS) {
                    market.checkpoint_quotes();
                }
                if n.is_multiple_of(crate::observe::LOG_EVERY_TICKS) {
                    market.log_observations();
                }
            }
        });
    }

    /// The Runners decision task: the shelves' and the Runners board's ticks, their logs and
    /// phone notices (`Market::decide_rocket`), as soon as a second can be decided rather than on
    /// the 1 Hz broadcast tick.
    ///
    /// Why its own task (owner: heavy and realtime work runs in Rust and is pushed as fast as the
    /// evidence allows). The decision used to ride the broadcast tick, [`TICK_PHASE`] past each
    /// wall second, reading the live provider's clock: a wall sample taken on a free-running
    /// one-second timer. A fast move or a 15 s barrier was decided 250 ms after its second ended
    /// (the newest print's time carried the board past the stale clock); a burst boundary or a
    /// shelf slot, which go by that clock alone, 0.25–1.25 s after it was due. Now:
    ///
    /// - **Live** it wakes [`ROCKET_SETTLE`] past each wall second (the earliest a whole-second
    ///   rule can decide, plus the grace for that second's late prints) and decides at
    ///   [`Market::decision_now`], the provider's clock carried forward to this instant.
    /// - **Replay** has no late prints and no wall pacing: a print that opens a new market
    ///   second wakes it at once (`rocket_wake`), so a replay at speed decides every second
    ///   instead of only the last three of each wall second (`RocketBoard::fast_tick` reads at
    ///   most three back); otherwise it looks every [`ROCKET_IDLE_POLL`].
    ///
    /// A pass runs only when the decidable second changed, and at least [`ROCKET_FLOOR`] after
    /// the last, so live this is still one pass a second and the board's cost is unchanged. The
    /// frame stays on the broadcast tick (1 Hz to clients). Weak like the other tasks: the wake
    /// has its own `Arc`, so waiting on it does not keep the market alive.
    fn spawn_rocket_task(&self) {
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        let wake = self.0.rocket_wake.clone();
        tokio::spawn(async move {
            let mut decided: Option<i64> = None;
            let mut last_pass: Option<tokio::time::Instant> = None;
            loop {
                let wait = {
                    let Some(inner) = weak.upgrade() else { break };
                    let market = Market(inner);
                    match market.rocket_schedule() {
                        // Any change, back too: a replay sent back in time decides again.
                        Some((due, _)) if decided != Some(due) => {
                            let since = last_pass.map(|t| t.elapsed());
                            if let Some(since) = since.filter(|e| *e < ROCKET_FLOOR) {
                                ROCKET_FLOOR - since
                            } else {
                                last_pass = Some(tokio::time::Instant::now());
                                if market.decide_rocket() {
                                    decided = Some(due);
                                    continue;
                                }
                                // Not decided (a replay rebuilding after a seek, the board off):
                                // the second stays due. Marking it decided here left a seek
                                // into a paused replay with an undecided board until the clock
                                // moved: the rebuild's own prints wake this task while every
                                // pass is refused, and the closing clock lands on the same
                                // second. Look again at the next wake (the closing clock wakes
                                // it) or poll; ROCKET_FLOOR still spaces the attempts.
                                ROCKET_IDLE_POLL
                            }
                        }
                        Some((_, wait)) => wait,
                        None => ROCKET_IDLE_POLL,
                    }
                };
                tokio::select! {
                    _ = wake.notified() => {}
                    _ = tokio::time::sleep(wait) => {}
                }
            }
        });
    }

    /// Once a minute, the live latency budget's distributions to the log (`crate::latency`).
    fn spawn_latency_log(&self) {
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(60));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            every.tick().await;
            loop {
                every.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                inner.latency.log_minute();
                if let Some(l) = inner.lanes.get() {
                    l.log_minute();
                }
            }
        });
    }

    /// A print at `ts` (epoch ns) was applied: wakes the rocket task when it opens a new market
    /// second. One atomic load per print; a store and a wake about once a second. Called under
    /// the core lock (`Notify::notify_one` never waits).
    ///
    /// Prints do not arrive in time order: on the live feed about 9 % land after their second
    /// ended, some 10+ s late (2026-10-22 recording, SPCX/SOXL: `receive_ts - event_ts` p99
    /// ~10 s), and a replay of a recorded day plays them at the same arrival positions. Taken
    /// at face value each late print stepped this back and the next fresh one forward again,
    /// two stores and two wakes per late print instead of one a second, and in a replay a pass
    /// in between decided at the older second. So:
    ///
    /// - **Live** stores every print's second (the stalled-clock fallback in
    ///   [`Market::rocket_schedule`] wants a value a bogus far-future stamp cannot pin; the next
    ///   print overwrites it) but never wakes the task: it is paced by the wall, and a wake can
    ///   only make it look at the same schedule again.
    /// - **Replay** ignores a print up to [`LATE_PRINT_WINDOW_S`] behind the newest second (a
    ///   late arrival, not a move in time); one further back is followed down. A seek resets
    ///   the value anyway (`FeedItem::Reset`).
    fn wake_rocket(&self, ts: i64) {
        let sec = ts.div_euclid(1_000_000_000);
        let cur = self.0.rocket_print_sec.load(Ordering::Relaxed);
        if cur == sec {
            return;
        }
        if self.0.mode == ClockMode::Live {
            self.0.rocket_print_sec.store(sec, Ordering::Relaxed);
            return;
        }
        if cur != i64::MIN && sec < cur && cur - sec <= LATE_PRINT_WINDOW_S {
            return;
        }
        self.0.rocket_print_sec.store(sec, Ordering::Relaxed);
        self.0.rocket_wake.notify_one();
    }

    /// The market clock a Runners decision runs at (epoch ns). Live: the provider's clock is a
    /// wall sample taken once a second on a free-running timer, so it lags the wall by 0–1 s;
    /// it is carried forward by the wall time since it was set (at most
    /// [`CLOCK_EXTRAPOLATION_MAX`]), which is what the provider would read now. A burst boundary
    /// or a shelf slot (decided by this clock alone) is then decided when due, not up to a second
    /// later. Replay: the virtual clock (speed, pauses and steps are the driver's), or the start
    /// of the newest print's second when that is later: the driver sends its clock every 250 ms
    /// of wall time, and a print of the next second already proves this one over (a replay has
    /// no late prints). Without it the rocket task, woken by that print, would see the second
    /// still open (the Runners tape's newest print counts only in-band symbols) and decide it a
    /// second later.
    /// Live: how far the market's ingest ran behind the stream reader at the newest applied
    /// event (ms), `None` in replay or before the first event. Everything decided at the market
    /// clock (the Runners board, the shelves, the halt watcher) is at least this late in wall
    /// time: on 2026-11-27 from 09:30 it was ~20-35 s, and every push was that late although the
    /// alerts task queued each within ~0.1 s of the decision.
    pub fn ingest_lag_ms(&self) -> Option<f64> {
        let ns = self.0.ingest_lag_ns.load(Ordering::Relaxed);
        (ns != i64::MIN).then(|| ns as f64 / 1e6)
    }

    fn decision_now(&self, clock: &ClockState) -> i64 {
        if self.0.mode != ClockMode::Live {
            let printed = self
                .0
                .rocket_print_sec
                .load(Ordering::Relaxed)
                .saturating_mul(1_000_000_000);
            return clock.now.0.max(printed);
        }
        let since = self
            .0
            .clock_set
            .lock()
            .expect("clock stamp")
            .map_or(Duration::ZERO, |t| {
                if self.0.clock_frozen.load(Ordering::Relaxed) {
                    Duration::from_nanos(self.0.bench_since_ns.load(Ordering::Relaxed) as u64)
                } else {
                    t.elapsed()
                }
            })
            .min(CLOCK_EXTRAPOLATION_MAX);
        clock.now.0.saturating_add(since.as_nanos() as i64)
    }

    /// The rocket task's schedule: the newest market second (epoch s) whose Runners decision is
    /// due, and how long to sleep before looking again once it is decided. Live, a second is due
    /// [`ROCKET_SETTLE`] after it ends by [`Market::decision_now`], and the sleep runs to the next
    /// such instant (live market time runs at wall speed). Replay, a second is due once the
    /// virtual clock or a print has moved past it (both in [`Market::decision_now`]); the sleep
    /// is the idle poll (the next print's wake usually comes first). `None` before the first
    /// clock.
    fn rocket_schedule(&self) -> Option<(i64, Duration)> {
        const SEC: i64 = 1_000_000_000;
        let clock = self.clock()?;
        let now = self.decision_now(&clock);
        if self.0.mode == ClockMode::Live {
            let settle = ROCKET_SETTLE.as_nanos() as i64;
            let due = (now - settle).div_euclid(SEC) - 1;
            let next = (due + 2) * SEC + settle;
            let wait = Duration::from_nanos((next - now).clamp(1_000_000, SEC) as u64);
            // A provider clock that stopped (past CLOCK_EXTRAPOLATION_MAX) while prints still
            // flow must not stop the board: a print of second P proves P - 2 over by a whole
            // second, so the board keeps deciding, a second late, off the prints alone (as the
            // 1 Hz tick did through the Runners tape's newest print).
            let printed = self.0.rocket_print_sec.load(Ordering::Relaxed);
            return Some((due.max(printed.saturating_sub(2)), wait));
        }
        Some((now.div_euclid(SEC) - 1, ROCKET_IDLE_POLL))
    }

    fn spawn_detection_task(&self) {
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(250));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                Market(inner).publish_detection();
            }
        });
    }

    /// Every `every` (wall time): re-read changed archive metadata, then, with
    /// `REPLAY_FOLLOW_LATEST`, follow a new latest day. Weak like the quotes task.
    fn spawn_meta_task(&self, every: Duration) {
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The first tick is immediate; startup has just read everything.
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                let market = Market(inner);
                // Re-reading the closes file is ~10^5 entries of JSON: off the async workers.
                let m = market.clone();
                let _ = tokio::task::spawn_blocking(move || m.refresh_archive_meta()).await;
                if market.0.follow_latest {
                    market.follow_latest().await;
                }
            }
        });
    }

    /// Re-reads `assets.json` and `daily-closes.json` if either changed on disk since it was last
    /// read (two `stat`s otherwise). Called by the meta task (`ARCHIVE_META_CHECK_SECS`) and on
    /// every day switch, so a day imported tonight is quoted against its real previous close
    /// without a restart. Returns whether anything was reloaded.
    ///
    /// - Assets are swapped at once: they only name rows, and a row's name is sent when it enters
    ///   a client's view.
    /// - Closes become the index of the next rebuild's board (seek, day switch) and are handed
    ///   to the running board too ([`QuoteBoard::set_closes`]: a row whose reference changed
    ///   resends it, and the chart's `prevClose` reads the same index, so both follow at once).
    /// - A file that fails to read keeps the previous contents (logged): the maintainer writes
    ///   atomically, so an unreadable file is a real problem, and wiping every name or reference
    ///   over it would make it worse. A deleted file is a deliberate state and empties them.
    pub fn refresh_archive_meta(&self) -> bool {
        let Some(files) = &self.0.meta_files else {
            return false;
        };
        let [assets_changed, closes_file_changed, ledger_changed] = files.changed();
        // A new split in the ledger moves a previous close exactly like a new close does.
        let closes_changed = closes_file_changed || ledger_changed;
        let archive = &files.archive;
        if assets_changed {
            match archive.read_assets() {
                Ok(m) => {
                    let m: HashMap<String, AssetMeta> = m.unwrap_or_default().into_iter().collect();
                    tracing::info!(assets = m.len(), "assets.json changed: reloaded");
                    *self.0.assets.lock().expect("assets lock") = Arc::new(m);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "assets.json changed but is unreadable: keeping the names already loaded")
                }
            }
        }
        if closes_changed {
            match archive.read_daily_closes() {
                Ok(m) => {
                    let m = m.unwrap_or_default();
                    let (idx, dropped) = PrevCloses::new(&m);
                    let idx = idx.with_splits(load_splits(archive));
                    tracing::info!(
                        days = m.len(),
                        first = ?m.keys().next(),
                        last = ?m.keys().next_back(),
                        symbols = idx.symbols(),
                        dropped,
                        "daily-closes.json changed: reloaded"
                    );
                    let idx = Arc::new(idx);
                    *self.0.closes.lock().expect("closes lock") = idx.clone();
                    let mut core = self.0.core();
                    core.quotes.set_closes(idx);
                    // A step of its own in the sequence: the rows it changed go out in the next
                    // `quotes.update`, stamped with this seq, and a connection forwards only
                    // updates newer than its snapshot. Without the bump a paused replay (seq
                    // standing still) would hold the update back from every client whose
                    // snapshot predates the reload, while one taken after it already has it.
                    core.seq += 1;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "daily-closes.json changed but is unreadable: keeping the closes already loaded")
                }
            }
        }
        if assets_changed || closes_changed {
            let luld = self.luld_inputs();
            self.0.core().engine.set_luld_inputs(Some(luld));
        }
        assets_changed || closes_changed
    }

    /// `REPLAY_FOLLOW_LATEST=1`: when the catalog's latest ready day is newer than any latest day
    /// seen before, switch the replay to it, exactly as the app's day menu would (so it resets
    /// the paper account and every client resyncs). A day is followed once: switching back to an
    /// older day by hand stays put until the next new day arrives. Returns whether it switched.
    pub async fn follow_latest(&self) -> bool {
        // Not before it is opened: the switch would wait for a driver nobody is reading. The day
        // stays unseen, so the first check after that follows it.
        if self.asleep() {
            return false;
        }
        // Imported days only: a live recording offered as provisional is not "newly imported",
        // and following it would switch again (and reset the paper account) when its import lands.
        let Some(latest) = self.days().iter().rfind(|e| !e.provisional).map(|e| e.day) else {
            return false;
        };
        {
            let mut seen = self.0.latest_seen.lock().expect("latest lock");
            if seen.is_some_and(|s| latest <= s) {
                return false;
            }
            *seen = Some(latest);
        }
        if self.info().and_then(|i| i.day) == Some(latest) {
            return false;
        }
        tracing::info!(day = %latest, "REPLAY_FOLLOW_LATEST: switching the replay to the newly imported day");
        match self
            .control("day", Some(&Value::String(latest.to_string())))
            .await
        {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!(day = %latest, error = ?e, "REPLAY_FOLLOW_LATEST: the switch was refused");
                false
            }
        }
    }

    pub(crate) fn current_closes(&self) -> Arc<PrevCloses> {
        self.0.closes.lock().expect("closes lock").clone()
    }

    /// The LULD model's inputs from the current `assets.json` and `daily-closes.json`.
    pub(crate) fn luld_inputs(&self) -> Arc<dyn LuldInputs> {
        let assets = self.0.assets.lock().expect("assets lock").clone();
        LuldMeta::shared(assets, self.current_closes())
    }

    pub fn mode(&self) -> ClockMode {
        self.0.mode
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Outbound>> {
        self.0.tx.subscribe()
    }

    pub fn default_bin(&self) -> Price {
        self.0.bin
    }

    /// Benches only: sets the live market clock to `now`, as the provider's once-a-second
    /// `Clock` would. The memory bench replays a synthetic day far faster than real time, and the
    /// live provider stamps its own clock from the wall, so without this nothing that runs at the
    /// market clock (the Runners board, the shelves, fast moves) ever ticked in it: its shelves
    /// held every print they were given, and their bounds went unmeasured.
    #[doc(hidden)]
    /// Benches only: decide at the provider's clock exactly, never extrapolated by the wall time
    /// since it was set (`Market::decision_now`), so two runs of a recorded window decide alike.
    #[doc(hidden)]
    pub fn bench_freeze_clock(&self) {
        self.0.clock_frozen.store(true, Ordering::Relaxed);
    }

    pub fn bench_set_clock(&self, now: UnixNanos) {
        *self.0.clock_set.lock().expect("clock stamp") = Some(std::time::Instant::now());
        *self.0.clock.lock().expect("clock lock") = Some(ClockState {
            mode: self.0.mode,
            now,
            speed: market_providers::Speed::Times(1),
            playing: true,
            day: None,
            start: None,
            end: None,
            finished: false,
            events: 0,
        });
    }

    /// Benches only: what the live provider's once-a-wall-second idle tick delivers, the mark
    /// (`Advance`) and the `Clock`, through the real ingest. [`Market::bench_set_clock`] only
    /// sets the clock, so the engine's interval sweep and stock context's advance never ran in a
    /// bench, and growth paced by them went unmeasured.
    #[doc(hidden)]
    pub fn bench_tick(&self, now: UnixNanos) {
        self.apply(FeedItem::Advance(now));
        self.apply(FeedItem::Clock(ClockState {
            mode: self.0.mode,
            now,
            speed: market_providers::Speed::Times(1),
            playing: true,
            day: None,
            start: None,
            end: None,
            finished: false,
            events: 0,
        }));
    }

    pub fn clock(&self) -> Option<ClockState> {
        self.0.clock.lock().expect("clock lock").clone()
    }

    pub fn clock_frame(&self) -> Option<String> {
        self.clock()
            .map(|c| clock_frame(&c, self.scope_mode(), self.loading()))
    }

    /// [`Market::clock_frame`], only while a day loads.
    pub fn loading_frame(&self) -> Option<String> {
        let loading = self.loading()?;
        let clock = self.clock()?;
        Some(clock_frame(&clock, self.scope_mode(), Some(loading)))
    }

    /// The instant a replay's running rebuild ends at.
    pub(crate) fn loading_to(&self) -> Option<UnixNanos> {
        self.0
            .loading
            .lock()
            .expect("loading lock")
            .as_ref()
            .map(|l| l.target)
    }

    /// A replay switched day and its `Reset` has not loaded the new day's evidence yet.
    pub(crate) fn evidence_due(&self) -> bool {
        self.0.evidence_due.load(Ordering::Relaxed)
    }

    fn loading(&self) -> Option<ReplayLoading> {
        self.0.loading.lock().expect("loading lock").clone()
    }

    /// The replay is in use: a client connected to it, or a control arrived. Its day is read from
    /// here on, to the place the last process saved ([`crate::practice_state`]).
    ///
    /// Why (2026-12-28): every start re-read the saved day to its saved instant whether or not
    /// anyone practised. A whole-market day paused in the evening is ~38 million events: 44 minutes
    /// of work before the open, and gigabytes held through the live session for nobody.
    ///
    /// Until then the ingest does not take the driver's items, so the driver waits on its full
    /// channel, nothing is built, and there is no clock: the practice keeper saves nothing, and the
    /// saved file keeps its place.
    pub fn wake(&self) {
        if self.0.asleep.swap(false, Ordering::AcqRel) {
            tracing::info!("replay: opened, loading its day");
            self.0.woken.notify_one();
        }
    }

    /// A replay nobody has opened since the start ([`Market::wake`]).
    pub fn asleep(&self) -> bool {
        self.0.asleep.load(Ordering::Acquire)
    }

    /// Marks a rebuild to `target` as under way and tells every client, over the clock they
    /// already show (its closing `Clock` clears it).
    fn announce_loading(&self, target: &ClockState) {
        if self.0.mode != ClockMode::Replay {
            return;
        }
        *self.0.loading.lock().expect("loading lock") = Some(ReplayLoading {
            day: self.info().and_then(|i| i.day).map(|d| d.to_string()),
            to: target.now.millis(),
            target: target.now,
        });
        // The first load after a start has no clock to say it over, and a page without one shows
        // neither the day nor that it is loading. Set after `loading`, so the practice keeper
        // never sees this clock as a place.
        self.0
            .clock
            .lock()
            .expect("clock lock")
            .get_or_insert_with(|| target.clone());
        if let Some(frame) = self.clock_frame() {
            let seq = self.0.core().seq;
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq,
                kind: OutKind::Clock(frame),
            }));
        }
    }

    /// The current provider description (a cheap `Arc` clone; the lock is released at once).
    pub fn info(&self) -> Option<Arc<ProviderInfo>> {
        self.0.info.lock().expect("info lock").clone()
    }

    fn known(&self, core: &Core, symbol: &str) -> bool {
        self.info()
            .is_some_and(|i| i.symbols.iter().any(|s| s == symbol))
            || core.engine.symbols().any(|s| s == symbol)
            || core.unloaded.contains_key(symbol)
    }

    /// Every symbol the provider knows, sorted, whether or not it is a candidate.
    fn all_symbols(&self, core: &Core) -> Vec<String> {
        let mut v: Vec<String> = self.info().map(|i| i.symbols.clone()).unwrap_or_default();
        v.extend(core.engine.symbols().map(String::from));
        v.extend(core.unloaded.keys().cloned());
        v.sort();
        v.dedup();
        v
    }

    /// The price band applied to every client-facing surface.
    pub fn band(&self) -> PriceBand {
        self.0.band
    }

    /// True when `symbol`'s latest price-qualifying trade at the clock is inside the band.
    /// A symbol with no such trade yet is not a candidate.
    pub fn is_candidate(&self, symbol: &str) -> bool {
        let core = self.0.core();
        Self::candidate_in(&core, self.0.band, symbol)
            || (self.known(&core, symbol) && self.candidates_out_of_scope()(symbol))
    }

    /// In the quick mode ([`ReplayScope`]), which stocks of the day outside the scope are still
    /// candidates: those whose previous close is inside the band. They have no price here (they
    /// are not replayed), but the ticker search must still offer them, and opening one scopes it
    /// in. Built once per list (the scope, the day and the closes read once), for symbols the
    /// caller already knows to be the day's. Whole market: none.
    fn candidates_out_of_scope(&self) -> impl Fn(&str) -> bool + use<> {
        let scope = self.0.scope.lock().expect("scope lock").symbols.clone();
        let day = self.info().and_then(|i| i.day);
        let closes = scope.as_ref().map(|_| self.current_closes());
        let band = self.0.band;
        move |symbol: &str| match (&scope, day, &closes) {
            (Some(scope), Some(day), Some(closes)) if !scope.contains(symbol) => closes
                .before(symbol, day)
                .is_some_and(|(_, p)| band.contains(p)),
            _ => false,
        }
    }

    /// A stock of the replay's day that the quick mode does not read (yet).
    fn out_of_scope(&self, core: &Core, symbol: &str) -> bool {
        let scoped_out = self
            .0
            .scope
            .lock()
            .expect("scope lock")
            .symbols
            .as_ref()
            .is_some_and(|s| !s.contains(symbol));
        scoped_out && self.known(core, symbol)
    }

    /// Puts back the quick mode chosen before a restart (`file` holds `chart` or `market`) and
    /// remembers `file` for the next choice. Nothing to do without a replay or a saved choice.
    pub async fn restore_scope(&self, file: std::path::PathBuf) {
        if self.0.control.is_none() {
            return;
        }
        let saved = std::fs::read_to_string(&file).ok();
        let _ = self.0.scope_file.set(file);
        if saved.as_deref().map(str::trim) == Some("chart") {
            match self.queue_control("scope", Some(&json!("chart"))).await {
                Ok(_) => tracing::info!("replay: the quick mode (this stock) restored"),
                Err(e) => {
                    tracing::warn!(error = ?e, "replay: the quick mode could not be restored")
                }
            }
        }
    }

    /// Writes the mode a `scope` control chose, for [`Market::restore_scope`].
    fn save_scope(&self, mode: &str) {
        if let Some(file) = self.0.scope_file.get()
            && let Err(e) = std::fs::write(file, mode)
        {
            tracing::warn!(file = %file.display(), error = %e, "replay: the quick mode choice was not saved");
        }
    }

    /// The quick mode's scope: the stocks read, or `None` for the whole market.
    pub fn scope(&self) -> Option<Vec<String>> {
        self.0
            .scope
            .lock()
            .expect("scope lock")
            .symbols
            .as_ref()
            .map(|s| s.iter().cloned().collect())
    }

    /// A chart asked for `symbol`, outside the scope: grow the scope by it, once. The command
    /// goes to the replay without waiting (this runs under the core lock); the rebuild's resync
    /// sends the chart its candles.
    fn ask_scope(&self, symbol: &str) {
        let Some(handle) = &self.0.control else {
            return;
        };
        let mut sc = self.0.scope.lock().expect("scope lock");
        let Some(current) = sc.symbols.clone() else {
            return;
        };
        if !sc.asked.insert(symbol.to_string()) {
            return;
        }
        let mut next: Vec<String> = current.iter().cloned().collect();
        next.extend(sc.asked.iter().cloned());
        next.sort();
        next.dedup();
        if let Err(e) = handle.try_command(Command::Scope(Some(next))) {
            // The replay's queue is full or it stopped: let a later ask try again.
            sc.asked.remove(symbol);
            tracing::warn!(symbol, error = %e, "replay: could not scope a stock in");
        }
    }

    fn candidate_in(core: &Core, band: PriceBand, symbol: &str) -> bool {
        core.last_price
            .get(symbol)
            .is_some_and(|p| band.contains(p.price))
    }

    /// The candidates: symbols currently inside the price band, sorted. This is the only symbol
    /// list clients get; out-of-band stocks never reach them.
    pub fn symbols(&self) -> Vec<String> {
        let outside = self.candidates_out_of_scope();
        let core = self.0.core();
        self.all_symbols(&core)
            .into_iter()
            .filter(|s| Self::candidate_in(&core, self.0.band, s) || outside(s))
            .collect()
    }

    pub(crate) fn apply(&self, item: FeedItem) {
        // An exchange's test issue is no stock: it never reaches a board, chart or alert (the
        // archiver, a process of its own, still records it).
        if let FeedItem::Event(e) = &item
            && e.symbol()
                .is_some_and(market_events::universe::is_test_issue)
        {
            return;
        }
        // The watchdog's stamps (`crate::watchdog`): an item that starts and never ends is a
        // stall, reported however it got stuck.
        self.0
            .ingest_watch
            .begin(crate::watchdog::ItemKind::of(&item));
        self.apply_item(item);
        self.0.ingest_watch.end();
    }

    /// The stall the ingest watchdog sees now (`crate::watchdog`), for `/api/health`: `None`
    /// while the ingest is healthy (or the watchdog is off).
    pub fn ingest_stall(&self) -> Option<Value> {
        self.0.ingest_watch.stall()
    }

    fn apply_item(&self, item: FeedItem) {
        let Some(lanes) = self.0.lanes.get() else {
            return self.apply_single(item);
        };
        match item {
            // The market's bulk: prints and quotes take the lanes' path. A print after a
            // provider error carries the recovery's status call, which the single path makes.
            FeedItem::Event(e @ (MarketEvent::Trade(_) | MarketEvent::Quote(_)))
                if !self.0.detection_error_recovery.load(Ordering::Relaxed) =>
            {
                self.apply_lanes(lanes, e)
            }
            // Everything else (statuses, corrections, cancels, clock marks, the replay's control
            // items, link changes) is rare: run with the lanes held, through the very code the
            // single-threaded ingest runs, which then sees every board as it would.
            item => {
                let _hold = self.0.hold_lanes();
                self.apply_single(item);
            }
        }
    }

    /// The ingest's part of a print or quote with the lanes on (`crate::lanes`): the calls
    /// [`Market::apply_single`] makes, in the same order, with the board and context calls sent
    /// to their lanes instead of made here. The lanes' ops are sent under the core lock, so a
    /// hold's park lands exactly between two items.
    fn apply_lanes(&self, lanes: &crate::lanes::Lanes, e: MarketEvent) {
        use crate::lanes::{BoardOp, ContextOp};
        let mut lag = None;
        if self.0.mode == ClockMode::Live
            && let Some(r) = receive_ts(&e)
        {
            let l = crate::observe::wall_now().saturating_sub(r.nanos());
            self.0.ingest_lag_ns.store(l, Ordering::Relaxed);
            self.0.latency.socket_to_apply.record(l);
            lag = Some(l);
        }
        let qualifying = match &e {
            MarketEvent::Trade(t) if t.effect().updates_ohlc => {
                Some((t.symbol.clone(), t.price, t.size, t.event_ts.millis()))
            }
            _ => None,
        };
        let context_closes = ((self.0.context_on.load(Ordering::Relaxed)
            || self.0.detection_on.load(Ordering::Relaxed))
            && matches!(e, MarketEvent::Trade(_)))
        .then(|| self.current_closes());
        let e = Arc::new(e);
        let event_started = std::time::Instant::now();
        // What the lanes measure their latency from: the reader's receive stamp when there is a
        // sane one (a recorded day replayed has stamps from its own day), else the start here.
        let arrived = lag
            .filter(|l| (0..60_000_000_000).contains(l))
            .and_then(|l| event_started.checked_sub(Duration::from_nanos(l as u64)))
            .unwrap_or(event_started);
        let (seq, ups, rebuilding) = {
            let mut core = self.0.core.lock().expect("core lock");
            for s in lanes.take_load_requests() {
                crate::history::request_load(self, &mut core, &s);
            }
            if let Some((symbol, price, ..)) = &qualifying {
                if let MarketEvent::Trade(t) = &*e {
                    note_last_price(&mut core.last_price, symbol, *price, t.event_ts);
                }
                if let MarketEvent::Trade(t) = &*e
                    && let Some(s) = t.session
                {
                    core.latest_trade_day = core.latest_trade_day.max(Some(s.date));
                }
            }
            let context_present = lanes.context_present.load(Ordering::Relaxed);
            // The board rows of a held print are the board lane's (BoardOp::Held).
            let held = crate::history::hold_unloaded_with(&mut core, &e, false);
            let preload = self.0.history.get().is_some_and(|h| h.preload);
            let mut ask_load = false;
            if held && let Some(symbol) = e.symbol() {
                // As in `apply_single`; the bursts' and shelves' want is the board lane's to
                // judge (it holds those boards), and it asks through `take_load_requests`.
                let ross_wants = context_present && preload;
                if self.0.detection_on.load(Ordering::Relaxed) || ross_wants {
                    crate::history::request_load(self, &mut core, symbol);
                } else {
                    ask_load = true;
                }
            }
            let journal = self.0.admissions.get();
            let capture_due = lanes.capture_due.load(Ordering::Relaxed) && context_present;
            if held {
                if !core.rebuilding {
                    self.offer_alerts(&e, &[], None);
                }
                if let Some(j) = journal
                    && crate::admit::is_fact_input(&e)
                {
                    j.record(&e, None, crate::observe::wall_now());
                }
                core.seq += 1;
                let (seq, rebuilding) = (core.seq, core.rebuilding);
                if matches!(&*e, MarketEvent::Trade(_)) {
                    lanes.send_board(BoardOp::Held {
                        seq,
                        e: e.clone(),
                        ask_load,
                        preload,
                        at: arrived,
                    });
                }
                if context_present {
                    match (&*e, &context_closes) {
                        (MarketEvent::Trade(t), Some(closes)) => {
                            lanes.send_context(ContextOp::Trade {
                                seq,
                                counted: Counted::from_effect(t),
                                e: e.clone(),
                                closes: closes.clone(),
                                held: true,
                                rebuilding,
                                at: arrived,
                            })
                        }
                        _ => {
                            if let Some(symbol) = e.symbol() {
                                lanes.send_context(ContextOp::Pending {
                                    seq,
                                    symbol: symbol.to_string(),
                                    rebuilding,
                                });
                            }
                        }
                    }
                }
                (seq, Vec::new(), rebuilding)
            } else {
                let candles = match &*e {
                    MarketEvent::Trade(t) => {
                        core.chart_watch.contains_key(&t.symbol)
                            || core.indicators.has_symbol(&t.symbol)
                            || core.chart_context.has_symbol(&t.symbol)
                    }
                    _ => true,
                };
                let (ups, revision) = core.engine.apply_revising_with(&e, candles);
                if !core.rebuilding {
                    self.offer_alerts(&e, &ups, revision.as_ref());
                }
                let mut counted = None;
                if let MarketEvent::Trade(t) = &*e
                    && let Some(ChartUpdate::Tape(row)) = ups.first()
                {
                    let c = Counted::from_tape(&row.counted);
                    core.quotes.apply_trade(t, c);
                    self.wake_rocket(t.event_ts.0);
                    counted = Some(c);
                }
                let mut lulds = Vec::new();
                for u in &ups {
                    match u {
                        ChartUpdate::Luld(l) => lulds.push(l.clone()),
                        // Only a status halts (ChartEngine::apply_status), and statuses take the
                        // single path; a halt here would be a new engine behaviour.
                        ChartUpdate::Halt(h) => {
                            debug_assert!(false, "a print or quote produced a halt");
                            tracing::error!(symbol = %h.symbol, "ingest lanes: a print or quote produced a halt; the boards miss it");
                        }
                        _ => {}
                    }
                }
                if let Some(rev) = &revision {
                    core.quotes.apply_revision(rev);
                }
                if let Some(j) = journal
                    && crate::admit::is_fact_input(&e)
                {
                    let v = match (&*e, ups.first()) {
                        (MarketEvent::Trade(_), Some(ChartUpdate::Tape(row))) => {
                            let c = Counted::from_tape(&row.counted);
                            Some((c.ohlc, c.volume))
                        }
                        _ => None,
                    };
                    j.record(&e, v, crate::observe::wall_now());
                }
                core.seq += 1;
                let (seq, rebuilding) = (core.seq, core.rebuilding);
                match counted {
                    Some(counted) => {
                        lanes.send_board(BoardOp::Trade {
                            seq,
                            e: e.clone(),
                            counted,
                            lulds,
                            at: arrived,
                        });
                        match &context_closes {
                            Some(closes) if context_present => {
                                lanes.send_context(ContextOp::Trade {
                                    seq,
                                    e: e.clone(),
                                    counted,
                                    closes: closes.clone(),
                                    held: false,
                                    rebuilding,
                                    at: arrived,
                                })
                            }
                            _ if capture_due => {
                                lanes.send_context(ContextOp::Capture { seq, rebuilding })
                            }
                            _ => {}
                        }
                    }
                    None => {
                        if !lulds.is_empty() {
                            lanes.send_board(BoardOp::Lulds {
                                seq,
                                lulds,
                                at: arrived,
                            });
                        }
                        if capture_due {
                            lanes.send_context(ContextOp::Capture { seq, rebuilding });
                        }
                    }
                }
                (
                    seq,
                    Self::serialize_unless_rebuilding(&mut core, ups),
                    rebuilding,
                )
            }
        };
        let event_took = event_started.elapsed();
        self.0.latency.apply.record(event_took.as_nanos() as i64);
        if let Some(l) = lag {
            self.0
                .latency
                .socket_to_done
                .record(l.saturating_add(event_took.as_nanos() as i64));
        }
        if event_took >= SLOW_HOLD {
            tracing::warn!(
                symbol = e.symbol().unwrap_or(""),
                total_ms = event_took.as_millis() as u64,
                updates = ups.len(),
                "slow event apply (core lock wait included)"
            );
        }
        if !rebuilding {
            self.send_all(seq, ups);
            // After the tape row went out, so a client sees the print before its fill.
            if let Some((symbol, price, size, t)) = qualifying {
                self.paper_print(&symbol, price, size, t);
            }
        }
        // No `refresh_detection(false)`: the context lane captures after each of its ops.
    }

    fn apply_single(&self, item: FeedItem) {
        // FeedItem::Link does not carry provider receipt time. For a live connection change,
        // this wrapper samples actual local admission before taking core; replay/fixture uses
        // the run clock. The distinction is recorded as an input/telemetry limitation.
        let status_at = matches!(&item, FeedItem::Link(_) | FeedItem::Error(_)).then(|| {
            if self.0.mode == ClockMode::Live {
                UnixNanos(crate::observe::wall_now())
            } else {
                let fallback = self
                    .info()
                    .and_then(|i| i.day)
                    .and_then(|day| market_events::session::et(day, 4, 0, 0, 0));
                self.0
                    .core()
                    .engine
                    .clock()
                    .or(fallback)
                    .unwrap_or_else(|| UnixNanos(crate::observe::wall_now()))
            }
        });
        match item {
            FeedItem::Event(e) => {
                let mut socket_lag = None;
                if self.0.mode == ClockMode::Live
                    && let Some(r) = receive_ts(&e)
                {
                    let lag = crate::observe::wall_now().saturating_sub(r.nanos());
                    self.0.ingest_lag_ns.store(lag, Ordering::Relaxed);
                    self.0.latency.socket_to_apply.record(lag);
                    socket_lag = Some(lag);
                }
                // A continuing provider without Link messages has demonstrably delivered a
                // fresh input again. Close only the error gap, preserve it in history, and let
                // the core requalify from post-gap windows. A documented link-down requires Up.
                let recover_error = self
                    .0
                    .detection_error_recovery
                    .swap(false, Ordering::Relaxed)
                    && !self.0.detection_link_down.load(Ordering::Relaxed);
                if recover_error {
                    *self.0.status.lock().expect("status lock") = ProviderStatus {
                        state: "running",
                        detail: Some("provider resumed; recorded error gap retained".into()),
                    };
                }
                // Price-band and paper-broker input: the same price rule the candles use (a
                // print that may not set OHLC, e.g. an odd lot or average-price report, can
                // neither move a stock into or out of the candidate set nor fill an order).
                let qualifying = match &e {
                    MarketEvent::Trade(t) if t.effect().updates_ohlc => {
                        Some((t.symbol.clone(), t.price, t.size, t.event_ts.millis()))
                    }
                    _ => None,
                };
                // The context board's previous closes, taken before `core` (lock order).
                let context_closes = ((self.0.context_on.load(Ordering::Relaxed)
                    || self.0.detection_on.load(Ordering::Relaxed))
                    && matches!(e, MarketEvent::Trade(_)))
                .then(|| self.current_closes());
                let event_started = std::time::Instant::now();
                let (seq, ups, rebuilding) = {
                    let mut core = self.0.core();
                    if recover_error && let Some(cx) = core.context.as_mut() {
                        cx.detection_status(
                            None,
                            market_providers::recorder::receive_time(&e),
                            true,
                            "provider_recovered",
                        );
                    }
                    if let Some((symbol, price, ..)) = &qualifying {
                        if let MarketEvent::Trade(t) = &e {
                            note_last_price(&mut core.last_price, symbol, *price, t.event_ts);
                        }
                        if let MarketEvent::Trade(t) = &e
                            && let Some(s) = t.session
                        {
                            core.latest_trade_day = core.latest_trade_day.max(Some(s.date));
                        }
                    }
                    // Live: a symbol whose archived history is not in the engine yet is held
                    // back (crate::history), and the paper broker still gets the print below.
                    let held = crate::history::hold_unloaded(&mut core, &e);
                    if held && let Some(symbol) = e.symbol() {
                        if let Some(cx) = core.context.as_mut() {
                            cx.set_history_pending(symbol, true);
                        }
                        // Discovery owns its need for history even with no chart and explicit
                        // preload off. The existing bounded per-symbol request goes to the
                        // off-core loader; this lock performs no file or provider I/O.
                        //
                        // So does the Ross board: a symbol printing now is history-pending
                        // (RVOL UNKNOWN) until it loads, and the background preload is ordered by
                        // the archive's past volume, so a restart's gappers — printing today,
                        // quiet before — came last, minutes after the open. One request per
                        // symbol (`request_load` keeps a flag), moved to the front. Only when the
                        // background preload is on: with it off the operator asked for loads on
                        // demand, and the board reports the symbol pending until one.
                        let ross_wants = core.context.is_some()
                            && self.0.history.get().is_some_and(|h| h.preload);
                        // And so do buying bursts: the detector does not gate a symbol before its
                        // day is rebuilt (crate::rocket::burst, "After a restart"), so a symbol
                        // printing in its band must not wait for the background preload.
                        // Volume shelves too (crate::zones, "After a restart": a symbol has no
                        // shelf state until its day is adopted), but like the Ross board only
                        // when the background preload is on: then this only moves it forward.
                        let preload = self.0.history.get().is_some_and(|h| h.preload);
                        let burst_wants = matches!(&e, MarketEvent::Trade(t)
                            if core.rocket.burst_wants_history(t)
                                || (preload && core.zones.wants_history(t)));
                        if self.0.detection_on.load(Ordering::Relaxed) || ross_wants || burst_wants
                        {
                            crate::history::request_load(self, &mut core, symbol);
                        }
                    }
                    // The admission journal, before anything can refuse the event: the sequence
                    // has to count every input this process took, held or applied, or a restore
                    // reading it would see holes that were never drops.
                    let journal = self.0.admissions.get();
                    // Route normalized documentary status even when chart history is unloaded;
                    // a closed chart or a held symbol cannot mask a halt from discovery.
                    // The News pending cards (crate::pending) see every status the same way, any
                    // status code (the quote resumption `Q` included).
                    if let MarketEvent::Status(s) = &e
                        && core.pending.enabled()
                        && let Some(symbol) = s.symbol.as_deref()
                    {
                        let Core {
                            pending, quotes, ..
                        } = &mut *core;
                        let reason = if s.reason.trim().is_empty() {
                            s.code.as_str()
                        } else {
                            s.reason.as_str()
                        };
                        pending.on_status(
                            symbol,
                            crate::pending::signal(s.kind, &s.code),
                            reason,
                            s.event_ts.millis(),
                            || {
                                quotes
                                    .get(symbol)
                                    .map(|r| (r.last.to_f64(), r.prev_close.map(|p| p.to_f64())))
                            },
                            crate::observe::wall_now() / 1_000_000,
                        );
                    }
                    if let MarketEvent::Status(s) = &e
                        && let Some(cx) = core.context.as_mut()
                    {
                        match s.kind {
                            market_events::StatusKind::Halt => cx.detection_status(
                                s.symbol.as_deref(),
                                s.receive_ts.unwrap_or(s.event_ts),
                                false,
                                "halt",
                            ),
                            market_events::StatusKind::Resume => cx.detection_status(
                                s.symbol.as_deref(),
                                s.receive_ts.unwrap_or(s.event_ts),
                                true,
                                "resume",
                            ),
                            _ => {}
                        }
                    }
                    // Stock context sees every print once, on arrival: a held one with its own
                    // verdict (it reaches the chart engine later, never the context again).
                    if held
                        && let (MarketEvent::Trade(t), Some(closes)) = (&e, context_closes.as_ref())
                        && let Some(cx) = core.context.as_mut()
                    {
                        cx.apply_trade(t, Counted::from_effect(t), closes);
                    }
                    // A correction or cancel of a symbol whose history is still loading reaches
                    // the scanner too. There is no chart engine state to resolve it against,
                    // which is why the scanner resolves against its own admissions; leaving this
                    // path out kept the hole open for exactly the symbols a restart is loading.
                    if held
                        && matches!(e, MarketEvent::Correction(_) | MarketEvent::Cancel(_))
                        && let Some(cx) = core.context.as_mut()
                    {
                        cx.apply_revision(&e, None, revision_admit(&e));
                    }
                    if held {
                        // Alerts watch every live symbol, loaded into the engine or not.
                        if !core.rebuilding {
                            self.offer_alerts(&e, &[], None);
                        }
                        if let Some(j) = journal
                            && crate::admit::is_fact_input(&e)
                        {
                            // The chart has not classified a held print yet. Its condition-only
                            // provisional count is not an authoritative acceptance: a restore
                            // must derive the actual chart verdict and label it unproven.
                            j.record(&e, None, crate::observe::wall_now());
                        }
                        core.seq += 1;
                        (core.seq, Vec::new(), core.rebuilding)
                    } else {
                        // A print's candle increments are read only for a symbol a chart slot
                        // shows (`serialize`), or one with indicator or chart-context demand;
                        // for the rest of the market they were built and dropped unread.
                        let candles = match &e {
                            MarketEvent::Trade(t) => {
                                core.chart_watch.contains_key(&t.symbol)
                                    || core.indicators.has_symbol(&t.symbol)
                                    || core.chart_context.has_symbol(&t.symbol)
                            }
                            _ => true,
                        };
                        let (ups, revision) = core.engine.apply_revising_with(&e, candles);
                        // A rebuild re-reads history: nothing in it is news, so alerts skip it.
                        // try_send under the lock is a few atomics, never a wait.
                        if !core.rebuilding {
                            self.offer_alerts(&e, &ups, revision.as_ref());
                        }
                        // The quote board takes the engine's verdict on the print (its tape row comes
                        // first in `ups`), so it excludes exactly what the candles exclude; and for a
                        // correction or cancel, the engine's account of what it removed or replaced,
                        // so the board's volume and last follow the revised candles exactly.
                        if let MarketEvent::Trade(t) = &e
                            && let Some(ChartUpdate::Tape(row)) = ups.first()
                        {
                            let counted = Counted::from_tape(&row.counted);
                            core.quotes.apply_trade(t, counted);
                            core.pressure.apply_trade(t, counted);
                            core.rocket.apply_trade(t, counted);
                            core.zones.apply_trade(t, counted);
                            core.mp5.apply_trade(t, counted);
                            if core.rebuilding && self.0.mode == ClockMode::Replay {
                                Self::tick_hod_rebuilding(&mut core, t.event_ts.0);
                            }
                            core.hod.apply_trade(t, counted);
                            self.wake_rocket(t.event_ts.0);
                            if let (Some(closes), Some(cx)) =
                                (context_closes.as_ref(), core.context.as_mut())
                            {
                                cx.apply_trade(t, counted, closes);
                            }
                        }
                        for u in &ups {
                            if let ChartUpdate::Halt(h) = u {
                                core.pressure.apply_halt(&h.symbol, &h.halt);
                                if let Some(cx) = core.context.as_mut() {
                                    cx.set_halted(&h.symbol, h.halt.end.is_none());
                                    // A T1 halt is news evidence (pillars-v6 `halt_t1`).
                                    cx.apply_halt_news(h);
                                }
                                let (halted, resumed_at) = core.pressure.halt_state(&h.symbol);
                                core.rocket.set_halted(&h.symbol, halted, resumed_at);
                                // The exchange-time ns, else the ms stamp (an older wire).
                                let ns = |n: i64, ms: i64| if n != 0 { n } else { ms * 1_000_000 };
                                core.rocket.apply_halt_span(
                                    &h.symbol,
                                    ns(h.halt.start_ns, h.halt.start),
                                    h.halt.end.map(|e| ns(h.halt.end_ns.unwrap_or(0), e)),
                                    &h.halt.reason,
                                );
                            }
                            // In order: a halt freezes the readings before the null band point
                            // that follows it clears the band (crate::pressure, "Halts").
                            if let ChartUpdate::Luld(l) = u {
                                core.pressure.apply_luld(&l.symbol, &l.point);
                            }
                        }
                        if let Some(rev) = &revision {
                            core.quotes.apply_revision(rev);
                        }
                        if let Some(j) = journal
                            && crate::admit::is_fact_input(&e)
                        {
                            let v = match (&e, ups.first()) {
                                (MarketEvent::Trade(_), Some(ChartUpdate::Tape(row))) => {
                                    let c = Counted::from_tape(&row.counted);
                                    Some((c.ohlc, c.volume))
                                }
                                _ => None,
                            };
                            j.record(&e, v, crate::observe::wall_now());
                        }
                        // The scanner is told whether or not the chart engine could resolve it:
                        // it resolves against its own admissions and uses the chart engine's
                        // answer only for the date's last price and high.
                        if matches!(e, MarketEvent::Correction(_) | MarketEvent::Cancel(_))
                            && let Some(cx) = core.context.as_mut()
                        {
                            cx.apply_revision(&e, revision.as_ref(), revision_admit(&e));
                        }
                        core.seq += 1;
                        let seq = core.seq;
                        (
                            seq,
                            Self::serialize_unless_rebuilding(&mut core, ups),
                            core.rebuilding,
                        )
                    }
                };
                let event_took = event_started.elapsed();
                self.0.latency.apply.record(event_took.as_nanos() as i64);
                if let Some(l) = socket_lag {
                    self.0
                        .latency
                        .socket_to_done
                        .record(l.saturating_add(event_took.as_nanos() as i64));
                }
                if event_took >= SLOW_HOLD {
                    tracing::warn!(
                        symbol = e.symbol().unwrap_or(""),
                        kind = match &e {
                            MarketEvent::Trade(_) => "trade",
                            MarketEvent::Quote(_) => "quote",
                            MarketEvent::Correction(_) => "correction",
                            MarketEvent::Cancel(_) => "cancel",
                            MarketEvent::Status(_) => "status",
                        },
                        total_ms = event_took.as_millis() as u64,
                        updates = ups.len(),
                        "slow event apply (core lock wait included)"
                    );
                }
                if !rebuilding {
                    self.send_all(seq, ups);
                    // After the tape row went out, so a client sees the print before its fill.
                    if let Some((symbol, price, size, t)) = qualifying {
                        self.paper_print(&symbol, price, size, t);
                    }
                }
            }
            FeedItem::Advance(t) => {
                let (seq, ups, rebuilding) = {
                    let mut core = self.0.core();
                    // A clock advance decides which barrier folds the prints admitted before it,
                    // so it is part of the order a restore has to reproduce.
                    if let Some(j) = self.0.admissions.get() {
                        j.record_clock(t, crate::observe::wall_now());
                    }
                    let held = std::time::Instant::now();
                    let ups = core.engine.advance_clock(t);
                    let engine_at = held.elapsed();
                    // The clock moves the bands too (the closing doubling window, the close, the
                    // end of a reference's 30 s hold, 09:35 without an opening print).
                    for u in &ups {
                        if let ChartUpdate::Luld(l) = u {
                            core.pressure.apply_luld(&l.symbol, &l.point);
                        }
                    }
                    let luld_at = held.elapsed();
                    let mut backlog = None;
                    if let Some(cx) = core.context.as_mut() {
                        cx.advance(t);
                        backlog = Some(cx.clock_telemetry());
                    }
                    let context_at = held.elapsed();
                    core.seq += 1;
                    let seq = core.seq;
                    let n_ups = ups.len();
                    let out = (
                        seq,
                        Self::serialize_unless_rebuilding(&mut core, ups),
                        core.rebuilding,
                    );
                    // The ingest holds the core lock for this; past LAG_GRACE (2 s) the live
                    // reader starts dropping events (market_providers::alpaca_stream::client).
                    let total = held.elapsed();
                    self.0.latency.advance.record(total.as_nanos() as i64);
                    if total >= SLOW_HOLD {
                        tracing::warn!(
                            at_ms = t.millis(),
                            total_ms = total.as_millis() as u64,
                            engine_ms = engine_at.as_millis() as u64,
                            luld_ms = (luld_at - engine_at).as_millis() as u64,
                            context_ms = (context_at - luld_at).as_millis() as u64,
                            serialize_ms = (total - context_at).as_millis() as u64,
                            updates = n_ups,
                            // The bulk re-evaluation left to the next calls, and the largest such
                            // backlog so far (stock_context::ClockBudget).
                            context_backlog = backlog.map_or(0, |b| b.backlog) as u64,
                            context_max_backlog = backlog.map_or(0, |b| b.max_backlog) as u64,
                            context_carried_over = backlog.map_or(0, |b| b.carried_over),
                            "slow clock advance under the core lock"
                        );
                    }
                    out
                };
                if !rebuilding {
                    self.send_all(seq, ups);
                }
            }
            FeedItem::Reset(target) => {
                self.announce_loading(&target);
                // The new day's evidence, as of the instant the rebuild ends at, before its board
                // is built and seeded from it (only with STOCK_CONTEXT; crate::evidence). It was
                // loaded on the `Source`, when the only clock was still the OLD day's: a switch to
                // an earlier day then judged its announcement checks as of days later, all of
                // them stale, and its gain and RVOL pillars stayed UNKNOWN (2026-12-26).
                if self.0.evidence_due.swap(false, Ordering::Relaxed) {
                    self.load_evidence(self.info().and_then(|i| i.day));
                }
                if self.0.mode == ClockMode::Replay {
                    self.load_hod_facts(self.info().and_then(|i| i.day));
                }
                self.0
                    .detection_error_recovery
                    .store(false, Ordering::Relaxed);
                self.0.detection_link_down.store(false, Ordering::Relaxed);
                // The visible clock stays where it was until the rebuild's closing `Clock`, so a
                // client never sees the target time over a half-rebuilt engine.
                {
                    let closes = self.current_closes();
                    // A seek rebuilds stock context from the re-read day, like the candles.
                    let board = self.new_context_board();
                    let rocket = self.new_rocket_board();
                    let mut core = self.0.core();
                    let seq = core.seq + 1;
                    // The slots keep their studies across the rebuild; only the values go (they
                    // were computed over the old engine), and the resync snapshots rebuild them.
                    let mut indicators = std::mem::take(&mut core.indicators);
                    indicators.clear_computed();
                    let mut chart_context = std::mem::take(&mut core.chart_context);
                    chart_context.clear_computed();
                    // rw-mp5-1's shares are the live day's (a replay never turns it on): kept.
                    let mp5 = std::mem::take(&mut core.mp5);
                    // So are the HOD scanner's live; a replay runs its day over.
                    let mut hod = std::mem::take(&mut core.hod);
                    if self.0.mode == ClockMode::Replay {
                        hod = hod.restart();
                    }
                    let pending = std::mem::take(&mut core.pending);
                    let chart_watch = std::mem::take(&mut core.chart_watch);
                    *core = Core::new(closes, self.luld_inputs());
                    core.mp5 = mp5;
                    core.hod = hod;
                    core.pending = pending;
                    core.chart_watch = chart_watch;
                    core.indicators = indicators;
                    core.chart_context = chart_context;
                    core.context = board;
                    core.rocket = rocket;
                    core.zones = self.new_zone_board();
                    core.seq = seq;
                    core.rebuilding = true;
                    // The replay went elsewhere in time: its newest print is no longer "now"
                    // (`Market::decision_now`); the rebuild's prints set it again.
                    self.0.rocket_print_sec.store(i64::MIN, Ordering::Relaxed);
                }
                self.refresh_detection(true);
                // A rescope ([`ReplayScope`]) did not move time: the account stays.
                if std::mem::take(&mut self.0.scope.lock().expect("scope lock").keep_paper) {
                    return;
                }
                self.0.opportunities.clear();
                // Time travel resets the account (contract). Announced now rather than at the
                // rebuild's end: the flat account is already the truth, and a command arriving
                // mid-rebuild then works on it.
                let mut paper = self.0.paper.lock().expect("paper lock");
                paper.reset();
                self.publish_paper(&paper, &[]);
            }
            // A seek forward (market_replay "Virtual time"): everything derived is kept and the
            // items that follow run the day on to the target, silent as a rebuild (the same
            // flag, so every channel holds back and the closing `Clock` resyncs every client
            // over the finished state). Before, a forward seek rebuilt from 04:00, which at
            // ~6x real time during the session took tens of minutes on a whole-market day.
            FeedItem::FastForward(target) => {
                self.announce_loading(&target);
                self.0.core().rebuilding = true;
                self.0.opportunities.clear();
                // Time travel resets the account, forward too (the same contract as a seek).
                let mut paper = self.0.paper.lock().expect("paper lock");
                paper.reset();
                self.publish_paper(&paper, &[]);
            }
            FeedItem::Clock(c) => {
                *self.0.loading.lock().expect("loading lock") = None;
                let frame = clock_frame(&c, self.scope_mode(), None);
                let now = c.now;
                *self.0.clock_set.lock().expect("clock stamp") = Some(std::time::Instant::now());
                *self.0.clock.lock().expect("clock lock") = Some(c);
                let (seq, resync) = {
                    let mut core = self.0.core();
                    if let Some(cx) = core.context.as_mut() {
                        cx.advance(now);
                    }
                    let resync = std::mem::take(&mut core.rebuilding);
                    if resync {
                        // Every subscriber takes a fresh quotes.snapshot on the Resync below, and
                        // the rows the rebuild changed are in it: drop them rather than resend
                        // them all in the next update.
                        let band = self.0.band;
                        core.quotes.mark_all_sent(band);
                        // Likewise every chart.levels / chart.zones goes out fresh with the
                        // resync snapshots. What a snapshot taken mid-rebuild left behind (the
                        // values the skip rules compare with, the "last sent" a later change is
                        // compared with) belongs to a partial engine that the rebuild's
                        // increments, which the study does not follow, have since moved past.
                        core.chart_context.clear_computed();
                        // And the scanner's rows of the rebuild: they are in its snapshot.
                        if self.0.mode == ClockMode::Replay {
                            Self::tick_hod_rebuilding(&mut core, now.0);
                            core.hod.take_update();
                        }
                    }
                    (core.seq, resync)
                };
                if resync {
                    self.refresh_detection(true);
                    // The rebuild is over: the rocket task, whose passes it refused, decides at
                    // the target time now rather than at its next idle poll.
                    self.0.rocket_wake.notify_one();
                }
                let _ = self.0.tx.send(Arc::new(Outbound {
                    seq,
                    kind: OutKind::Clock(frame),
                }));
                if resync {
                    let _ = self.0.tx.send(Arc::new(Outbound {
                        seq,
                        kind: OutKind::Resync,
                    }));
                }
            }
            FeedItem::Source(src) => {
                let same_day = self.info().and_then(|i| i.day) == Some(src.day);
                let scope = src
                    .scope
                    .as_ref()
                    .map(|v| Arc::new(v.iter().cloned().collect::<BTreeSet<_>>()));
                let rescoped = {
                    let mut sc = self.0.scope.lock().expect("scope lock");
                    let changed = sc.symbols != scope;
                    sc.asked
                        .retain(|s| !scope.as_ref().is_some_and(|set| set.contains(s)));
                    if scope.is_none() {
                        sc.asked.clear();
                    }
                    sc.symbols = scope;
                    // Same day, another scope: a rescope ([`ReplayScope`]), not a day switch.
                    sc.keep_paper = same_day && changed;
                    sc.keep_paper
                };
                if rescoped {
                    tracing::info!(day = %src.day, scope = ?src.scope, "replay rescoped");
                    *self.0.info.lock().expect("info lock") =
                        Some(Arc::new(ProviderInfo::replay(&src)));
                    return;
                }
                // A day switch. Only the description changes here; the `Reset` right behind it
                // drops the old day's derived state and the closing `Clock` resyncs every client.
                tracing::info!(day = %src.day, source = %src.label, symbols = src.symbols.len(), scope = ?src.scope, "replay switched day");
                // Before the `Reset` behind it builds the new day's board: a day imported since
                // the last check gets the closes file that came with it.
                self.refresh_archive_meta();
                self.0.evidence_due.store(true, Ordering::Relaxed);
                *self.0.info.lock().expect("info lock") =
                    Some(Arc::new(ProviderInfo::replay(&src)));
            }
            FeedItem::Error(e) => {
                self.0.detection_error_recovery.store(
                    self.0.detection_on.load(Ordering::Relaxed)
                        && !self.0.detection_link_down.load(Ordering::Relaxed),
                    Ordering::Relaxed,
                );
                if let Some(cx) = self.0.core().context.as_mut() {
                    cx.detection_status(
                        None,
                        status_at.expect("status time"),
                        false,
                        "provider_error",
                    );
                }
                tracing::error!(error = %e, "market data provider error");
                *self.0.status.lock().expect("status lock") = ProviderStatus {
                    state: "error",
                    detail: Some(e),
                };
            }
            FeedItem::Link(l) => {
                match l.state {
                    LinkState::Up => {
                        self.0.detection_link_down.store(false, Ordering::Relaxed);
                        self.0
                            .detection_error_recovery
                            .store(false, Ordering::Relaxed);
                    }
                    LinkState::Down => {
                        self.0.detection_link_down.store(true, Ordering::Relaxed);
                        self.0
                            .detection_error_recovery
                            .store(false, Ordering::Relaxed);
                    }
                    LinkState::Connecting => {}
                }
                if let Some(cx) = self.0.core().context.as_mut() {
                    match l.state {
                        LinkState::Up => cx.detection_status(
                            None,
                            status_at.expect("status time"),
                            true,
                            "link_up",
                        ),
                        LinkState::Down => cx.detection_status(
                            None,
                            status_at.expect("status time"),
                            false,
                            "link_down",
                        ),
                        LinkState::Connecting => {}
                    }
                }
                // Live only. "reconnecting" is distinct from "error": the source is retrying on
                // its own, and clients keep what they have rather than falling back to a fixture.
                let state = match l.state {
                    LinkState::Connecting => "starting",
                    LinkState::Up => "running",
                    LinkState::Down => "reconnecting",
                };
                match l.state {
                    LinkState::Down => {
                        tracing::warn!(detail = ?l.detail, "live market data disconnected")
                    }
                    _ => tracing::info!(state, detail = ?l.detail, "live market data link"),
                }
                *self.0.status.lock().expect("status lock") = ProviderStatus {
                    state,
                    detail: l.detail,
                };
            }
        }
        // Take every significant core transition whether anyone is watching or not. JSON,
        // actual emission stamping and durable append happen after core has been released.
        self.refresh_detection(false);
    }

    /// [`Market::serialize`], except during a rebuild, where nothing is broadcast: then only the
    /// tape rows are serialized (for the per-symbol history the next snapshot sends) and the
    /// candle increments are dropped unserialized. Same state either way; it only makes a rebuild
    /// cheaper (a seek, a day switch, and above all the live journal's restore of a whole-market
    /// day, where serializing every increment was about a third of the time).
    fn serialize_unless_rebuilding(core: &mut Core, ups: Vec<ChartUpdate>) -> Vec<OutKind> {
        // The indicators follow every increment, also during a rebuild: a series built by a
        // snapshot taken mid-rebuild has to stay in step with the engine until the resync.
        // A symbol with no chart is one hash lookup; no studies at all, nothing.
        let indicators = core.indicators.on_updates(&ups);
        if !core.rebuilding {
            // Levels and zones are recomputed from the engine, never folded, so a rebuild does not
            // need them in step: its resync snapshots compute them afresh.
            let context = {
                let Core {
                    engine,
                    quotes,
                    chart_context,
                    ..
                } = &mut *core;
                let pc = |s: &str, d: NaiveDate| quotes.prev_close_on(s, d).map(Price::to_f64);
                chart_context.on_updates(engine, &pc, &ups, std::time::Instant::now())
            };
            let mut out = Self::serialize(core, ups);
            // After the candle frames of the same apply, so a client has the bar before its
            // values (it joins them by `t`).
            out.extend(indicators.into_iter().map(|m| OutKind::Indicator {
                symbol: m.key.symbol,
                timeframe: m.key.timeframe,
                rth: m.key.rth,
                json: m.json,
                increment: m.increment,
            }));
            out.extend(context.into_iter().map(OutKind::from));
            return out;
        }
        for u in ups {
            core.record_tape_update(u);
        }
        Vec::new()
    }

    /// Serializes increments once and records tape rows in the per-symbol history. Only the
    /// increments of a symbol some chart slot shows ([`Core::chart_watch`]) are broadcast; every
    /// other one is dropped here, unserialized, except that a tape row still goes to the history.
    fn serialize(core: &mut Core, ups: Vec<ChartUpdate>) -> Vec<OutKind> {
        ups.into_iter()
            .filter_map(|u| {
                let watched = core.chart_watch.contains_key(u.symbol());
                if !watched {
                    // A tape row still goes to the history, serialized only if read.
                    core.record_tape_update(u);
                    return None;
                }
                let json = serde_json::to_string(&u).expect("wire types serialize");
                if let ChartUpdate::Tape(t) = &u {
                    core.record_tape(&t.symbol, TapeEntry::Json(json.clone()));
                }
                // Tape rows, `chart.halt` and `chart.luld` have no timeframe, so every
                // subscriber of the symbol gets them whatever timeframe it watches.
                let (symbol, timeframe) = (u.symbol().to_string(), u.timeframe());
                Some(OutKind::Chart {
                    symbol,
                    timeframe,
                    update: Box::new(u),
                    json,
                })
            })
            .collect()
    }

    fn send_all(&self, seq: u64, items: Vec<OutKind>) {
        for kind in items {
            // No receivers is fine (nobody connected).
            let _ = self.0.tx.send(Arc::new(Outbound { seq, kind }));
        }
    }

    /// One price-qualifying print for the simulated broker. A big order fills over many prints:
    /// its progress goes out at most every [`PAPER_PROGRESS`], anything else at once.
    fn paper_print(&self, symbol: &str, price: Price, size: u64, t: i64) {
        self.0
            .opportunities
            .print(symbol, price.to_f64(), t.saturating_mul(1_000_000));
        let mut paper = self.0.paper.lock().expect("paper lock");
        let mut out = paper.on_trade(symbol, price, size, t);
        // Before the state goes out: it names the newest trade, and clients then ask for it.
        let closed = !out.trades.is_empty();
        self.0.trades.record(std::mem::take(&mut out.trades));
        let mut desk = self.0.paper_desk.lock().expect("paper desk lock");
        if let Some(id) = &out.short {
            desk.notice = Some(paper_notice("Order stopped", id));
        }
        if out.changed && desk.unsent.is_none() {
            desk.unsent = Some(std::time::Instant::now());
        }
        // Checked on every print of any stock, so the last part of a fill is never left unsent.
        let due = desk.unsent.is_some_and(|s| s.elapsed() >= PAPER_PROGRESS);
        let progress = out.finished.is_empty() && out.fills.len() == 1 && !out.settled;
        if due || closed || (out.changed && !progress) {
            desk.unsent = None;
            drop(desk);
            self.publish_paper(&paper, &out.finished);
        }
    }

    /// The simulator's `paper.state` with the latest refusal, judged fresh or not now.
    fn simulator_state(&self, paper: &Broker) -> String {
        let mut state = paper.state();
        let now = crate::observe::wall_now().div_euclid(1_000_000);
        state.notice = self
            .0
            .paper_desk
            .lock()
            .expect("paper desk lock")
            .notice
            .clone();
        if let Some(n) = &mut state.notice {
            n.fresh = (0..=PAPER_NOTICE_FRESH_MS).contains(&(now - n.at));
        }
        state.last_trade_id = Some(self.0.trades.last_id());
        serde_json::to_string(&state).expect("paper state serializes")
    }

    /// This market's past practice trades.
    pub fn trades(&self) -> &crate::trade_log::TradeLog {
        &self.0.trades
    }

    /// Broadcasts the current `paper.state`, then one `paper.fill` per finished order. Called with the
    /// paper lock held, so frames from the ingest task and from commands go out in `seq` order.
    fn publish_paper(&self, paper: &Broker, fills: &[Fill]) {
        // Routed to Alpaca paper: the simulator's frames would replace the clients' Alpaca state.
        if self.paper_route().is_some() {
            return;
        }
        let mut frames = vec![self.simulator_state(paper)];
        frames.extend(
            fills
                .iter()
                .map(|f| serde_json::to_string(&PaperFill::from(f)).expect("fill serializes")),
        );
        for frame in frames {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Paper(frame),
            }));
        }
    }

    /// The current `paper.state` frame (sent to a connection right after `welcome`).
    pub fn paper_state_frame(&self) -> String {
        if let Some(route) = self.paper_route() {
            return route.state_frame();
        }
        let paper = self.0.paper.lock().expect("paper lock");
        self.simulator_state(&paper)
    }

    /// The order route, when this (live) market sends chart orders to Alpaca paper.
    pub fn paper_route(&self) -> Option<alpaca_paper::Service> {
        self.0.paper_route.read().expect("route lock").clone()
    }

    /// Switches where chart orders go, then sends every connection the now-current
    /// `paper.state` (clients replace their copy). Refused (false) on any market that is not
    /// live: replay orders never reach a broker.
    pub fn set_paper_route(&self, route: Option<alpaca_paper::Service>) -> bool {
        if route.is_some() && self.mode() != ClockMode::Live {
            tracing::error!(
                "refused to route a {:?} market's orders to Alpaca paper",
                self.mode()
            );
            return false;
        }
        {
            let mut r = self.0.paper_route.write().expect("route lock");
            if r.is_none() && route.is_none() {
                return true;
            }
            *r = route;
        }
        // The write lock is released first: the route's own publisher reads it.
        let frame = self.paper_state_frame();
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq: 0,
            kind: OutKind::Paper(frame),
        }));
        true
    }

    /// Frames from the Alpaca paper route; dropped unless it is this market's current route
    /// (the owner switched back to the simulator).
    pub fn publish_route_frames(&self, frames: Vec<String>) {
        if self.paper_route().is_none() {
            return;
        }
        for frame in frames {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: 0,
                kind: OutKind::Paper(frame),
            }));
        }
    }

    /// The broker's notion of "now" for commands: the virtual (replay) or wall (live) clock the
    /// provider publishes, in epoch ms. 0 before any clock exists (an idle market).
    fn paper_now(&self) -> i64 {
        self.clock().map_or(0, |c| c.now.millis())
    }

    /// Where the simulator gets a stock's spread when an order is placed (both markets: Alpaca
    /// serves quotes for any past instant too).
    pub fn set_paper_quotes(&self, source: crate::spread::QuoteSource) {
        let _ = self.0.paper_quotes.set(source);
    }

    /// `order.place` as a client sends it: the stock's spread at this market's own clock is fetched
    /// first (`crate::spread`: normally well under half a second, 1.5 s at most), so a market
    /// order pays the ask. No source, or no quote in the last minute: the recent prints decide.
    pub fn paper_submit(&self, cmd: PlaceCommand) {
        let source = self.0.paper_quotes.get().cloned();
        let (Some(source), Ok(rt)) = (source, tokio::runtime::Handle::try_current()) else {
            self.paper_place(cmd);
            return;
        };
        let market = self.clone();
        rt.spawn(async move {
            let symbol = cmd.symbol.trim().to_ascii_uppercase();
            let at = market.paper_now().saturating_mul(1_000_000);
            let quotes = source
                .quotes_before(&symbol, at, crate::spread::MAX_AGE_NS)
                .await;
            let bp = quotes.and_then(|q| crate::spread::at_fire(q, at));
            // Only a stock of this market gets a tape. Looked up before the paper lock, as in
            // `paper_place`.
            let known = {
                let core = market.0.core();
                market.known(&core, &symbol)
            };
            if known {
                let mut paper = market.0.paper.lock().expect("paper lock");
                paper.set_spread(&symbol, bp.map(|b| f64::from(b) / 10_000.0));
            }
            market.paper_place(cmd);
        });
    }

    /// `order.place`. Always changes the state (a failing order is created `rejected`), so this
    /// always broadcasts. Returns the new order's id.
    pub fn paper_place(&self, cmd: PlaceCommand) -> String {
        let order = cmd.into_new_order();
        // Looked up before taking the paper lock: `known` needs the core lock, and the two are
        // never nested. "Known" is the full symbol list, candidates or not.
        let (known, last) = {
            let core = self.0.core();
            let last = core.last_price.get(&order.symbol).map(|p| p.price);
            (self.known(&core, &order.symbol), last)
        };
        let now = self.paper_now();
        let mut paper = self.0.paper.lock().expect("paper lock");
        if let Some(last) = last {
            paper.set_last(&order.symbol, last);
        }
        let id = paper.place(order, now, |_| known);
        let refused = paper.order(&id).and_then(|o| o.reject_reason);
        if let Some(r) = refused {
            self.0.paper_desk.lock().expect("paper desk lock").notice = Some(NoticeWire {
                at: crate::observe::wall_now().div_euclid(1_000_000),
                text: format!("Order refused: {}", CommandError::Invalid(r).message()),
                order_id: Some(id.clone()),
                fresh: true,
            });
        }
        self.publish_paper(&paper, &[]);
        id
    }

    /// `order.modify`. On error nothing changed and nothing is broadcast.
    pub fn paper_modify(&self, cmd: ModifyCommand) -> Result<(), CommandError> {
        let (id, m) = cmd.into_modify();
        let now = self.paper_now();
        let mut paper = self.0.paper.lock().expect("paper lock");
        paper.modify(&id, m, now)?;
        self.publish_paper(&paper, &[]);
        Ok(())
    }

    /// `order.cancel`. On error nothing changed and nothing is broadcast.
    pub fn paper_cancel(&self, id: &str) -> Result<(), CommandError> {
        let now = self.paper_now();
        let mut paper = self.0.paper.lock().expect("paper lock");
        paper.cancel(id, now)?;
        self.publish_paper(&paper, &[]);
        Ok(())
    }

    /// The simulator's account size (crate::trading, `simulatorAccount`): now when the account is
    /// untouched, else at its next reset ([`paper_broker::Broker::set_starting_cash`]).
    pub fn set_paper_starting_cash(&self, micros: i128) {
        let mut paper = self.0.paper.lock().expect("paper lock");
        if paper.set_starting_cash(micros) {
            self.publish_paper(&paper, &[]);
        }
    }

    /// The simulator's daily loss limit (crate::trading, `dailyLossPct`), from the next order.
    pub fn set_paper_daily_loss(&self, pct: f64) {
        let mut paper = self.0.paper.lock().expect("paper lock");
        if paper.set_daily_loss_limit(pct) {
            self.publish_paper(&paper, &[]);
        }
    }

    /// What each simulated trade costs (crate::trading, `practiceTrading`), from the next trade.
    pub fn set_paper_fee(&self, micros: i128) {
        self.0.paper.lock().expect("paper lock").set_fee(micros);
    }

    /// The simulated account and the replay's place, as one moment. `None` while a replay rebuilds:
    /// the account is already the new time's and the clock still the old one's.
    fn practice_saved(&self) -> Option<crate::practice_state::Saved> {
        let paper = self.0.paper.lock().expect("paper lock");
        let place = if self.0.mode == ClockMode::Replay {
            if self.0.loading.lock().expect("loading lock").is_some() {
                return None;
            }
            let clock = self.clock().filter(|c| c.now.0 > 0)?;
            Some(crate::practice_state::Place {
                day: clock.day?,
                at_ns: clock.now.0,
            })
        } else {
            None
        };
        Some(crate::practice_state::Saved::new(&paper, place))
    }

    /// Writes the practice account now (`crate::practice_state`): at shutdown, after the last
    /// command. Nothing to do without a file.
    pub fn save_practice(&self) {
        let (Some(file), Some(saved)) = (self.0.practice_file.get(), self.practice_saved()) else {
            return;
        };
        // One writer at a time: the keeper may be mid-write.
        let _one = self.0.practice_writing.lock().expect("practice write lock");
        if let Err(e) = saved.write(file) {
            tracing::error!(file = %file.display(), error = %e, "practice account not saved; a restart would lose it");
        }
    }

    /// Saves the account within a second of every change, and a moving replay's place with it.
    fn spawn_practice_keeper(&self) {
        let inner = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut last = None;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(inner) = inner.upgrade() else { return };
                let market = Market(inner);
                let now = {
                    let paper = market.0.paper.lock().expect("paper lock");
                    // An untouched account keeps only its day, so its moving clock is not news.
                    let at = (market.0.mode == ClockMode::Replay)
                        .then(|| market.clock())
                        .flatten()
                        .map(|c| (c.day, if paper.untouched() { 0 } else { c.now.0 }));
                    (paper.seq(), at)
                };
                if last.as_ref() == Some(&now) {
                    continue;
                }
                let saving = market.clone();
                // Off the runtime: a write ends in an fsync.
                if tokio::task::spawn_blocking(move || saving.save_practice())
                    .await
                    .is_ok()
                {
                    last = Some(now);
                }
            }
        });
    }

    /// `paper.reset`.
    pub fn paper_reset(&self) {
        let mut paper = self.0.paper.lock().expect("paper lock");
        paper.reset();
        self.publish_paper(&paper, &[]);
    }

    /// `paper.trades.clear`: forgets the past trades (or only this day's), not the account. The state goes out again for
    /// its new `lastTradeId`, which is what makes clients read the list.
    pub fn paper_trades_clear(&self, today: bool) {
        let now = self.paper_now();
        let mut paper = self.0.paper.lock().expect("paper lock");
        if today {
            self.0.trades.clear_day(now);
        } else {
            self.0.trades.clear();
        }
        paper.touch();
        self.publish_paper(&paper, &[]);
    }

    /// A `chart.snapshot` (with the clock) plus recent tape rows, consistent with `seq`.
    pub fn snapshot(
        &self,
        symbol: &str,
        tf: Timeframe,
        bin: Price,
    ) -> Result<SnapshotOut, SnapshotError> {
        self.snapshot_with(symbol, tf, bin, None)
    }

    /// [`Market::snapshot`] plus, for a slot holding `studies`, its `chart.indicators` taken under
    /// the same core lock: one seq for both, so every `chart.indicator` with a larger seq applies
    /// on top of it, exactly as `chart.update`s do on the candles.
    pub fn snapshot_with(
        &self,
        symbol: &str,
        tf: Timeframe,
        bin: Price,
        studies: Option<&Studies>,
    ) -> Result<SnapshotOut, SnapshotError> {
        self.snapshot_as(symbol, tf, bin, studies, SnapshotShape::default())
    }

    /// [`Market::snapshot_with`] in the shape a slot asked for ([`SnapshotShape`]).
    pub fn snapshot_as(
        &self,
        symbol: &str,
        tf: Timeframe,
        bin: Price,
        studies: Option<&Studies>,
        shape: SnapshotShape,
    ) -> Result<SnapshotOut, SnapshotError> {
        let clock_state = self.clock();
        let clock = clock_state.as_ref().map(clock_info);
        let mut guard = self.0.core();
        let core = &mut *guard;
        // The quick mode ([`ReplayScope`]): a stock of the day it does not read yet gets an empty
        // chart now and is scoped in; the rebuild's resync then sends the real one.
        let scoping = self.out_of_scope(core, symbol);
        if scoping {
            self.ask_scope(symbol);
        } else if self.known(core, symbol) && !Self::candidate_in(core, self.0.band, symbol) {
            return Err(SnapshotError::OutsidePriceBand);
        }
        // Live: a symbol whose history is still in the archive gets an empty chart now and its
        // load jumps the queue; the `Loaded` broadcast then sends this connection the real one.
        crate::history::request_load(self, core, symbol);
        let found = if scoping || tf.daily() {
            None
        } else {
            core.engine.snapshot(symbol, tf, Some(bin))
        };
        let mut snap = match found {
            Some(s) => s,
            None if !self.known(core, symbol) => {
                return Err(SnapshotError::UnknownSymbol);
            }
            None => ChartSnapshot {
                kind: "chart.snapshot".into(),
                symbol: symbol.to_string(),
                timeframe: tf,
                session: None,
                candles: Vec::new(),
                gaps: Vec::new(),
                profile: None,
                quality: DataQuality::default(),
                clock: None,
                halts: Vec::new(),
                luld: Vec::new(),
                prev_close: None,
                sessions: Vec::new(),
            },
        };
        snap.clock = clock;
        // 1h only: the earlier sessions' hours, from the cache the socket warmed off this lock.
        crate::prior_sessions::prepend(self, &mut snap);
        if tf.daily() {
            // 1d / 1w (crate::daily_chart): bars from the archive's daily history (warmed by the
            // socket off this lock) and the engine's day. No session schedule: every bar is a
            // regular session, and the clients' extended-hours filter does not apply to them.
            if !scoping {
                snap.candles = self.daily_candles(core, symbol, tf, clock_state.as_ref());
                snap.session = Self::daily_session(core, symbol);
            }
        } else if let Some(c) = &clock_state {
            snap.sessions = schedule_through(std::mem::take(&mut snap.sessions), c.now);
        }
        snap.prev_close = self.prev_close_for(core, &snap).map(Price::to_f64);
        if tf.daily() && snap.prev_close.is_none() {
            // No closes file entry: the daily history's own previous close (split-adjusted to
            // the chart's day), so the header still has a change on a week's chart.
            let today = Self::daily_today(clock_state.as_ref());
            snap.prev_close = self
                .daily_store()
                .and_then(|st| st.days(symbol, today).last().map(|d| d.c));
        }
        let indicators = studies.map(|s| {
            if tf.daily() {
                crate::daily_chart::indicators_frame(s, &snap.candles)
            } else {
                core.indicators.snapshot(&core.engine, s)
            }
        });
        if shape.compact {
            crate::wire_compact::compact(&mut snap);
        }
        Ok(SnapshotOut {
            seq: core.seq,
            json: serde_json::to_string(&snap).expect("snapshot serializes"),
            tape: if shape.no_tape {
                Vec::new()
            } else {
                Self::recent_tape(core, symbol)
            },
            indicators,
        })
    }

    /// The symbol's latest trade rows (finished `tape.trade` frames, oldest first).
    fn recent_tape(core: &Core, symbol: &str) -> Vec<String> {
        core.tape
            .get(symbol)
            .map(|r| r.iter().map(TapeEntry::json).collect())
            .unwrap_or_default()
    }

    /// The symbol's latest trade rows and the engine seq they are current to, for a slot that
    /// turns its tape on (`chart.tape.set`, crate::chart_flow).
    pub fn tape_snapshot(&self, symbol: &str) -> (u64, Vec<String>) {
        let core = self.0.core();
        (core.seq, Self::recent_tape(&core, symbol))
    }

    /// The daily history of this market's archive (crate::daily_chart), when it has one.
    pub fn daily_store(&self) -> Option<Arc<crate::daily_chart::Store>> {
        self.0.running_archive.get().map(crate::daily_chart::store)
    }

    /// The trading date a `1d`/`1w` chart builds its forming bar for: the replay's day, else the
    /// clock's (live: today).
    fn daily_today(clock: Option<&ClockState>) -> NaiveDate {
        match clock {
            Some(c) if c.mode == ClockMode::Replay => c
                .day
                .unwrap_or_else(|| market_events::session::trading_date(c.now)),
            Some(c) => market_events::session::trading_date(c.now),
            None => market_events::session::trading_date(crate::history::wall_now()),
        }
    }

    fn daily_candles(
        &self,
        core: &Core,
        symbol: &str,
        tf: Timeframe,
        clock: Option<&ClockState>,
    ) -> Vec<chart_engine::wire::CandleWire> {
        let store = self.daily_store();
        crate::daily_chart::candles(
            store.as_deref(),
            &core.engine,
            symbol,
            tf,
            Self::daily_today(clock),
        )
    }

    /// The symbol's current session as its intraday chart names it: the previous close is looked
    /// up by its date, as on every other timeframe.
    fn daily_session(core: &Core, symbol: &str) -> Option<chart_engine::wire::SessionInfo> {
        [Timeframe::M5, Timeframe::M1, Timeframe::S15]
            .into_iter()
            .find_map(|t| core.engine.snapshot(symbol, t, None))
            .and_then(|s| s.session)
    }

    /// Reads `symbol`'s daily history into the cache (crate::daily_chart::Store::warm). Blocking:
    /// call on a blocking thread, never under the core lock. When a first or newer index finishes
    /// building in the background, every connection showing a `1d`/`1w` chart takes a fresh
    /// snapshot (`OutKind::Loaded`).
    pub fn daily_warm(&self, symbol: &str) {
        let Some(store) = self.daily_store() else {
            return;
        };
        let weak = Arc::downgrade(&self.0);
        let st = store.clone();
        store.warm(symbol, move || {
            let Some(inner) = weak.upgrade() else { return };
            let market = Market(inner);
            let seq = market.0.core.lock().map(|c| c.seq).unwrap_or(0);
            let items = crate::daily_chart::watched_symbols(&st)
                .into_iter()
                .map(OutKind::Loaded)
                .collect();
            market.send_all(seq, items);
        });
    }

    /// A `1d`/`1w` slot's hold on its live bar (crate::daily_chart::DailyLease).
    pub fn daily_lease(
        &self,
        symbol: &str,
        tf: Timeframe,
    ) -> Option<crate::daily_chart::DailyLease> {
        let store = self.daily_store()?;
        Some(crate::daily_chart::DailyLease::new(store, symbol, tf))
    }

    /// The forming `1d`/`1w` bars that moved, and their indicators: from the 1 Hz broadcast tick.
    pub fn flush_daily_charts(&self) {
        let Some(store) = self.daily_store() else {
            return;
        };
        if crate::daily_chart::watched_symbols(&store).is_empty() {
            return;
        }
        let today = Self::daily_today(self.clock().as_ref());
        let (seq, frames) = {
            let guard = self.0.core();
            if guard.rebuilding {
                return;
            }
            let frames =
                crate::daily_chart::flush(&store, &guard.engine, today, self.0.bin.to_f64());
            (guard.seq, frames)
        };
        let items = frames
            .into_iter()
            .map(|f| match f {
                crate::daily_chart::Frame::Candle {
                    symbol,
                    tf,
                    update,
                    json,
                } => OutKind::Chart {
                    symbol,
                    timeframe: Some(tf),
                    update,
                    json,
                },
                crate::daily_chart::Frame::Indicators {
                    symbol,
                    tf,
                    rth,
                    json,
                } => OutKind::Indicator {
                    symbol,
                    timeframe: tf,
                    rth,
                    json,
                    increment: None,
                },
            })
            .collect();
        self.send_all(seq, items);
    }

    /// Counts a chart slot on `symbol` until the lease is dropped (the slot changes symbol,
    /// unsubscribes, or the connection ends, however it ends): while any is held, the symbol's
    /// chart increments are serialized and broadcast ([`Core::chart_watch`]). Taken before the
    /// slot's snapshot, so every increment after the snapshot's seq is broadcast.
    pub fn chart_watch(&self, symbol: &str) -> ChartWatch {
        *self
            .0
            .core()
            .chart_watch
            .entry(symbol.to_string())
            .or_default() += 1;
        ChartWatch {
            inner: self.0.clone(),
            symbol: symbol.to_string(),
        }
    }

    /// Counts a slot's `studies` in the indicator registry's demand until the lease is dropped
    /// (the slot changes its studies, unsubscribes, or the connection ends, however it ends).
    pub fn indicators_acquire(&self, studies: Studies) -> IndicatorLease {
        if studies.chart.timeframe.daily()
            && let Some(store) = self.daily_store()
        {
            store.studies_acquire(&studies);
        }
        self.0.core().indicators.acquire(&studies);
        IndicatorLease {
            inner: self.0.clone(),
            studies,
        }
    }

    /// A `chart.indicators` frame alone (`chart.indicators.set`, or a slot whose candles shared
    /// another slot's snapshot), with the engine seq it is consistent with.
    pub fn indicators_snapshot(&self, studies: &Studies) -> (u64, String) {
        let tf = studies.chart.timeframe;
        let clock = tf.daily().then(|| self.clock()).flatten();
        let mut guard = self.0.core();
        let core = &mut *guard;
        if tf.daily() {
            let candles = self.daily_candles(core, &studies.chart.symbol, tf, clock.as_ref());
            return (
                core.seq,
                crate::daily_chart::indicators_frame(studies, &candles),
            );
        }
        (core.seq, core.indicators.snapshot(&core.engine, studies))
    }

    /// Counts a slot's levels or zones demand (crate::chart_context) until the lease is dropped.
    pub fn context_acquire(&self, key: ContextKey) -> ContextLease {
        self.0.core().chart_context.acquire(&key);
        ContextLease {
            inner: self.0.clone(),
            key,
        }
    }

    /// A `chart.levels` frame for `key`, computed afresh, with the engine seq it is current to: a
    /// broadcast `Levels` with a larger seq is newer.
    pub fn levels_snapshot(&self, key: &LevelsKey) -> (u64, String) {
        let mut guard = self.0.core();
        let Core {
            engine,
            quotes,
            chart_context,
            seq,
            ..
        } = &mut *guard;
        let pc = |s: &str, d: NaiveDate| quotes.prev_close_on(s, d).map(Price::to_f64);
        (*seq, chart_context.levels_frame(engine, &pc, key))
    }

    /// A `chart.zones` frame for `key`, computed afresh, with the engine seq it is current to.
    pub fn zones_snapshot(&self, key: &ChartKey) -> (u64, String) {
        let mut guard = self.0.core();
        let core = &mut *guard;
        let json = core
            .chart_context
            .zones_frame(&core.engine, key, std::time::Instant::now());
        (core.seq, json)
    }

    /// Reads the previous day's highs (crate::prev_highs) for the days the levels charts are on,
    /// on a thread of their own; the charts get the level on the tick after.
    fn want_prev_highs(&self) {
        let Some(archive) = self.0.running_archive.get() else {
            return;
        };
        let highs = crate::prev_highs::store(archive);
        let days = self.0.core().chart_context.sync_highs(&highs);
        let now = std::time::Instant::now();
        for day in days.into_iter().filter(|d| highs.claim(*d, now)) {
            let highs = highs.clone();
            let spawned = std::thread::Builder::new()
                .name("prev-highs".into())
                .spawn(move || highs.load(day));
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "previous day's highs: no thread");
            }
        }
    }

    /// The zones whose forming bar moved since their last computation (crate::chart_context,
    /// at most once a second each), and the levels a slot's snapshot found ahead of what the
    /// other slots hold: from the 1 Hz broadcast tick. Public so tests can tick.
    pub fn flush_chart_zones(&self) {
        self.want_prev_highs();
        let (seq, frames) = {
            let mut guard = self.0.core();
            let Core {
                engine,
                quotes,
                chart_context,
                rebuilding,
                seq,
                ..
            } = &mut *guard;
            if *rebuilding {
                return;
            }
            let pc = |s: &str, d: NaiveDate| quotes.prev_close_on(s, d).map(Price::to_f64);
            let frames = chart_context.flush(engine, &pc, std::time::Instant::now());
            (*seq, frames)
        };
        self.send_all(seq, frames.into_iter().map(OutKind::from).collect());
    }

    /// The previous close for a chart snapshot: the closes file's latest date before the symbol's
    /// current session date, the quote board's rule and input (its row's trading date is the date
    /// of the latest session the symbol traded in, which is the engine's current session), so the
    /// header and the search row show the same change. A symbol that has not traded yet has no
    /// session; then the replay day stands in (live mode: none, the header falls back too). That
    /// is the CURRENT provider info, which a day switch replaces on `FeedItem::Source`: a day
    /// remembered from startup would hand the new day's chart the old day's previous close.
    ///
    /// Looked up in the board's own closes index, so a reload of the file reaches the chart and
    /// the board together.
    fn prev_close_for(&self, core: &Core, snap: &ChartSnapshot) -> Option<Price> {
        let day = snap
            .session
            .as_ref()
            .and_then(|s| s.id.parse::<SessionId>().ok())
            .map(|s| s.date)
            .or_else(|| self.info().and_then(|i| i.day))?;
        core.quotes.prev_close_on(&snap.symbol, day)
    }

    /// The candle increment `item` (whose `update` and `json` are passed in) as a connection
    /// watching it at profile bin `bin` must get it: the touched bins re-binned with absolute
    /// totals, plus the whole profile's `total`, `poc` and `valueArea` whenever rows changed
    /// (crate::profile_frames, which says why this happens here and how the reads are shared).
    /// A frame that changes no rows at the default bin goes out exactly as serialized.
    pub fn chart_frame(
        &self,
        item: &Arc<Outbound>,
        update: &ChartUpdate,
        json: &str,
        bin: Price,
    ) -> String {
        let Some((session, rows)) = crate::profile_frames::profile_of(update) else {
            return json.to_string();
        };
        if rows.is_empty() && bin == self.0.bin {
            return json.to_string();
        }
        if let Some(hit) = self.frames().frame(item, bin) {
            return hit;
        }
        let read = match session.parse::<SessionId>() {
            Ok(s) if !rows.is_empty() => self.profile_read(update.symbol(), s, bin, item.seq),
            _ => None,
        };
        let u = crate::profile_frames::build(update, bin, read.as_ref());
        let out = serde_json::to_string(&u).expect("wire types serialize");
        self.frames().put_frame(item, bin, out.clone());
        out
    }

    /// [`Market::chart_frame`] for a frame merged from several (crate::chart_flow), the newest at
    /// `seq`: its rows name the bins touched, whose totals are read here.
    pub fn chart_frame_at(&self, update: &ChartUpdate, seq: u64, bin: Price) -> String {
        let read = crate::profile_frames::profile_of(update)
            .filter(|(_, rows)| !rows.is_empty())
            .and_then(|(session, _)| session.parse::<SessionId>().ok())
            .and_then(|s| self.profile_read(update.symbol(), s, bin, seq));
        let u = crate::profile_frames::build(update, bin, read.as_ref());
        serde_json::to_string(&u).expect("wire types serialize")
    }

    fn frames(&self) -> std::sync::MutexGuard<'_, crate::profile_frames::FrameCache> {
        self.0.frame_cache.lock().expect("frame cache lock")
    }

    /// The whole profile of (symbol, session) at `bin`, current for a frame at `seq`: from the
    /// cache, else read under the core lock (the cache lock is never held across it).
    fn profile_read(
        &self,
        symbol: &str,
        session: SessionId,
        bin: Price,
        seq: u64,
    ) -> Option<crate::profile_frames::ProfileRead> {
        if let Some(hit) = self.frames().read(symbol, session, bin, seq) {
            return Some(hit);
        }
        let (core_seq, rows) = {
            let core = self.0.core();
            (core.seq, core.engine.profile_rows(symbol, session, bin)?)
        };
        let read = crate::profile_frames::ProfileRead {
            seq: core_seq,
            derived: chart_engine::profile::derive(&rows, chart_engine::VALUE_AREA_PERCENT),
            rows: Arc::new(rows),
        };
        self.frames().put_read(symbol, session, bin, read.clone());
        Some(read)
    }

    /// Applies a `replay.control` action and waits until it has. Replay mode only.
    pub async fn control(
        &self,
        action: &str,
        value: Option<&Value>,
    ) -> Result<ClockState, ControlError> {
        self.queue_control(action, value).await?.await
    }

    /// Checks and queues a `replay.control` action (they apply in the order queued) and returns,
    /// without waiting for it to apply, a future that resolves once it has.
    ///
    /// Why a WebSocket session uses this and not [`Market::control`] (the Practice-page freeze,
    /// 2026-11-26): a seek or day switch takes minutes, and even a pause waited for the replay's
    /// flush in progress. Awaited inside the session's loop, that wait stopped the connection
    /// sending anything at all (frames, pings, answers to the client's probe), so the page
    /// declared it dead and reconnected, and the broadcast it no longer read overflowed.
    pub async fn queue_control(
        &self,
        action: &str,
        value: Option<&Value>,
    ) -> Result<QueuedControl, ControlError> {
        let Some(handle) = &self.0.control else {
            return Err(ControlError::NotReplay);
        };
        let cmd = if action == "scope" {
            let cmd = self
                .scope_command(value)
                .map_err(ControlError::BadRequest)?;
            if let Some(mode) = value.and_then(Value::as_str) {
                self.save_scope(mode);
            }
            match cmd {
                Some(cmd) => cmd,
                // Already in that mode: answered with the state as it is, nothing rebuilt.
                None => {
                    let state = handle.state();
                    return Ok(Box::pin(async move { Ok(state) }));
                }
            }
        } else {
            parse_control(action, value).map_err(ControlError::BadRequest)?
        };
        // Only days the catalog offers: the driver could open any archive day with a manifest,
        // but the app must not be able to reach one the menu would never show.
        if let (Command::Day(day), Some(days)) = (&cmd, &self.0.days)
            && !days.contains(*day)
        {
            return Err(ControlError::UnknownDay(day.to_string()));
        }
        let applied = handle.enqueue(cmd).await.map_err(control_failed)?;
        Ok(Box::pin(
            async move { applied.await.map_err(control_failed) },
        ))
    }

    /// `replay.control {action: "scope", value: "chart" | "market"}` ([`ReplayScope`]): `chart`
    /// scopes the replay to the stocks the charts show now (each chart opened later scopes its
    /// stock in), `market` goes back to the whole market. `None` when the replay is already in
    /// that mode.
    fn scope_command(&self, value: Option<&Value>) -> Result<Option<Command>, String> {
        let scoped = self.scope().is_some();
        match value.and_then(Value::as_str) {
            Some("chart") if scoped => Ok(None),
            Some("chart") => {
                let mut watched: Vec<String> = self
                    .0
                    .core
                    .lock()
                    .expect("core lock")
                    .chart_watch
                    .keys()
                    .cloned()
                    .collect();
                watched.sort();
                Ok(Some(Command::Scope(Some(watched))))
            }
            Some("market") if !scoped => Ok(None),
            Some("market") => Ok(Some(Command::Scope(None))),
            _ => Err("scope needs a value (\"chart\" or \"market\")".into()),
        }
    }

    /// The mode named in `replay.clock` (replay only).
    fn scope_mode(&self) -> Option<&'static str> {
        (self.0.mode == ClockMode::Replay).then(|| {
            if self.scope().is_some() {
                "chart"
            } else {
                "market"
            }
        })
    }

    /// `scope` in `/api/replay/state`: `"chart"` (the quick mode, with the
    /// stocks it reads) or `"market"`.
    fn scope_json(&self) -> Value {
        match self.scope() {
            Some(symbols) => json!({"mode": "chart", "symbols": symbols}),
            None => json!({"mode": "market"}),
        }
    }

    /// The replayable days (empty in live mode and for sessions without an archive).
    pub fn days(&self) -> Vec<DayEntry> {
        self.0
            .days
            .as_ref()
            .map(DayCatalog::list)
            .unwrap_or_default()
    }

    /// Registers a `quotes.subscribe`; the count drops again when the guard is dropped (on
    /// `quotes.unsubscribe`, or when the connection ends, however it ends).
    pub fn quotes_subscribe(&self) -> QuotesGuard {
        self.0.quote_subs.fetch_add(1, Ordering::Relaxed);
        QuotesGuard(self.0.clone())
    }

    /// Connections currently subscribed to quotes.
    pub fn quote_subscribers(&self) -> usize {
        self.0.quote_subs.load(Ordering::Relaxed)
    }

    /// The board's rows inside the band as a `quotes.snapshot` frame, with the engine seq it is
    /// consistent with (a connection then forwards only `quotes.update`s with a larger seq).
    /// The rows are copied under the core lock; the JSON is built after it is released.
    pub fn quotes_snapshot(&self) -> (u64, String) {
        let t = self.clock().map(|c| c.now);
        let (seq, rows) = {
            let core = self.0.core();
            (core.seq, core.quotes.snapshot(self.0.band))
        };
        (seq, self.quotes_frame("quotes.snapshot", t, &rows, &[]))
    }

    /// One tick of the quotes task: takes the changed rows and, when anyone is subscribed and
    /// something changed, broadcasts one `quotes.update`. Returns whether it broadcast. Public so
    /// tests can tick deterministically instead of waiting on wall time.
    ///
    /// The take happens even with no subscriber (it then only clears the dirty set): the board's
    /// record of which rows the clients hold must follow every take, or the first update a later
    /// subscriber gets could miss a `gone`.
    pub fn publish_quotes(&self) -> bool {
        let t = self.clock().map(|c| c.now);
        let (seq, changes) = {
            let mut core = self.0.core();
            if core.rebuilding {
                return false;
            }
            let band = self.0.band;
            (core.seq, core.quotes.take_changes(band))
        };
        if changes.is_empty() || self.quote_subscribers() == 0 {
            return false;
        }
        let QuoteChanges { rows, gone } = changes;
        let frame = self.quotes_frame("quotes.update", t, &rows, &gone);
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq,
            kind: OutKind::Quotes(frame),
        }));
        true
    }

    /// Registers a `rocket.subscribe` (the pressure guard's twin).
    pub fn rocket_subscribe(&self) -> RocketGuard {
        self.0.rocket_subs.fetch_add(1, Ordering::Relaxed);
        RocketGuard(self.0.clone())
    }

    /// Connections currently subscribed to Rocket watch.
    pub fn rocket_subscribers(&self) -> usize {
        self.0.rocket_subs.load(Ordering::Relaxed)
    }

    /// Whether `symbol` has a row on today's Runners board (the board clears its rows at the day
    /// roll): part of the halt notices' coverage (`crate::alerts::halts`). Asked only at a halt or
    /// resume status, so the core lock is taken a handful of times a day.
    pub fn on_runners_board(&self, symbol: &str) -> bool {
        let core = self.0.core();
        core.rocket.alerts().iter().any(|a| &*a.symbol == symbol)
    }

    /// The Rocket watch panel as a `rocket.snapshot` frame, with the engine seq it is consistent
    /// with (`enabled: false` with `ROCKET_WATCH=0`). Every row carries its whole day line.
    pub fn rocket_snapshot(&self) -> (u64, String) {
        let clock = self.clock();
        let t = clock.as_ref().map(|c| c.now.millis());
        let tau = clock.as_ref().map_or(0, |c| c.now.0);
        let mut core = self.0.core();
        if !core.rocket.enabled() {
            return (core.seq, crate::rocket::disabled_frame("rocket.snapshot"));
        }
        let mut body = core.rocket.body(&|s| Self::rocket_quote(&core, s), &|s| {
            self.rocket_levels(&core, s, tau)
        });
        Self::add_zones(&core, &mut body, tau);
        self.add_demand_zones(&mut core, &mut body);
        crate::time_marks::stamp_rows(&mut body, tau);
        let mut v = serde_json::json!({"type": "rocket.snapshot", "t": t});
        crate::time_marks::stamp_frame_ns(&mut v, clock.as_ref().map(|c| c.now.0));
        if let (Some(m), serde_json::Value::Object(b)) = (v.as_object_mut(), body) {
            m.extend(b);
        }
        let src = crate::day_line::Source {
            engine: &core.engine,
            closes: core.quotes.closes(),
        };
        crate::day_line::decorate_by(&mut v, "s", src, None);
        (core.seq, v.to_string())
    }

    /// The volume shelves (`crate::zones`) as the Runners frame's `zones` key, when they are on.
    /// In the body, so a shelf that changes sends an update like a row that changes.
    fn add_zones(core: &Core, body: &mut serde_json::Value, now: i64) {
        if core.zones.enabled()
            && let Some(m) = body.as_object_mut()
        {
            m.insert("zones".into(), core.zones.json(now));
        }
    }

    /// The demand-zone mark on Runners rows (`crate::auto_zones`): in the body, so a row entering
    /// or leaving a zone sends an update like any other row change.
    fn add_demand_zones(&self, core: &mut Core, body: &mut serde_json::Value) {
        let Core {
            engine,
            chart_context,
            ..
        } = core;
        self.0
            .rocket_auto_zones
            .lock()
            .expect("rocket auto zones")
            .decorate(chart_context, engine, body, std::time::Instant::now());
    }

    fn rocket_quote(core: &Core, symbol: &str) -> crate::rocket::Quote {
        (
            core.last_price.get(symbol).map(|p| p.price.to_f64()),
            core.quotes
                .get(symbol)
                .and_then(|r| r.prev_close)
                .map(|p| p.to_f64()),
        )
    }

    /// Today's Runners row per symbol, for the Movers and Ross rows (`rows.runner.v1`): the panel's
    /// own rows and quotes at market time `now`, whether or not anyone follows the panel.
    fn runner_refs(core: &Core, now: i64) -> HashMap<String, crate::rocket::RunnerRef> {
        core.rocket
            .runner_refs(now, &|s| Self::rocket_quote(core, s))
    }

    /// A Runners row's micro-pullback levels (`STOCK_CONTEXT=1` only).
    fn rocket_levels(&self, core: &Core, symbol: &str, tau: i64) -> Option<serde_json::Value> {
        core.context
            .as_ref()
            .filter(|_| self.0.context_on.load(Ordering::Relaxed))
            .and_then(|cx| cx.runner_levels(symbol, tau))
    }

    /// One Rocket watch decision and, when it changed what the panel shows, one `rocket.update`
    /// ([`Market::decide_rocket`] then [`Market::broadcast_rocket`]). Returns whether it
    /// broadcast. Public so tests can tick; the server runs the two halves on their own tasks
    /// (`spawn_rocket_task`, `spawn_quotes_task`).
    pub fn publish_rocket(&self) -> bool {
        self.decide_rocket();
        self.broadcast_rocket()
    }

    /// One Rocket watch step at the market clock ([`Market::decision_now`];
    /// `crate::rocket::RocketBoard::tick`: at most one 15 s barrier, scored only once it
    /// completed, the second that just ended for fast moves, the due burst boundaries) and the
    /// forward-log appends it produced (live, after the core lock is released). Runs with no
    /// subscriber too: the alerts, the momentum states and the forward log must not depend on a
    /// panel being open. The board's new flags and breakouts go to the phone push
    /// (`crate::alerts::runners`) on the LIVE market only, offered after the lock is released and
    /// never waited on; a replay's are dropped. Returns whether it decided (false with no clock
    /// yet, during a replay's rebuild, or with the board off): the rocket task keeps a second it
    /// could not decide due. Public so tests can decide without a frame.
    pub fn decide_rocket(&self) -> bool {
        let started = std::time::Instant::now();
        let decided = self.decide_rocket_pass();
        if decided {
            self.0
                .latency
                .decide
                .record(started.elapsed().as_nanos() as i64);
        }
        decided
    }

    fn decide_rocket_pass(&self) -> bool {
        let Some(clock) = self.clock() else {
            return false;
        };
        let now = self.decision_now(&clock);
        let (log, notices, adv_wanted, facts_wanted, n1_wanted, zones_log, mp5_hod, bgood) = {
            let mut core = self.0.core();
            if core.rebuilding || !core.rocket.enabled() {
                return false;
            }
            // The shelves first, so their +20 % runs become Runners rows at this tick
            // (crate::rocket::run).
            core.zones.tick(now);
            let zones_log = core.zones.take_log();
            let Core {
                rocket,
                quotes,
                context,
                zones,
                ..
            } = &mut *core;
            rocket.add_runs(zones.take_entries());
            rocket.add_shelf_entries(zones.take_shelf_entries());
            rocket.tick(now, |s| {
                quotes.get(s).and_then(|r| r.prev_close).map(|p| p.to_f64())
            });
            // x-float-1 (crate::xfloat_live): the float from the stock-context engine and the
            // quote board's split-adjusted previous close, read only for a symbol with a bar due.
            rocket.xfloat_tick(now, |s| {
                crate::xfloat_live::inputs(
                    context.as_ref().and_then(|cx| cx.float_shares(s)),
                    quotes.get(s).and_then(|r| r.prev_close).map(|p| p.to_f64()),
                )
            });
            // The pre-open Watch cards (crate::prewatch): the same float and previous close.
            let prewatch = rocket.prewatch_tick(now, context.is_some(), |s| {
                (
                    context
                        .as_ref()
                        .and_then(|cx| cx.float_shares(s))
                        .map(|f| f as f64),
                    quotes.get(s).and_then(|r| r.prev_close).map(|p| p.to_f64()),
                )
            });
            // The flagged symbols get the micro-pullback too (a few dozen at most a day).
            if let Some(w) = rocket.take_watch()
                && let Some(cx) = context.as_mut()
            {
                cx.set_watched(w);
            }
            let log = core.rocket.take_log();
            // Taken whatever the market, so a replay's never pile up.
            let notices = core.rocket.take_notices();
            let adv_wanted = core.rocket.take_burst_adv_request();
            let facts_wanted = core.rocket.take_running_facts_request();
            let n1_wanted = core.rocket.take_n1_facts_request();
            let gap_ctx_wanted = core.rocket.take_gap_ctx_request();
            let gap_ctx_tod = core.rocket.take_gap_ctx_tod();
            let rw2 = (
                core.rocket.take_rw2_request(),
                core.rocket.take_rw2_member(),
            );
            core.mp5.tick(now);
            let mp5 = (core.mp5.take_table_request(), core.mp5.take_finished());
            // The HOD scanner (crate::hod): float from the stock-context engine, the quote board's
            // previous close and rw-mp5-1's time-of-day baseline, read only for a pending high.
            let hod = if core.hod.enabled() {
                let Core {
                    hod,
                    quotes,
                    context,
                    mp5,
                    ..
                } = &mut *core;
                hod.tick(now, |s| crate::hod::Inputs {
                    c1: quotes.get(s).and_then(|r| r.prev_close).map(|p| p.to_f64()),
                    float: context.as_ref().and_then(|cx| cx.float_shares(s)),
                    tod5_base: mp5.tod_base(s, now),
                });
                (
                    hod.take_table_request(),
                    hod.take_ledger(),
                    hod.take_update(),
                )
            } else {
                (None, Vec::new(), None)
            };
            let bgood = core.rocket.take_bgood_work();
            let ai = core
                .rocket
                .take_ai_work(self.0.ai_subs.load(Ordering::Relaxed) > 0);
            let readiness = core.rocket.detector_readiness();
            {
                let mut r = self.0.detector_readiness.lock().expect("readiness lock");
                if *r != readiness {
                    *r = readiness;
                }
            }
            // The News pending cards (crate::pending): the grace removals and reopen prices; a
            // frame only when a card changed.
            let pending = if core.pending.enabled() {
                let Core {
                    pending, quotes, ..
                } = &mut *core;
                pending.tick(now / 1_000_000, |s| {
                    quotes.get(s).and_then(|r| {
                        quotes
                            .last_trade_ns(s)
                            .map(|t| (r.last.to_f64(), t / 1_000_000))
                    })
                });
                pending.take_update()
            } else {
                None
            };
            let bgood = (bgood, pending, prewatch, ai);
            (
                log,
                notices,
                adv_wanted,
                facts_wanted,
                (n1_wanted, gap_ctx_wanted, gap_ctx_tod, rw2),
                zones_log,
                (mp5, hod),
                bgood,
            )
        };
        let (mp5, hod) = mp5_hod;
        // First, before the file appends and the once-a-day archive reads: seconds matter on a
        // +20 % leg.
        self.offer_notices(notices);
        if let Some(l) = self.0.zones_log.get() {
            let mut by_date: Vec<(NaiveDate, Vec<String>)> = Vec::new();
            for (d, line) in zones_log {
                match by_date.last_mut() {
                    Some((ld, v)) if *ld == d => v.push(line),
                    _ => by_date.push((d, vec![line])),
                }
            }
            for (d, lines) in by_date {
                l.append(d, &lines);
            }
        }
        if let Some(date) = adv_wanted {
            self.load_burst_adv(date);
        }
        if let Some(date) = facts_wanted {
            self.load_running_facts(date);
        }
        let (n1_wanted, gap_ctx_wanted, gap_ctx_tod, rw2) = n1_wanted;
        if let Some(date) = n1_wanted {
            self.load_n1_facts(date);
        }
        if let Some(date) = gap_ctx_wanted {
            self.load_gap_ctx(date);
        }
        if let Some((date, v)) = gap_ctx_tod {
            self.write_gap_ctx_tod(date, v);
        }
        if let Some(date) = rw2.0 {
            self.load_rw2(date);
        }
        if let Some((date, v)) = rw2.1 {
            self.write_rw2_member(date, v);
        }
        if let Some(date) = mp5.0 {
            self.load_mp5_table(date);
        }
        self.hod_work(hod);
        if let Some(f) = mp5.1 {
            self.write_mp5_day(f);
        }
        let (bgood, pending, prewatch, ai) = bgood;
        self.pending_publish(pending);
        self.prewatch_publish(prewatch);
        self.bgood_work(bgood.0, bgood.1, bgood.2);
        self.ai_work(ai);
        if let Some(l) = self.0.rocket_log.get() {
            let mut by_date: Vec<(NaiveDate, Vec<String>)> = Vec::new();
            for (d, line) in log {
                match by_date.last_mut() {
                    Some((ld, v)) if *ld == d => v.push(line),
                    _ => by_date.push((d, vec![line])),
                }
            }
            for (d, lines) in by_date {
                l.append(d, &lines);
            }
        }
        true
    }

    /// One `rocket.update` when the panel or a row's day line changed since the last one and
    /// anyone is subscribed: what [`Market::decide_rocket`] last decided, at the clients' 1 Hz
    /// (the broadcast tick). Decides nothing. Returns whether it broadcast.
    pub fn broadcast_rocket(&self) -> bool {
        if self.rocket_subscribers() == 0 {
            self.0.runner_events.lock().expect("runner events").reset();
            return false;
        }
        let Some(clock) = self.clock() else {
            return false;
        };
        let (seq, frame, events) = {
            let mut core = self.0.core();
            if core.rebuilding || !core.rocket.enabled() {
                // The rows are being rebuilt from the tape: their appearance is not news.
                self.0.runner_events.lock().expect("runner events").reset();
                return false;
            }
            let mut frame = None;
            let mut body = core.rocket.body(&|s| Self::rocket_quote(&core, s), &|s| {
                self.rocket_levels(&core, s, clock.now.0)
            });
            Self::add_zones(&core, &mut body, clock.now.0);
            self.add_demand_zones(&mut core, &mut body);
            crate::time_marks::stamp_rows(&mut body, clock.now.0);
            // Toasts only from the live market (a replay never pushes, crate::time_marks).
            let events = self.0.runner_events.lock().expect("runner events").take(
                &body,
                clock.now.0,
                self.0.mode == ClockMode::Live,
            );
            let mut v = serde_json::json!({"type": "rocket.update", "t": clock.now.millis()});
            crate::time_marks::stamp_frame_ns(&mut v, Some(clock.now.0));
            if let (Some(m), serde_json::Value::Object(b)) = (v.as_object_mut(), body.clone()) {
                m.extend(b);
            }
            // Day lines as slices against the last update's (crate::day_line); committed
            // only when this update is sent.
            let mut lines = self.0.rocket_lines.lock().expect("rocket lines");
            let mut next = lines.clone();
            let src = crate::day_line::Source {
                engine: &core.engine,
                closes: core.quotes.closes(),
            };
            crate::day_line::decorate_by(&mut v, "s", src, Some(&mut next));
            let mut last = self.0.rocket_published.lock().expect("rocket published");
            if last.as_ref() != Some(&body) || *lines != next {
                *last = Some(body);
                *lines = next;
                frame = Some(v.to_string());
            }
            (core.seq, frame, events)
        };
        // The panel first, so a toast's row is already on the client's panel.
        let sent = if let Some(frame) = frame {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq,
                kind: OutKind::Rocket(frame),
            }));
            true
        } else {
            false
        };
        for e in events {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq,
                kind: OutKind::RunnersEvent(e),
            }));
        }
        sent
    }

    /// Push notices (Runners, Ross, Signals, Halt watcher) to the alerts task
    /// (`crate::alerts::runners`): on the LIVE market only, called after the core lock is
    /// released, never waited on. A replay's go to [`Market::offer_practice`] instead, which has
    /// no way to reach the alerts task.
    fn offer_notices(&self, mut notices: Vec<crate::rocket::Notice>) {
        if notices.is_empty() {
            return;
        }
        if self.0.mode != ClockMode::Live {
            self.offer_practice(notices);
            return;
        }
        let early = crate::early_climb::Quiet::take(&mut notices);
        self.0.opportunities.offer(&notices);
        let mut notices = self.lstack_observe(notices);
        // research v2 b-good reads every notice offered (all sources): its alert context and
        // b-good-1's tags (crate::bgood). A brief core lock, as set_runner_spread's.
        {
            let mut core = self.0.core();
            Self::bgood_observe(&mut core, &notices);
        }
        let early = self.admit_early(&notices, early);
        notices.extend(early);
        self.offer_to_sink(notices);
    }

    /// The ec-1 notices of one offer that may go out, given the `others` it goes with
    /// (`crate::early_climb::Quiet`): "rang" is the fresh-install verdict, so what a device
    /// switches off never changes another's alerts. Its own leaf lock.
    fn admit_early(
        &self,
        others: &[crate::rocket::Notice],
        early: Vec<crate::rocket::Notice>,
    ) -> Vec<crate::rocket::Notice> {
        let switches = crate::alerts::detectors::Switches::parse(None);
        let desk = crate::alerts::DeskKinds::default();
        let mut q = self.0.early_quiet.lock().expect("early quiet lock");
        q.admit(others, early, |n| desk.wants(n) && !switches.holds(n.kind))
    }

    /// l-stack-1 (crate::lstack) reads every notice offered, in offer order, with the
    /// fresh-install delivery verdict the models were trained on, and appends each of its picks
    /// right after the notice it was picked from. Its own lock: a leaf (nothing is locked or
    /// waited on under it), so it may be taken with or without the core's.
    fn lstack_observe(&self, notices: Vec<crate::rocket::Notice>) -> Vec<crate::rocket::Notice> {
        let switches = crate::alerts::detectors::Switches::parse(None);
        let desk = crate::alerts::DeskKinds::default();
        let mut l = self.0.lstack.lock().expect("lstack lock");
        l.observe_all(notices, |n| desk.wants(n) && !switches.holds(n.kind))
    }

    fn bgood_observe(core: &mut Core, notices: &[crate::rocket::Notice]) {
        if !notices.is_empty() && core.rocket.bgood().is_some() {
            core.rocket.bgood_record(notices);
        }
    }

    /// The last step of [`Market::offer_notices`]: `try_send`, never a wait, no lock.
    fn offer_to_sink(&self, notices: Vec<crate::rocket::Notice>) {
        if let Some(sink) = self.alert_sink() {
            for n in notices {
                sink.offer_runner(n);
            }
        }
    }

    /// A replay's notices as `practice.notice` frames on this market's own channel
    /// (`crate::practice`, "Where they go, and where they cannot"). Deliberately takes no alert
    /// sink and calls nothing on the alerts side: no phone push, ntfy, desk frame, ledger or
    /// Insights row can come from here, whatever a later edit to the live branch does. Dropped
    /// while a seek rebuilds the day (the re-read's decisions are the past, not news). Tests:
    /// `replay_notices_are_practice_frames_and_never_reach_the_alert_sink`.
    fn offer_practice(&self, mut notices: Vec<crate::rocket::Notice>) {
        if self.0.mode == ClockMode::Live || notices.is_empty() {
            return;
        }
        let (seq, rebuilding) = {
            let core = self.0.core();
            (core.seq, core.rebuilding)
        };
        if rebuilding {
            return;
        }
        let early = crate::early_climb::Quiet::take(&mut notices);
        self.0.opportunities.offer(&notices);
        let early = self.admit_early(&notices, early);
        notices.extend(early);
        let day = self.clock().and_then(|c| c.day);
        let assets = self.assets();
        for n in &notices {
            // What live would hold for a fund is not news in practice either.
            let name = assets.get(&n.symbol).map(|a| a.name.as_str());
            if crate::alerts::runners::fund_held(n.kind, name) {
                continue;
            }
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq,
                kind: OutKind::Practice(crate::practice::frame(n, day)),
            }));
        }
    }

    /// Tests (the wire tests in `tests/`): offers `notices` exactly as a detector would, through
    /// the one routing function ([`Market::offer_notices`]): the live market's go to the alerts
    /// task, a replay's become practice frames.
    #[doc(hidden)]
    pub fn test_offer_notices(&self, notices: Vec<crate::rocket::Notice>) {
        self.offer_notices(notices);
    }

    /// A Runners row's fire-time spread (`crate::spread`'s stage, after its notice was priced):
    /// the row shows it from the next `rocket.update` (the body changed, so one goes out).
    /// Display only. Takes the core lock briefly, from the stage's task, never from ingest.
    pub fn set_runner_spread(&self, alert_id: &str, symbol: &str, at_ns: i64, bp: i32) {
        use market_providers::dip::{Tradable, tradable};
        let thin = tradable(Some(0), self.dip_facts(symbol, at_ns).0) == Tradable::Thin;
        self.0.core().rocket.set_spread(alert_id, bp, thin);
    }

    /// A Runners row whose notice had no live quote at fire time (`crate::spread::Priced`): the
    /// row shows the "No live quote" chip from the next `rocket.update`.
    pub fn set_runner_no_quote(&self, alert_id: &str) {
        self.0.core().rocket.set_no_quote(alert_id);
    }

    /// A Runners row's tape mark and trend tag (`crate::tape`): the row shows them from the next
    /// `rocket.update`. Display only. Takes the core lock briefly, from the tape job, never ingest.
    pub fn set_runner_layers(
        &self,
        alert_id: &str,
        tape: Option<crate::tape::TapeMark>,
        trend: Option<crate::tape::TrendTag>,
    ) {
        self.0.core().rocket.set_layers(alert_id, tape, trend);
    }

    /// A Runners row b-good-1 tagged high confidence (`crate::alerts`, "Confidence"): the row shows
    /// it from the next `rocket.update`. Takes the core lock briefly, from the alerts task.
    pub fn set_runner_confidence(&self, alert_id: &str) {
        self.0.core().rocket.set_confidence(alert_id);
    }

    /// Tests only: runs `f` on the HOD scanner, then sends its new rows as the rocket task does.
    #[cfg(test)]
    pub(crate) fn test_hod(&self, f: impl FnOnce(&mut crate::hod::HodScanner)) {
        let update = {
            let mut core = self.0.core();
            f(&mut core.hod);
            core.hod.take_update()
        };
        self.hod_work((None, Vec::new(), update));
    }

    /// Tests only: [`Market::spike_facts`] answers `facts` for `symbol` from now on (see
    /// `Inner::spike_facts_for_tests` for why the alerts test does not print into the engine).
    #[cfg(test)]
    pub(crate) fn test_spike_facts(&self, symbol: &str, facts: crate::alerts::spike::Facts) {
        self.0
            .spike_facts_for_tests
            .lock()
            .expect("test facts")
            .insert(symbol.to_owned(), facts);
    }

    /// A Runners row's latest notice was or was not spiking (`crate::alerts::spike`): the row
    /// shows (or drops) the "Spiking" chip from the next `rocket.update`. Takes the core lock
    /// briefly, from the alerts task.
    pub fn set_runner_spike(&self, alert_id: &str, spiking: bool) {
        self.0.core().rocket.set_spike(alert_id, spiking);
    }

    /// Registers a `pressure.subscribe` (the quotes guard's twin).
    pub fn pressure_subscribe(&self) -> PressureGuard {
        self.0.pressure_subs.fetch_add(1, Ordering::Relaxed);
        PressureGuard(self.0.clone())
    }

    /// Connections currently subscribed to the pressure board.
    pub fn pressure_subscribers(&self) -> usize {
        self.0.pressure_subs.load(Ordering::Relaxed)
    }

    /// Registers a `ross.subscribe` (the pressure guard's twin).
    pub fn ross_subscribe(&self) -> RossGuard {
        self.0.ross_subs.fetch_add(1, Ordering::Relaxed);
        RossGuard(self.0.clone())
    }

    /// Registers a `favorites.subscribe` (the Ross guard's twin).
    pub fn favorites_subscribe(&self) -> FavoritesGuard {
        self.0.favorites_subs.fetch_add(1, Ordering::Relaxed);
        FavoritesGuard(self.0.clone())
    }

    /// The owner's favorites (`crate::favorites::follow`). The next tick sends an update, and the
    /// stock-context engine starts watching them (their rows' micro-pullback levels).
    pub fn set_favorites(&self, list: Vec<String>) {
        {
            let mut b = self.0.favorites.lock().expect("favorites lock");
            if b.list == list {
                return;
            }
            b.list = list;
            b.list_changed = true;
        }
        // The engine side follows on the next tick (`sync_favorites`), under the core lock.
    }

    /// The favorites' rows (`crate::favorites::row`) at `tau`, in the list's order.
    fn favorites_rows(&self, core: &Core, list: &[String], tau: i64) -> Vec<Value> {
        let context = core
            .context
            .as_ref()
            .filter(|_| self.0.context_on.load(Ordering::Relaxed));
        list.iter()
            .map(|s| {
                let quote = core.quotes.get(s);
                let last = core.last_price.get(s.as_str()).map(|p| p.price);
                crate::favorites::row(
                    &crate::favorites::RowFacts {
                        symbol: s.clone(),
                        price: last
                            .map(|p| p.micros())
                            .or(quote.as_ref().map(|q| q.last.micros())),
                        prev_close: quote
                            .as_ref()
                            .and_then(|q| q.prev_close)
                            .map(|p| p.micros()),
                        reference: quote.as_ref().map(|q| q.reference.micros()),
                        basis: quote.as_ref().map(|q| q.basis).unwrap_or_default(),
                        volume: quote.as_ref().map(|q| q.volume),
                        trades: quote.as_ref().map(|q| q.trades),
                        last_trade_ns: core.quotes.last_trade_ns(s),
                        extremes: core.engine.day_extremes(s, crate::day_line::STEP),
                        runners: core.rocket.symbol_context(s, last.map(|p| p.to_f64())),
                        levels: self.rocket_levels(core, s, tau),
                        pillars: context.and_then(|cx| cx.pillars(s)),
                        halted: core.rocket.is_halted(s),
                    },
                    tau,
                )
            })
            .collect()
    }

    /// The favorites as a `favorites.snapshot` frame with whole day lines, and the favorites
    /// generation it is consistent with (`crate::favorites::Board::generation`).
    pub fn favorites_snapshot(&self) -> (u64, String) {
        let clock = self.clock();
        let tau = clock.as_ref().map_or(0, |c| c.now.0);
        let core = self.0.core();
        let (list, generation) = {
            let b = self.0.favorites.lock().expect("favorites lock");
            (b.list.clone(), b.generation)
        };
        let rows = self.favorites_rows(&core, &list, tau);
        let mut v = json!({
            "type": "favorites.snapshot",
            "t": clock.as_ref().map(|c| c.now.millis()),
            "tNs": clock.as_ref().map(|c| c.now.0),
            "symbols": list,
            "rows": rows,
        });
        let src = crate::day_line::Source {
            engine: &core.engine,
            closes: core.quotes.closes(),
        };
        crate::day_line::decorate(&mut v, src, None);
        (generation, v.to_string())
    }

    /// Keeps the stock-context engine's favorites equal to the list (a rebuilt core starts with
    /// none), then one `favorites.update` when a row, a day line or the list changed and anyone is
    /// subscribed. Called every tick, subscribed or not, for the first part.
    pub fn publish_favorites(&self) {
        let clock = self.clock();
        let tau = clock.as_ref().map_or(0, |c| c.now.0);
        let (seq, frame) = {
            let mut core = self.0.core();
            let mut board = self.0.favorites.lock().expect("favorites lock");
            if let Some(cx) = core.context.as_mut()
                && cx.favorites() != board.list.as_slice()
            {
                cx.set_favorites(&board.list);
            }
            if core.rebuilding || self.0.favorites_subs.load(Ordering::Relaxed) == 0 {
                return;
            }
            let list = board.list.clone();
            let rows = Value::Array(self.favorites_rows(&core, &list, tau));
            let rows_changed = board.rows.as_ref() != Some(&rows);
            let mut v = json!({
                "type": "favorites.update",
                "t": clock.as_ref().map(|c| c.now.millis()),
                "tNs": clock.as_ref().map(|c| c.now.0),
                "symbols": list,
                "rows": rows.clone(),
            });
            let src = crate::day_line::Source {
                engine: &core.engine,
                closes: core.quotes.closes(),
            };
            crate::day_line::decorate(&mut v, src, Some(&mut board.lines));
            if !rows_changed && !board.list_changed && !crate::favorites::has_new_points(&v) {
                return;
            }
            board.rows = Some(rows);
            board.list_changed = false;
            board.generation += 1;
            (board.generation, v.to_string())
        };
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq,
            kind: OutKind::Favorites(frame),
        }));
    }

    /// Registers a `movers.subscribe` (the favorites guard's twin).
    pub fn movers_subscribe(&self) -> MoversGuard {
        self.0.movers_subs.fetch_add(1, Ordering::Relaxed);
        MoversGuard(self.0.clone())
    }

    /// Connections currently subscribed to the movers.
    pub fn movers_subscribers(&self) -> usize {
        self.0.movers_subs.load(Ordering::Relaxed)
    }

    /// What the movers board holds (the memory report): rows of the last ranking and day lines
    /// of the last update, both bounded by the lists (`crate::movers`, "Cost and memory").
    fn movers_cost(&self) -> Value {
        let b = self.0.movers.lock().expect("movers lock");
        let s = &b.by_session;
        json!({
            "rows": b.last.rows.len(),
            "lines": b.lines.len(),
            "session_rows": s.iter().map(|x| x.last.rows.len()).sum::<usize>(),
            "session_lines": s.iter().map(|x| x.lines.len()).sum::<usize>(),
        })
    }

    /// One ticker search over the quote board (`quotes.search.v1`, crate::quote_search), with
    /// the market clock it was taken at. `None` during a rebuild: the board is being
    /// refilled and a result cut from it would flicker; the `Resync` at its end resends every
    /// search's snapshot.
    pub fn quote_search(
        &self,
        q: &crate::quote_search::Query,
    ) -> Option<(Option<UnixNanos>, crate::quote_search::Results)> {
        let t = self.clock().map(|c| c.now);
        let assets = self.assets();
        let core = self.0.core();
        if core.rebuilding {
            return None;
        }
        Some((
            t,
            crate::quote_search::search(
                &core.quotes,
                self.0.band,
                &assets,
                &|s| core.context.as_ref().and_then(|cx| cx.float_shares(s)),
                q,
            ),
        ))
    }

    /// `assets.json` as loaded (a cheap `Arc` clone): names and exchanges for search frames.
    pub fn assets(&self) -> Arc<HashMap<String, AssetMeta>> {
        self.0.assets.lock().expect("assets lock").clone()
    }

    #[cfg(test)]
    pub fn set_assets_for_test(&self, names: &[(&str, &str)]) {
        let meta = |name: &str| AssetMeta {
            name: name.into(),
            exchange: "NASDAQ".into(),
        };
        let map = names.iter().map(|(s, n)| (s.to_string(), meta(n)));
        *self.0.assets.lock().expect("assets lock") = Arc::new(map.collect());
    }

    /// The `quotes.directory` frame: every candidate with its name and exchange.
    pub fn quote_directory(&self) -> String {
        crate::quote_search::directory_frame(&self.symbols(), &self.assets())
    }

    /// The last ranking as a `movers.snapshot` with whole day lines, and the movers generation it
    /// is consistent with: an update with a larger one is newer than it.
    pub fn movers_snapshot(&self) -> (u64, String) {
        let clock = self.clock().map(|c| c.now);
        let t = clock.map(UnixNanos::millis);
        let core = self.0.core();
        let board = self.0.movers.lock().expect("movers lock");
        // The sessions as of now, not the last tick's: a snapshot taken before the first tick
        // (or across a session boundary) still names the live session.
        let sessions = crate::movers::sessions_json(clock);
        let mut v = crate::movers::snapshot_frame(t, &board.last, &sessions);
        crate::time_marks::stamp_frame_ns(&mut v, clock.map(UnixNanos::nanos));
        let src = crate::day_line::Source {
            engine: &core.engine,
            closes: core.quotes.closes(),
        };
        crate::day_line::decorate_movers(&mut v, src, None);
        (board.generation, v.to_string())
    }

    /// Registers a `movers.session` for `kind` (Top Gainers by session, `crate::movers`): its
    /// session lines are read while anyone follows it.
    pub fn movers_session_subscribe(&self, kind: SessionKind) -> MoversSessionGuard {
        self.0.movers_session_subs[kind as usize].fetch_add(1, Ordering::Relaxed);
        MoversSessionGuard(self.0.clone(), kind)
    }

    /// Connections currently following session `kind`'s Top Gainers.
    pub fn movers_session_subscribers(&self, kind: SessionKind) -> usize {
        self.0.movers_session_subs[kind as usize].load(Ordering::Relaxed)
    }

    /// Session `kind`'s last ranking as a `movers.session.snapshot` with whole session lines, and
    /// that session's generation (as [`Market::movers_snapshot`]).
    pub fn movers_session_snapshot(&self, kind: SessionKind) -> (u64, String) {
        let t = self.clock().map(|c| c.now.millis());
        let core = self.0.core();
        let board = self.0.movers.lock().expect("movers lock");
        let sb = &board.by_session[kind as usize];
        let mut v = crate::movers::session_snapshot_frame(t, kind, sb.info.as_ref(), &sb.last);
        if let Some(info) = sb.info {
            crate::day_line::decorate_session(&mut v, &core.engine, info.id, None);
        }
        (sb.generation, v.to_string())
    }

    /// One movers tick (`crate::movers`): ranks the quote board once for every client, and when
    /// anyone is subscribed and something changed, broadcasts ONE `movers.update` with only the
    /// changed rows and day-line slices. Ranks with no subscriber too, so a new subscriber's
    /// snapshot is cut from a current ranking; the day lines are read only for subscribers.
    /// Throttled to one ranking per [`crate::movers::MIN_GAP`] of wall time. Returns whether it
    /// broadcast.
    pub fn publish_movers(&self) -> bool {
        self.publish_movers_at(std::time::Instant::now())
    }

    /// [`Market::publish_movers`] at a given wall instant (tests step it past the throttle).
    pub fn publish_movers_at(&self, now: std::time::Instant) -> bool {
        let clock = self.clock().map(|c| c.now);
        let t = clock.map(UnixNanos::millis);
        let mut out: Vec<Outbound> = Vec::new();
        {
            let core = self.0.core();
            if core.rebuilding {
                return false;
            }
            let mut board = self.0.movers.lock().expect("movers lock");
            if !board.throttle.ready(now) {
                return false;
            }
            let halted = |s: &str| core.rocket.is_halted(s);
            let runners = Self::runner_refs(&core, clock.map_or(0, |c| c.0));
            let mut next = crate::movers::rank(&core.quotes, halted);
            next.attach_runners(&runners);
            let d = crate::movers::diff(&board.last, &next);
            let sessions = crate::movers::sessions_json(clock);
            let sessions_changed = sessions != board.sessions;
            let mut frame = None;
            if self.movers_subscribers() > 0 {
                let mut all = crate::movers::member_rows(&next);
                let src = crate::day_line::Source {
                    engine: &core.engine,
                    closes: core.quotes.closes(),
                };
                crate::day_line::decorate_movers(&mut all, src, Some(&mut board.lines));
                frame =
                    crate::movers::update_frame(t, &d, all, sessions_changed.then_some(&sessions))
                        .map(|mut v| {
                            crate::time_marks::stamp_frame_ns(&mut v, clock.map(UnixNanos::nanos));
                            v.to_string()
                        });
            }
            if !d.is_empty() || frame.is_some() || sessions_changed {
                board.generation += 1;
            }
            board.last = next;
            board.sessions = sessions;
            if let Some(frame) = frame {
                out.push(Outbound {
                    seq: board.generation,
                    kind: OutKind::Movers(frame),
                });
            }

            // Top Gainers by session: the current trading date's four sessions (crate::movers).
            let infos = clock
                .map(|c| crate::movers::sessions_at(c).1)
                .unwrap_or_default();
            for kind in SessionKind::ALL {
                let info = infos.iter().find(|i| i.id.kind == kind).copied();
                let mut next = match info {
                    Some(i) => crate::movers::rank_session(&core.quotes, i.id, halted),
                    None => crate::movers::Ranked::default(),
                };
                next.attach_runners(&runners);
                let sb = &mut board.by_session[kind as usize];
                let d = crate::movers::diff(&sb.last, &next);
                let header_changed = info != sb.info;
                let mut frame = None;
                if self.movers_session_subscribers(kind) > 0 {
                    let mut all = crate::movers::member_rows(&next);
                    match info {
                        Some(i) => crate::day_line::decorate_session(
                            &mut all,
                            &core.engine,
                            i.id,
                            Some(&mut sb.lines),
                        ),
                        None => sb.lines = Default::default(),
                    }
                    frame = crate::movers::session_update_frame(
                        t,
                        kind,
                        info.as_ref(),
                        &d,
                        all,
                        header_changed,
                    )
                    .map(|v| v.to_string());
                }
                if !d.is_empty() || frame.is_some() || header_changed {
                    sb.generation += 1;
                }
                sb.last = next;
                sb.info = info;
                if let Some(frame) = frame {
                    out.push(Outbound {
                        seq: sb.generation,
                        kind: OutKind::MoversSession { kind, frame },
                    });
                }
            }
        }
        let sent = !out.is_empty();
        for o in out {
            let _ = self.0.tx.send(Arc::new(o));
        }
        sent
    }

    pub fn detection_subscribe(&self) -> DetectionGuard {
        self.0.detection_subs.fetch_add(1, Ordering::Relaxed);
        DetectionGuard(self.0.clone())
    }

    pub fn detection_snapshot(&self) -> (String, u64, String) {
        match self.0.detection.get() {
            Some(d) => d.frame("detection.snapshot"),
            None => (
                String::new(),
                0,
                crate::detection::frame_with_type(
                    "detection.snapshot",
                    json!({"enabled":false,
                "source":self.detection_source(),"runEpoch":"","cursor":0,"snapshot":null,
                "transitions":[],"replacement":true,"experimental":true,"alertsEnabled":false,
                "history":{"capacity":crate::detection::HISTORY_CAPACITY,"dropped":0,
                    "first_sequence":null,"last_sequence":null},"telemetry":{},
                "context":{},"profile":{"price_min_micros":self.0.band.min.micros(),"price_max_micros":self.0.band.max.micros(),
                    "research_min_micros":stock_context::DetectionPolicy::current().body.universe.research_band_min_micros,
                    "research_max_micros":stock_context::DetectionPolicy::current().body.universe.research_band_max_micros}}),
                ),
            ),
        }
    }

    /// The current detection frame as pieces (crate::detection::FrameParts), for a connection
    /// that takes delta frames; `None` without a detection runtime (then
    /// [`Market::detection_snapshot`] is the disabled frame).
    pub fn detection_parts(&self) -> Option<crate::detection::FrameParts> {
        self.0.detection.get().map(|d| d.parts())
    }

    pub fn detection_epoch_is_current(&self, epoch: &str) -> bool {
        self.0.detection.get().is_some_and(|d| d.is_epoch(epoch))
    }

    fn refresh_detection(&self, force: bool) {
        if !self.0.detection_on.load(Ordering::Relaxed) {
            return;
        }
        let Some(runtime) = self.0.detection.get() else {
            return;
        };
        // Without lanes: delivery, then core (the order this was built with). With lanes the
        // context lane captures holding delivery but never core, so core (which parks that lane
        // between two ops, delivery free) must come first here, or a hold would wait on a lane
        // waiting on this.
        let (_delivery, mut core);
        if self.0.lanes.get().is_some() {
            core = self.0.core();
            _delivery = self
                .0
                .detection_delivery
                .lock()
                .expect("detection delivery");
        } else {
            _delivery = self
                .0
                .detection_delivery
                .lock()
                .expect("detection delivery");
            core = self.0.core();
        }
        let Some((capture, watermark, rebuilding, gains, cue)) = ({
            let watermark = core.seq;
            let rebuilding = core.rebuilding;
            let capture = core.context.as_mut().and_then(|c| c.take_detection(force));
            // The rows' day gains: one board lookup per snapshot symbol (a few dozen at most),
            // only on the display cadence that walks the snapshot anyway.
            let gains = capture
                .as_ref()
                .and_then(|c| c.snapshot.as_ref())
                .map(|s| {
                    crate::detection::day_gains(crate::detection::snapshot_prices(s), |sym| {
                        core.quotes
                            .get(sym)
                            .and_then(|r| r.prev_close)
                            .map(|p| p.micros())
                    })
                })
                .unwrap_or_default();
            // The crossings this drain decided (crate::cue_notices), offered right away. With
            // nothing captured they stay for the next drain.
            let cue = match (&capture, core.context.as_mut()) {
                (Some(_), Some(c)) => c.take_cue_notices(),
                _ => Vec::new(),
            };
            // Live, the l-stack and b-good steps of `offer_notices` run HERE, under the core
            // already held, never through a second `core()` while `detection_delivery` is
            // locked. With lanes that second `core()` is a hold, and the context lane, resumed
            // by the release just before it, may already be waiting for `detection_delivery` in
            // `capture_on_lane`: the hold then waits for a lane that waits for this thread,
            // with the core lock held, so the ingest and every reader stop for good. That froze
            // production on 2026-12-08 (INGEST_LANES=1: the live ingest stopped at ~09:55:32Z,
            // /api/health at ~11:55Z once every tokio worker was parked on the core lock).
            // Test: `lanes_tests::a_forced_capture_with_cue_notices_never_deadlocks_the_lanes`.
            let cue = if self.0.mode == ClockMode::Live && capture.is_some() && !cue.is_empty() {
                let cue = self.lstack_observe(cue);
                Self::bgood_observe(&mut core, &cue);
                Ok(cue)
            } else {
                // A replay's practice frames (lanes are live only: `configure_features`).
                Err(cue)
            };
            capture.map(|c| (c, watermark, rebuilding, gains, cue))
        }) else {
            return;
        };
        drop(core);
        match cue {
            Ok(observed) => {
                // A cue rings like any notice: ec-1 stays quiet on its stock.
                self.admit_early(&observed, Vec::new());
                self.offer_to_sink(observed);
            }
            Err(cue) => self.offer_notices(cue),
        }
        self.deliver_detection(runtime, capture, watermark, rebuilding, gains);
    }

    /// The context lane's `refresh_detection(false)` after one of its ops (`crate::lanes`): the
    /// same capture, taken from the board the lane holds, delivered under `detection_delivery`
    /// as before. Returns the cue notices it decided, for the board lane to offer in order.
    pub(crate) fn capture_on_lane(
        &self,
        cx: &mut ContextBoard,
        seq: u64,
        rebuilding: bool,
    ) -> Option<Vec<crate::rocket::Notice>> {
        if !self.0.detection_on.load(Ordering::Relaxed) {
            return None;
        }
        let runtime = self.0.detection.get()?;
        let _delivery = self
            .0
            .detection_delivery
            .lock()
            .expect("detection delivery");
        // Not forced: no snapshot, so no day gains to join (they are read only for one).
        let capture = cx.take_detection(false)?;
        let cue = cx.take_cue_notices();
        self.deliver_detection(runtime, capture, seq, rebuilding, serde_json::Map::new());
        (!cue.is_empty()).then_some(cue)
    }

    /// The board lane's `offer_notices` for the context lane's cue notices of op `seq`
    /// (`crate::lanes`): b-good records them on the board the lane holds, then they go where
    /// [`Market::offer_notices`] sends them.
    pub(crate) fn offer_notices_from_lane(
        &self,
        rocket: &mut crate::rocket::RocketBoard,
        seq: u64,
        rebuilding: bool,
        notices: Vec<crate::rocket::Notice>,
    ) {
        if notices.is_empty() {
            return;
        }
        if self.0.mode != ClockMode::Live {
            if rebuilding {
                return;
            }
            self.0.opportunities.offer(&notices);
            let day = self.clock().and_then(|c| c.day);
            for n in &notices {
                let _ = self.0.tx.send(Arc::new(Outbound {
                    seq,
                    kind: OutKind::Practice(crate::practice::frame(n, day)),
                }));
            }
            return;
        }
        self.0.opportunities.offer(&notices);
        // l-stack-1 reads them exactly as [`Market::offer_notices`] does (same verdict, same
        // place in the offer order): the board lane applies cue notices in `seq` order, so its
        // picks land where the single-threaded ingest would put them.
        let notices = {
            let switches = crate::alerts::detectors::Switches::parse(None);
            let desk = crate::alerts::DeskKinds::default();
            let mut l = self.0.lstack.lock().expect("lstack lock");
            l.observe_all(notices, |n| desk.wants(n) && !switches.holds(n.kind))
        };
        if rocket.bgood().is_some() {
            rocket.bgood_record(&notices);
        }
        self.admit_early(&notices, Vec::new());
        if let Some(sink) = self.alert_sink() {
            for n in notices {
                sink.offer_runner(n);
            }
        }
    }

    fn deliver_detection(
        &self,
        runtime: &crate::detection::Runtime,
        capture: crate::detection::CoreCapture,
        watermark: u64,
        rebuilding: bool,
        gains: serde_json::Map<String, Value>,
    ) {
        let ross_on = self.0.context_on.load(Ordering::Relaxed);
        let mut context: serde_json::Map<String, Value> = capture.context.iter().map(|d| {
            let catalyst = match d.pillars.iter().find(|p| p.pillar == stock_context::PillarId::News).map(|p| p.state) {
                Some(stock_context::Tri::Pass) => "qualifying",
                Some(stock_context::Tri::Fail) => "none",
                _ => "unknown",
            };
            (d.symbol.clone(),json!({"ross_member":ross_on.then(|| d.membership.active().is_some()),"catalyst":catalyst}))
        }).collect();
        // Merged into each symbol's context entry: additive keys, so an old client ignores them;
        // a symbol with no context decision gets an entry holding only its gain.
        for (symbol, gain) in gains {
            if let (Value::Object(entry), Value::Object(g)) =
                (context.entry(symbol).or_insert_with(|| json!({})), gain)
            {
                entry.extend(g);
            }
        }
        runtime.accept(crate::detection::Capture {
            epoch: capture.epoch,
            snapshot: capture.snapshot.map(|snapshot| serde_json::to_value(snapshot).expect("core detection serializes")),
            telemetry: serde_json::to_value(capture.telemetry).expect("core detection telemetry serializes"),
            transitions: capture.transitions.into_iter().map(|t| serde_json::to_value(t).expect("core transition serializes")).collect(),
            input_watermark: watermark,
            restored: rebuilding || self.detection_source() != "live",
            rebuilding,
            context: Value::Object(context),
            profile: json!({"price_min_micros":self.0.band.min.micros(),"price_max_micros":self.0.band.max.micros(),
                "research_min_micros":capture.research_band.0,"research_max_micros":capture.research_band.1}),
            policy_hash: Some(capture.policy_hash),
        });
    }

    /// Advances ordinary display cues at <=4Hz. Significant transitions were already captured
    /// by apply(), independent of this publisher and of all chart/row subscriptions.
    pub fn publish_detection(&self) {
        self.refresh_detection(true);
        if self.0.detection_subs.load(Ordering::Relaxed) == 0 {
            return;
        }
        let Some(runtime) = self.0.detection.get() else {
            return;
        };
        let seq = {
            let core = self.0.core();
            if core.rebuilding {
                return;
            }
            core.seq
        };
        let signature = runtime.signature();
        let mut published = self
            .0
            .detection_published
            .lock()
            .expect("detection publication");
        if published.as_ref() == Some(&signature) {
            return;
        }
        let parts = runtime.parts();
        let frame = parts.full("detection.update");
        let (epoch, cursor) = (parts.epoch.clone(), parts.cursor);
        *published = Some((epoch.clone(), cursor));
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq,
            kind: OutKind::Detection {
                epoch,
                cursor,
                frame,
                parts: Arc::new(parts),
            },
        }));
    }

    fn detection_source(&self) -> &'static str {
        if self
            .0
            .info
            .lock()
            .expect("info lock")
            .as_ref()
            .is_some_and(|i| i.fixture)
        {
            "fixture"
        } else if self.0.mode == ClockMode::Live {
            "live"
        } else {
            "replay"
        }
    }

    /// The Ross Panel as a `ross.snapshot` frame (`enabled: false` with `STOCK_CONTEXT` off), with
    /// the engine seq it is consistent with.
    pub fn ross_snapshot(&self) -> (u64, String) {
        let now = self.clock().map_or(0, |c| c.now.0);
        let core = self.0.core();
        let readiness = self.0.readiness.lock().expect("readiness lock").clone();
        // The members' whole day lines (crate::day_line), read here at serialization time.
        let lines = crate::day_line::Source {
            engine: &core.engine,
            closes: core.quotes.closes(),
        };
        let frame = match core
            .context
            .as_ref()
            .filter(|_| self.0.context_on.load(Ordering::Relaxed))
        {
            Some(cx) => cx.panel_frame_with(
                "ross.snapshot",
                readiness.as_ref(),
                Some(lines),
                &Self::runner_refs(&core, now),
            ),
            None => crate::context::disabled_frame(),
        };
        (core.seq, frame)
    }

    /// A symbol's latest stock-context decision as a `context.decision` frame.
    pub fn context_decision(&self, symbol: &str) -> String {
        let core = self.0.core();
        let cx = core
            .context
            .as_ref()
            .filter(|_| self.0.context_on.load(Ordering::Relaxed));
        crate::context::decision_frame(symbol, cx.and_then(|c| c.decision(symbol)), cx.is_some())
    }

    /// Drains the context engine's bounded output journals (panel snapshots, setup log), from the
    /// quotes task, **whatever any client is doing**.
    ///
    /// The engine appends and its caller takes; nothing used to take the setup log at all, and
    /// panels were only taken inside `publish_context`, which returns early with no `ross`
    /// subscriber. An unattended live market therefore grew both without bound. The drain is
    /// in-memory under the core lock (no disk, no provider, no serialization), and the engine's
    /// counters say what it had to drop.
    ///
    /// Each drained snapshot is also captured for the baseline observation/latency scaffolding
    /// (`crate::observe`): a bounded `try_send` under the lock, absorbed into the summary once the
    /// lock is released. Returns what this call took.
    pub(crate) fn drain_context(&self) -> crate::context::DrainReport {
        self.drain_context_at(&mut crate::observe::wall_now)
    }

    /// [`Market::drain_context`] with the stage clock injected, so a test can check **where** it
    /// is read.
    ///
    /// `clock` is read once per drain, with the core lock already held. That is the whole point:
    /// a sample taken before `core.lock()` leaves the time spent waiting for the lock out of
    /// barrier-to-drain and under-reports the segment exactly when contention makes it worth
    /// measuring. One read covers the drain because the whole journal is taken inside a single
    /// critical section, microseconds apart.
    pub(crate) fn drain_context_at(
        &self,
        clock: &mut dyn FnMut() -> i64,
    ) -> crate::context::DrainReport {
        let sink = &self.0.observations;
        let (took, total, tel, cue, transitions) = {
            let mut core = self.0.core();
            let Some(cx) = core.context.as_mut() else {
                return Default::default();
            };
            let now = clock();
            let took = cx.drain_outputs(&mut |p| {
                sink.capture(crate::observe::Observation::of(
                    crate::observe::Stage::Drained,
                    p,
                    now,
                ));
            });
            (
                took,
                cx.drained(),
                cx.output_telemetry(),
                cx.take_cue_notices(),
                cx.take_setup_transitions(),
            )
        };
        self.offer_notices(cue);
        // Off the core lock; serialized on the log's own thread (crate::oplog).
        if let Some(log) = self.0.transition_log.get() {
            for t in transitions {
                log.send(
                    crate::oplog::et_date_ms(t.observed_at.div_euclid(1_000_000)),
                    move || transition_line(&t),
                );
            }
        }
        // Off the core lock: the queue is moved into the summary here, never under it.
        sink.absorb();
        if !took.is_empty() {
            tracing::debug!(
                panels = took.panels,
                setup_entries = took.setup_entries,
                panels_total = total.panels,
                setup_entries_total = total.setup_entries,
                complete = tel.complete(),
                "stock context outputs drained"
            );
        }
        if !tel.complete() {
            // Not a silent loss: a run whose journal is incomplete says so.
            tracing::warn!(
                panels_dropped = tel.panels_dropped,
                setup_entries_dropped = tel.setup_entries_dropped,
                panel_log_max = tel.panel_log_max,
                setup_log_max = tel.setup_log_max,
                "stock context outputs: the engine dropped outputs at its bound; the drained journal is incomplete"
            );
        }
        took
    }

    /// What the baseline observation/latency capture has recorded so far (`crate::observe`).
    /// Segments with too few samples report `insufficient_data`, never a percentile.
    pub(crate) fn observation_report(&self) -> crate::observe::ObservationReport {
        self.0.observations.report()
    }

    /// What the shadow measurement has so far (`crate::shadow`), or `None` when it is not
    /// attached.
    ///
    /// Settled against the **run's** clock — the latest barrier the board has decided at — not
    /// the wall clock: a replay's day is its own, and a session that closed yesterday must not
    /// reopen at this morning's 09:00.
    ///
    /// `insufficient_data` until a forward cohort of live closed sessions exists, which is the
    /// honest state and the only one this process can report.
    pub fn shadow_report(&self) -> Option<crate::shadow::ShadowReport> {
        // A read, and only a read. The capture's own thread folds and appends
        // (`crate::shadow::ShadowSink::spawn_absorber`); a reporter that did the folding would
        // put a file write behind whoever asked for a figure, and a capture that only advances
        // when someone looks at it is not a capture.
        Some(self.0.shadow.get()?.report())
    }

    /// What the admission journal has recorded so far (`crate::admit`), or `None` when this
    /// market writes none (a replay, or a live run with no recording to restore from).
    pub fn admission_report(&self) -> Option<crate::admit::AdmissionReport> {
        self.0.admissions.get().map(|j| j.report())
    }

    /// Logs the observation capture's counters and segments, from the quotes task about once a
    /// minute. A segment under its sample floor prints `insufficient_data` rather than a number,
    /// and `complete` says whether anything was dropped: this is capture scaffolding for the
    /// agreed measurement program, never a latency guarantee or a comparison with anything.
    pub(crate) fn log_observations(&self) {
        let r = self.observation_report();
        let w = self.warmup_stats();
        let readiness = self.readiness();
        if r.captured == 0 && w.candidates == 0 && readiness.is_none() {
            return;
        }
        // The journal's own counters, said out loud: a run whose journal has holes cannot be
        // restored from exactly, and that is worth knowing before a restart rather than after.
        // The shadow line stands on its own (it used to be logged only when a journal existed,
        // and the journal is now opt-in), and never waits for the capture's fold.
        {
            if let Some(sh) = self.0.shadow.get().and_then(|s| s.try_report()) {
                tracing::info!(
                    definitions = sh.definitions,
                    live_closed_sessions = sh.live_sessions,
                    candidate_then_strict = sh.candidate_then_strict,
                    candidate_only = sh.candidate_only,
                    neither = sh.neither,
                    censored = sh.censored_sessions,
                    missing = sh.missing_sessions,
                    rejected = sh.rejected_sessions,
                    synthetic = sh.synthetic_sessions,
                    dropped = sh.dropped_sessions,
                    complete = sh.complete(),
                    outcome = %sh.outcome.line(),
                    "shadow measurement (a description of what was observed, never a claim that either label is better)"
                );
            }
        }
        if let Some(j) = self.admission_report() {
            tracing::info!(
                admitted = j.admitted,
                written = j.written,
                dropped_queue_full = j.dropped,
                write_errors = j.errors,
                queue_capacity = j.queue_capacity,
                complete = j.complete(),
                "admission journal (what a restart of this day could prove)"
            );
        }
        tracing::info!(
            readiness = readiness
                .as_ref()
                .map(|x| x.summary_line())
                .unwrap_or_else(|| "not taken yet".into()),
            warmup_candidates = w.candidates,
            warmup_queued = w.queued,
            warmup_filed = w.filed,
            warmup_dropped_queue_full = w.full,
            warmup_flush_errors = w.flush_errors,
            captured = r.captured,
            dropped = r.dropped,
            absorbed = r.absorbed,
            queue_capacity = r.queue_capacity,
            untimed_replay = r.untimed_replay,
            complete = r.complete(),
            any_segment_measured =
                r.barrier_to_drain.measured() || r.barrier_to_publish.measured(),
            barrier_to_drain = %r.barrier_to_drain.line(),
            barrier_to_publish = %r.barrier_to_publish.line(),
            "stock context observations (capture scaffolding, not a latency guarantee)"
        );
    }

    /// One `ross.update` when the panel changed and anyone is subscribed (from the quotes task,
    /// at most once per wall second). Skipped during a rebuild, like the other boards.
    pub fn publish_context(&self) {
        if !self.0.context_on.load(Ordering::Relaxed)
            || self.0.ross_subs.load(Ordering::Relaxed) == 0
        {
            return;
        }
        let now = self.clock().map_or(0, |c| c.now.0);
        let (seq, frame, snap) = {
            let mut core = self.0.core();
            if core.rebuilding {
                return;
            }
            let seq = core.seq;
            let runners = Self::runner_refs(&core, now);
            let readiness = self.0.readiness.lock().expect("readiness lock").clone();
            // Disjoint borrows: the board's day-line baseline moves, the candles are only read.
            let Core {
                context,
                engine,
                quotes,
                ..
            } = &mut *core;
            let lines = crate::day_line::Source {
                engine,
                closes: quotes.closes(),
            };
            match context
                .as_mut()
                .and_then(|c| c.take_update_with(readiness.as_ref(), Some(lines), &runners))
            {
                Some((frame, snap)) => (seq, frame, snap),
                None => return,
            }
        };
        // The publication time of the snapshot this frame carries, for `crate::observe`: sampled
        // here, with the frame already serialized and the core lock released, so the segment ends
        // at **this server's own broadcast**. It says nothing about network transport, a client's
        // receipt or what a browser rendered; those are separate segments nothing measures yet.
        //
        // `snap` is `None` when the frame goes out only because the readiness summary moved: the
        // panel in it is the one already published, so counting it again would inflate the
        // observation count and add a latency sample for a detection that did not happen.
        if let Some(snap) = &snap {
            self.0.observations.capture(crate::observe::Observation::of(
                crate::observe::Stage::Published,
                snap,
                crate::observe::wall_now(),
            ));
        }
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq,
            kind: OutKind::Ross(frame),
        }));
    }

    /// The last ranked board as a `pressure.snapshot` frame, with the engine seq it is consistent
    /// with. Empty until the first ranking (at most a second after start or a rebuild).
    pub fn pressure_snapshot(&self) -> (u64, String) {
        let t = self.clock().map(|c| c.now);
        let (seq, cards) = {
            let core = self.0.core();
            (core.seq, core.pressure_cards.clone())
        };
        (seq, pressure_frame("pressure.snapshot", t, &cards))
    }

    /// One ranking of the pressure board ([`PressureBoard::tick`] at the market clock), and, when
    /// the cards changed and anyone is subscribed, one `pressure.update`. Ranks even with no
    /// subscriber (module docs). Returns whether it broadcast. Public so tests can tick
    /// deterministically.
    pub fn publish_pressure(&self) -> bool {
        let Some(clock) = self.clock() else {
            return false;
        };
        let band = self.0.band;
        let (seq, cards, appeared) = {
            let mut core = self.0.core();
            if core.rebuilding {
                return false;
            }
            let Core {
                pressure,
                last_price,
                quotes,
                ..
            } = &mut *core;
            let cards: Vec<PressureCardWire> = pressure
                .tick(clock.now.0, |s| {
                    last_price.get(s).is_some_and(|p| band.contains(p.price))
                })
                .iter()
                .map(|c| PressureCardWire::new(c, quotes, last_price))
                .collect();
            // Price alerts on pressure (crate::alerts): the watched symbols' scores, on or off
            // the board, at the same clock. try_send, as on the ingest path.
            if let Some(sink) = self.0.alerts.get() {
                let session = market_events::classify(clock.now).map(|s| (s.date, s.kind));
                for symbol in sink.pressure_watch().iter() {
                    if let Some(sc) = pressure.score_of(symbol, clock.now.0) {
                        sink.offer(crate::alerts::eval::Input::Pressure {
                            symbol: symbol.clone(),
                            pressure: sc.pressure,
                            bull: sc.bull(),
                            ts: clock.now.millis(),
                            session,
                        });
                    }
                }
            }
            // A gauge that was not on the board a second ago (the Halt watcher push, off by
            // default: crate::alerts::runners). Not on the first ranking after a start.
            let primed = self.0.pressure_primed.swap(true, Ordering::Relaxed);
            let appeared: Vec<crate::rocket::Notice> = if primed {
                cards
                    .iter()
                    .filter(|c| !core.pressure_cards.iter().any(|o| o.s == c.s))
                    .map(|c| c.notice(clock.now.0))
                    .collect()
            } else {
                Vec::new()
            };
            // T2-c4's HALT add-on (crate::c4_live::halt_addon): the bull gauges it keeps, as
            // their own kind beside the gauge's notice.
            let addon: Vec<crate::rocket::Notice> = appeared
                .iter()
                .filter_map(|n| core.rocket.halt_addon(n))
                .collect();
            let mut appeared = appeared;
            appeared.extend(addon);
            if cards == core.pressure_cards {
                return false;
            }
            core.pressure_cards = cards.clone();
            (core.seq, cards, appeared)
        };
        self.offer_notices(appeared);
        if self.pressure_subscribers() == 0 {
            return false;
        }
        let frame = pressure_frame("pressure.update", Some(clock.now), &cards);
        let _ = self.0.tx.send(Arc::new(Outbound {
            seq,
            kind: OutKind::Pressure(frame),
        }));
        true
    }

    /// `{"type", "t", "tNs", "quotes": [row...], "gone"?: [symbol...]}`; the row shape is
    /// [`WireQuote`].
    fn quotes_frame(
        &self,
        kind: &'static str,
        now: Option<UnixNanos>,
        rows: &[QuoteRow],
        gone: &[Arc<str>],
    ) -> String {
        let assets = self.0.assets.lock().expect("assets lock").clone();
        let quotes: Vec<WireQuote<'_>> = rows
            .iter()
            .map(|r| {
                // Names only where the client cannot have them yet: every snapshot row, and an
                // update row whose symbol just entered the band. Never invented: a symbol missing
                // from assets.json has no name and the client shows the symbol.
                let meta = if r.entering {
                    assets.get(&*r.symbol)
                } else {
                    None
                };
                WireQuote {
                    s: &r.symbol,
                    p: r.last.to_f64(),
                    o: r.reference.to_f64(),
                    // Static for the day: every snapshot row and entering row, and an update row
                    // only when its trading date moved on and the reference with it.
                    pc: (r.entering || r.prev_close_changed)
                        .then_some(r.prev_close)
                        .flatten()
                        .map(Price::to_f64),
                    pcb: r.basis.tag(),
                    v: r.volume,
                    n: r.trades,
                    pre: (!r.regular_open).then_some(true),
                    name: meta.map(|m| m.name.as_str()).filter(|n| !n.is_empty()),
                    x: meta.map(|m| m.exchange.as_str()).filter(|x| !x.is_empty()),
                }
            })
            .collect();
        let gone: Vec<&str> = gone.iter().map(|s| &**s).collect();
        serde_json::to_string(&QuotesMessage {
            kind,
            t: now.map(UnixNanos::millis),
            t_ns: now.map(UnixNanos::nanos),
            quotes,
            gone,
        })
        .expect("quotes serialize")
    }

    /// The archive this market reads (`ARCHIVE_ROOT`), once it started on one; `None` for an
    /// idle or provider-less market. The replay bar's alert dots are read beside it
    /// (`crate::replay_alerts`).
    pub fn archive_root(&self) -> Option<std::path::PathBuf> {
        self.0.running_archive.get().map(|a| a.root().to_path_buf())
    }

    /// `GET /api/replay/state`.
    ///
    /// `days`: every day `replay.control {action: "day"}` accepts, ascending, as
    /// `{day: "YYYY-MM-DD", fixture, symbols}` (empty when the day cannot be switched: live mode).
    /// It is here rather than on the socket because it changes a few times a month and only the
    /// day menu needs it; the clients fetch this route when the menu opens. `day` is the day
    /// being replayed now.
    pub fn state_json(&self) -> Value {
        let clock = self.clock();
        let info = self.info();
        let info = info.as_deref();
        let seq = self.0.core().seq;
        json!({
            "mode": self.0.mode.as_str(),
            "status": *self.0.status.lock().expect("status lock"),
            "source": info.map(|i| i.label.clone()),
            "day": info.and_then(|i| i.day).map(|d| d.to_string()),
            "fixture": info.is_some_and(|i| i.fixture),
            "symbols": self.symbols(),
            "controllable": self.0.control.is_some(),
            "scope": self.scope_json(),
            "loading": self.loading(),
            "asleep": self.asleep(),
            "clock": clock.as_ref().map(clock_info),
            "start": clock.as_ref().and_then(|c| c.start).map(UnixNanos::millis),
            "end": clock.as_ref().and_then(|c| c.end).map(UnixNanos::millis),
            "finished": clock.as_ref().is_some_and(|c| c.finished),
            "events": clock.as_ref().map_or(0, |c| c.events),
            "seq": seq,
            "days": self.days(),
            "session": crate::history::session_json(self),
            "history": crate::history::history_json(self),
        })
    }

    /// `GET /api/symbols`. Live: `session` names the trading day the board and charts show
    /// (`{day, current, provisional}`; `current: false` is the last session, shown while the
    /// market is closed), or null before any. The same fields as a `symbols.snapshot`
    /// (crate::symbols), which is what a client subscribed over the socket gets instead.
    pub fn symbols_json(&self) -> Value {
        let (_, symbols, total) = self.symbol_parts();
        let mut v = self.symbols_meta(total, symbols.len(), crate::history::session_json(self));
        v["symbols"] = json!(symbols);
        v
    }

    /// Whether a rebuild is under way, the candidates (sorted) and how many symbols are known,
    /// from one pass under the core lock.
    fn symbol_parts(&self) -> (bool, Vec<String>, usize) {
        let outside = self.candidates_out_of_scope();
        let core = self.0.core();
        let all = self.all_symbols(&core);
        let total = all.len();
        let candidates = all
            .into_iter()
            .filter(|s| Self::candidate_in(&core, self.0.band, s) || outside(s))
            .collect();
        (core.rebuilding, candidates, total)
    }

    /// `/api/symbols` without `symbols` (crate::symbols, the "meta").
    fn symbols_meta(&self, total: usize, candidates: usize, session: Value) -> Value {
        let info = self.info();
        let info = info.as_deref();
        json!({
            "mode": self.0.mode.as_str(),
            "status": self.0.status.lock().expect("status lock").state,
            "source": info.map(|i| i.label.clone()),
            "day": info.and_then(|i| i.day).map(|d| d.to_string()),
            "fixture": info.is_some_and(|i| i.fixture),
            "priceBand": {"min": self.0.band.min.to_string(), "max": self.0.band.max.to_string()},
            "screened": {"total": total, "candidates": candidates},
            "session": session,
        })
    }

    /// Brings the published candidate list up to date (crate::symbols) and broadcasts the
    /// `symbols.update` when it changed, under the list's lock so updates reach the channel in
    /// `rev` order. Skipped during a rebuild (a seek's or day switch's empty-then-growing list
    /// would go out as thousands of adds and removes; the rebuild's resync sends the snapshot
    /// instead), except before anything was ever published: a subscribe during the startup
    /// catch-up must still get the meta (mode, status, day). `session` is read again only when
    /// `read_session` (it reads the archive); otherwise the last one.
    /// Lock order: the list's lock, then core (`symbol_parts`, `session_json`); never core first.
    /// The list is read under the list's lock, not before it: the 1 Hz tick and a subscribe can
    /// refresh at once, and a list read first could be published after a newer one, so a stock
    /// would leave and come back (a spurious remove/add pair) until the next tick.
    fn refresh_symbols(&self, read_session: bool) {
        let mut p = self.0.symbols.lock().expect("symbols lock");
        let (rebuilding, symbols, total) = self.symbol_parts();
        if rebuilding && !p.meta.is_null() {
            return;
        }
        let session = if read_session || p.meta.is_null() {
            crate::history::session_json(self)
        } else {
            p.meta["session"].clone()
        };
        let meta = self.symbols_meta(total, symbols.len(), session);
        if let Some(frame) = crate::symbols::advance(&mut p, symbols, meta) {
            let _ = self.0.tx.send(Arc::new(Outbound {
                seq: p.rev,
                kind: OutKind::Symbols(frame),
            }));
        }
    }

    /// The 1 Hz tick's part (`n` = the tick count): nothing while nobody subscribes, so an idle
    /// server never walks the symbol list. A first subscribe catches the baseline up itself.
    pub fn publish_symbols(&self, n: u64) {
        if self.0.symbols_subs.load(Ordering::Relaxed) == 0 {
            return;
        }
        self.refresh_symbols(n.is_multiple_of(crate::symbols::SESSION_EVERY_TICKS));
    }

    /// The list now as a `symbols.snapshot`, with the `rev` it is at: a connection forwards only
    /// updates with a larger one. Refreshes first, so the snapshot is current and is the very
    /// baseline later updates are diffed against.
    pub fn symbols_snapshot(&self) -> (u64, String) {
        self.refresh_symbols(true);
        let p = self.0.symbols.lock().expect("symbols lock");
        (p.rev, crate::symbols::snapshot_frame(&p))
    }

    /// Registers a `symbols.subscribe`; the count drops with the guard.
    pub fn symbols_subscribe(&self) -> SymbolsGuard {
        self.0.symbols_subs.fetch_add(1, Ordering::Relaxed);
        SymbolsGuard(self.0.clone())
    }
}

/// A slot's hold on its indicator studies (crate::indicators): released when dropped. Takes the
/// core lock in `drop`, so it must never be dropped while that lock is held (only connections
/// hold one).
pub struct IndicatorLease {
    inner: Arc<Inner>,
    studies: Studies,
}

impl IndicatorLease {
    pub fn studies(&self) -> &Studies {
        &self.studies
    }
}

impl Drop for IndicatorLease {
    fn drop(&mut self) {
        if self.studies.chart.timeframe.daily()
            && let Some(a) = self.inner.running_archive.get()
        {
            crate::daily_chart::store(a).studies_release(&self.studies);
        }
        if let Ok(mut core) = self.inner.core.lock() {
            core.indicators.release(&self.studies);
        }
    }
}

/// A chart slot's hold on its symbol's broadcast increments ([`Market::chart_watch`]): released
/// when dropped. Takes the core lock in `drop`, like [`IndicatorLease`], so it must never be
/// dropped under that lock.
pub struct ChartWatch {
    inner: Arc<Inner>,
    symbol: String,
}

impl Drop for ChartWatch {
    fn drop(&mut self) {
        if let Ok(mut core) = self.inner.core.lock()
            && let Some(n) = core.chart_watch.get_mut(&self.symbol)
        {
            *n -= 1;
            if *n == 0 {
                core.chart_watch.remove(&self.symbol);
            }
        }
    }
}

/// A slot's hold on its levels or zones (crate::chart_context): released when dropped. Takes the
/// core lock in `drop`, like [`IndicatorLease`], so it must never be dropped under that lock.
pub struct ContextLease {
    inner: Arc<Inner>,
    key: ContextKey,
}

impl ContextLease {
    pub fn key(&self) -> &ContextKey {
        &self.key
    }
}

impl Drop for ContextLease {
    fn drop(&mut self) {
        if let Ok(mut core) = self.inner.core.lock() {
            core.chart_context.release(&self.key);
        }
    }
}

impl From<ContextFrame> for OutKind {
    fn from(f: ContextFrame) -> Self {
        match f {
            ContextFrame::Levels(key, json) => OutKind::Levels { key, json },
            ContextFrame::Zones(key, json) => OutKind::Zones { key, json },
        }
    }
}

/// Decrements the `symbols.subscribe` count when dropped.
pub struct SymbolsGuard(Arc<Inner>);

impl Drop for SymbolsGuard {
    fn drop(&mut self) {
        self.0.symbols_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the quotes subscriber count when dropped.
pub struct QuotesGuard(Arc<Inner>);

impl Drop for QuotesGuard {
    fn drop(&mut self) {
        self.0.quote_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the Rocket watch subscriber count when dropped.
/// Decrements the HOD scanner subscriber count when dropped.
pub struct HodGuard(Arc<Inner>);

/// One `ai.subscribe` connection; dropping it unsubscribes.
pub struct AiGuard(Arc<Inner>);

impl Drop for AiGuard {
    fn drop(&mut self) {
        self.0.ai_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the News pending subscriber count when dropped.
pub struct PendingGuard(Arc<Inner>);

/// A [`Market`] that does not keep it alive, for its own tasks.
pub(crate) struct WeakMarket(std::sync::Weak<Inner>);

impl WeakMarket {
    pub(crate) fn upgrade(&self) -> Option<Market> {
        self.0.upgrade().map(Market)
    }
}

/// One `opportunities.subscribe` connection; dropping it unsubscribes.
pub struct OpportunitiesGuard(Arc<Inner>);

impl Drop for OpportunitiesGuard {
    fn drop(&mut self) {
        self.0.opportunities.subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// One `prewatch.subscribe` connection; dropping it unsubscribes.
pub struct PrewatchGuard(Arc<Inner>);

impl Drop for PrewatchGuard {
    fn drop(&mut self) {
        self.0.prewatch_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.0.pending_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for HodGuard {
    fn drop(&mut self) {
        self.0.hod_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct RocketGuard(Arc<Inner>);

impl Drop for RocketGuard {
    fn drop(&mut self) {
        self.0.rocket_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the Ross Panel subscriber count when dropped.
pub struct RossGuard(Arc<Inner>);

pub struct DetectionGuard(Arc<Inner>);

impl Drop for DetectionGuard {
    fn drop(&mut self) {
        self.0.detection_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for RossGuard {
    fn drop(&mut self) {
        self.0.ross_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the favorites subscriber count when dropped.
pub struct FavoritesGuard(Arc<Inner>);

impl Drop for FavoritesGuard {
    fn drop(&mut self) {
        self.0.favorites_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements a session's Top Gainers follower count when dropped.
pub struct MoversSessionGuard(Arc<Inner>, SessionKind);

impl MoversSessionGuard {
    pub fn kind(&self) -> SessionKind {
        self.1
    }
}

impl Drop for MoversSessionGuard {
    fn drop(&mut self) {
        self.0.movers_session_subs[self.1 as usize].fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the movers subscriber count when dropped.
pub struct MoversGuard(Arc<Inner>);

impl Drop for MoversGuard {
    fn drop(&mut self) {
        self.0.movers_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Decrements the pressure subscriber count when dropped.
pub struct PressureGuard(Arc<Inner>);

impl Drop for PressureGuard {
    fn drop(&mut self) {
        self.0.pressure_subs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// One Halt watcher card on the wire (`pressure.snapshot` / `pressure.update`):
///
/// - `s` symbol; `p` last price, `pc` previous close and `o` the fallback reference, exactly the
///   quote row's (`WireQuote`), so the card's change % is the search's and the chart header's;
/// - `risk` 0-100, the halt-risk score the gauge fills with (`crate::pressure`, "Halt risk");
///   `side` (`bull` | `bear`) the side the build-up pushes: buying toward the upper LULD band,
///   selling toward the lower;
/// - `rise` the build-up: that side's pressure now minus a horizon earlier (points, −100…100),
///   and `riseSecs` the horizon (`crate::pressure::HORIZON`, 30);
/// - `band` the modelled LULD band on that side (dollars) and `toBand` the distance to it in
///   percent of the price (two decimals; 0 at or past the band);
/// - `toBandSecs` the projected seconds to that band at the pace of the last horizon
///   (`crate::pressure::Risk::eta_secs`, `pressure.eta.v1`): whole seconds, 0 at the band;
///   absent when the price is not moving toward it, would take over 10 minutes, or is halted
///   (a frozen projection would count down nothing);
/// - `pressure` 0-100, the flow pressure itself, with `buyShare` (0-1, two decimals) and `pace`
///   (multiple of the symbol's average volume per minute so far this session, one decimal), its
///   inputs, for a tooltip;
/// - `halt` `{start, reason, reopenEst?, extended?}` while halted (`start` epoch ms, `reason` the
///   provider's, e.g. `LUDP`; the last two only for a LULD pause, `halts.reopen.v1`,
///   [`chart_engine::pause`]); every reading above is then the one frozen at the halt.
///
/// Rounded so a board that did not visibly change compares equal and sends nothing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PressureCardWire {
    s: String,
    p: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pc: Option<f64>,
    o: f64,
    risk: u8,
    side: &'static str,
    rise: i16,
    #[serde(rename = "riseSecs")]
    rise_secs: u8,
    band: f64,
    #[serde(rename = "toBand")]
    to_band: f64,
    #[serde(rename = "toBandSecs", skip_serializing_if = "Option::is_none")]
    to_band_secs: Option<u32>,
    pressure: u8,
    #[serde(rename = "buyShare")]
    buy_share: f64,
    pace: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    halt: Option<HaltInfo>,
}

impl PressureCardWire {
    /// The Halt watcher push for this card appearing at `now` (epoch ns): one event per
    /// appearance (`crate::alerts::runners`).
    fn notice(&self, now: i64) -> crate::rocket::Notice {
        crate::rocket::Notice {
            spread_bp: None,
            no_quote: false,
            kind: crate::rocket::NoticeKind::Halt,
            alert_id: format!("{}-h{}", self.s, now.div_euclid(1_000_000_000)),
            symbol: self.s.clone(),
            at_ns: now,
            price: self.p,
            from_flag_pct: None,
            reasons: Vec::new(),
            since_start_min: None,
            exec_ns: None,
            detail: Some(crate::rocket::NoticeDetail::Halt {
                bull: self.side == "bull",
                risk: self.risk,
                band: self.band,
                secs: self.to_band_secs,
            }),
        }
    }

    fn new(c: &Card, quotes: &QuoteBoard, last_price: &HashMap<String, LastPrice>) -> Self {
        let row = quotes.get(&c.symbol);
        // A ranked symbol is in the band, so it has a price; the quote row normally has it too.
        let p = row
            .as_ref()
            .map(|r| r.last)
            .or_else(|| last_price.get(&*c.symbol).map(|p| p.price))
            .unwrap_or(Price::ZERO);
        PressureCardWire {
            s: c.symbol.to_string(),
            p: p.to_f64(),
            pc: row.as_ref().and_then(|r| r.prev_close).map(Price::to_f64),
            o: row.as_ref().map_or(p, |r| r.reference).to_f64(),
            risk: c.risk.risk,
            side: if c.risk.up { "bull" } else { "bear" },
            rise: c.risk.rise,
            rise_secs: (crate::pressure::HORIZON / 1_000_000_000) as u8,
            band: c.risk.band.to_f64(),
            to_band: (c.risk.to_band * 10_000.0).round() / 100.0,
            to_band_secs: c.halt.is_none().then(|| c.risk.eta_secs()).flatten(),
            pressure: c.score.pressure,
            buy_share: (c.score.buy_share * 100.0).round() / 100.0,
            pace: (c.score.pace * 10.0).round() / 10.0,
            halt: c.halt.clone(),
        }
    }
}

/// `pressure.snapshot` / `pressure.update`: `{"type", "t", "tNs", "board": [card...]}`, the whole
/// board in display order either way (six cards at most, so an update replaces rather than
/// patches).
fn pressure_frame(
    kind: &'static str,
    now: Option<UnixNanos>,
    cards: &[PressureCardWire],
) -> String {
    #[derive(Serialize)]
    struct PressureMessage<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        t: Option<i64>,
        /// `t` in exchange-time ns (`times.ns.v1`, crate::time_marks).
        #[serde(rename = "tNs")]
        t_ns: Option<i64>,
        board: &'a [PressureCardWire],
    }
    serde_json::to_string(&PressureMessage {
        kind,
        t: now.map(UnixNanos::millis),
        t_ns: now.map(UnixNanos::nanos),
        board: cards,
    })
    .expect("pressure serializes")
}

/// `quotes.snapshot` / `quotes.update`.
#[derive(Serialize)]
struct QuotesMessage<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    /// The replay (or live) clock in epoch ms when the rows were taken; null before any clock.
    t: Option<i64>,
    /// `t` in exchange-time ns (`times.ns.v1`, crate::time_marks).
    #[serde(rename = "tNs")]
    t_ns: Option<i64>,
    quotes: Vec<WireQuote<'a>>,
    /// Update only: symbols that left the price band (the client drops them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gone: Vec<&'a str>,
}

/// One quote row. Compact keys, because a snapshot carries every candidate (thousands):
///
/// - `s` symbol; `p` last price; `pc` the previous trading day's official close, the change-%
///   reference whenever present (from `daily-closes.json`; sent in snapshots, for rows entering the
///   band, and in an update only when it changes, i.e. the row's trading date moved on: clients
///   keep the last one they got); `o` the fallback reference when there is no `pc` (the regular
///   open, or the day's first price while `pre` is set). Prices are JSON numbers in dollars like
///   every chart wire price (`Price::to_f64`, exact for whole cents and the sub-penny ticks below
///   $1); `/api/symbols`' `priceBand` uses decimal strings because it is configuration, not data;
/// - `v` day volume (shares) and `n` prints counted, by the candles' volume rule;
/// - `pre: true` only while the symbol has no print at/after 09:30 yet (omitted otherwise); it
///   describes `o`, so it only matters to a client without `pc`;
/// - `name` / `x` (listing exchange) only in snapshots and for update rows entering the band, and
///   only when `assets.json` has them.
#[derive(Serialize)]
struct WireQuote<'a> {
    s: &'a str,
    p: f64,
    o: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pc: Option<f64>,
    /// `split` when `pc` was put on today's basis by a known split, `guard` when the close was
    /// withheld because the day trades on another basis (crate::quotes::PcBasis); absent for a
    /// plain close. On every row that has one, so a client never keeps a stale `pc` beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pcb: Option<&'static str>,
    v: u64,
    n: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pre: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<&'a str>,
}

/// `assets.json` from the archive root. Optional: a missing or unreadable file leaves names empty
/// (logged), it never stops the server.
fn load_assets(archive: &Archive) -> HashMap<String, AssetMeta> {
    match archive.read_assets() {
        Ok(Some(m)) => {
            tracing::info!(assets = m.len(), path = %archive.assets_path().display(), "asset metadata loaded");
            m.into_iter().collect()
        }
        Ok(None) => {
            tracing::warn!(path = %archive.assets_path().display(), "no assets.json: ticker names fall back to symbols (`swimport alpaca-assets` writes it)");
            HashMap::new()
        }
        Err(e) => {
            tracing::warn!(error = %e, "assets.json unreadable: ticker names fall back to symbols");
            HashMap::new()
        }
    }
}

/// `daily-closes.json` from the archive root, indexed per symbol. Optional like `assets.json`: a
/// missing or unreadable file leaves every row on the open fallback (logged), it never stops the
/// server.
fn load_closes(archive: &Archive) -> PrevCloses {
    let path = archive.daily_closes_path();
    match archive.read_daily_closes() {
        Ok(Some(m)) => {
            let (idx, dropped) = PrevCloses::new(&m);
            let idx = idx.with_splits(load_splits(archive));
            tracing::info!(
                days = m.len(),
                first = ?m.keys().next(),
                last = ?m.keys().next_back(),
                symbols = idx.symbols(),
                dropped,
                path = %path.display(),
                "daily closes loaded: change % is against the previous close"
            );
            idx
        }
        Ok(None) => {
            tracing::warn!(path = %path.display(), "no daily-closes.json: change % falls back to the open (`swimport alpaca-daily-closes` writes it)");
            PrevCloses::default()
        }
        Err(e) => {
            tracing::warn!(error = %e, "daily-closes.json unreadable: change % falls back to the open");
            PrevCloses::default()
        }
    }
}

/// The corporate-actions ledger (`$ARCHIVE_ROOT/corporate-actions/ledger.json`, kept by
/// `swimport maintain` from the provider's announcements).
fn ledger_path(archive: &Archive) -> std::path::PathBuf {
    archive.corporate_actions_root().join("ledger.json")
}

/// The splits the ledger knows, for putting raw previous closes on a later day's share basis
/// (`market_archive::PrevCloses::with_splits`; owner 2026-10-30: reverse splits topped Top
/// Gainers at +3,900 %). Optional: a missing ledger is none known, an unreadable one is logged
/// and treated the same; either way the quote board's split guard still holds a day that plainly
/// trades on another basis (`crate::quotes::split_guard`).
fn load_splits(archive: &Archive) -> Vec<market_archive::SplitFact> {
    match archive.read_action_ledger() {
        Ok(l) => {
            let s = market_archive::splits_from_ledger(&l);
            tracing::info!(
                actions = l.len(),
                splits = s.len(),
                "corporate-actions ledger read: previous closes split-adjusted"
            );
            s
        }
        Err(e) => {
            tracing::warn!(error = %e, "corporate-actions ledger unreadable: previous closes are raw (the split guard still applies)");
            Vec::new()
        }
    }
}

/// When a revision reached this process: its receive time when the feed knows it, else its
/// publication time. The same rule a print's admission uses, so a revision is never admitted
/// before the print it revises.
fn revision_admit(e: &MarketEvent) -> UnixNanos {
    match e {
        MarketEvent::Correction(c) => c.receive_ts.unwrap_or(c.event_ts),
        MarketEvent::Cancel(c) => c.receive_ts.unwrap_or(c.event_ts),
        other => other.event_ts(),
    }
}

/// A queued `replay.control`'s outcome ([`Market::queue_control`]).
pub type QueuedControl = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<ClockState, ControlError>> + Send + 'static>,
>;

fn clock_frame(
    c: &ClockState,
    scope: Option<&'static str>,
    loading: Option<ReplayLoading>,
) -> String {
    serde_json::to_string(&ClockMessage {
        kind: "replay.clock",
        clock: &clock_info(c),
        scope,
        loading,
    })
    .expect("clock serializes")
}

fn control_failed(e: ReplayCommandError) -> ControlError {
    match e {
        ReplayCommandError::Rejected(m) => ControlError::Rejected(m),
        ReplayCommandError::Stopped => ControlError::Failed(e.to_string()),
    }
}

/// `replay.control {action, value}` → a replay command.
///
/// - `play`, `pause`, `step` (one event): no value;
/// - `stepInterval`: value = timeframe label (`"15s"`, `"30s"`, `"1m"`, `"5m"`; default `"1m"`);
/// - `seek`: value = epoch ms (number) or RFC 3339 string;
/// - `speed`: value = multiplier number (`0` = max) or `"max"` / `"10x"`;
/// - `day`: value = `"YYYY-MM-DD"`, one of `/api/replay/state`'s `days`. Rebuilds like a seek on
///   that day, at the configured `REPLAY_START` time of day.
pub fn parse_control(action: &str, value: Option<&Value>) -> Result<Command, String> {
    Ok(match action {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "step" => Command::Step,
        "stepInterval" => {
            let tf = match value {
                None | Some(Value::Null) => Timeframe::M1,
                Some(Value::String(s)) => s.parse()?,
                Some(other) => {
                    return Err(format!(
                        "stepInterval value must be a timeframe label, got {other}"
                    ));
                }
            };
            Command::StepInterval(tf.nanos())
        }
        "seek" => {
            let t = match value {
                Some(Value::Number(n)) => n
                    .as_i64()
                    .or_else(|| n.as_f64().map(|f| f as i64))
                    .map(UnixNanos::from_millis)
                    .ok_or("seek value must be epoch milliseconds")?,
                Some(Value::String(s)) => chrono::DateTime::parse_from_rfc3339(s)
                    .ok()
                    .and_then(|d| d.timestamp_nanos_opt())
                    .map(UnixNanos)
                    .ok_or_else(|| format!("invalid seek time {s:?}"))?,
                _ => return Err("seek needs a value (epoch ms or RFC 3339)".into()),
            };
            Command::Seek(t)
        }
        "speed" => Command::Speed(match value {
            Some(Value::Number(n)) => Speed::from_wire(n.as_f64().unwrap_or(f64::NAN))?,
            Some(Value::String(s)) => Speed::parse(s)?,
            _ => return Err("speed needs a value (multiplier, 0 = max)".into()),
        }),
        "day" => match value {
            Some(Value::String(s)) => Command::Day(
                NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                    .map_err(|_| format!("day value must be YYYY-MM-DD, got {s:?}"))?,
            ),
            _ => return Err("day needs a value (\"YYYY-MM-DD\")".into()),
        },
        other => return Err(format!("unknown replay action {other:?}")),
    })
}

/// The time the stream reader read the event (`receive_ts`), if stamped.
fn receive_ts(e: &MarketEvent) -> Option<UnixNanos> {
    match e {
        MarketEvent::Trade(t) => t.receive_ts,
        MarketEvent::Quote(q) => q.receive_ts,
        MarketEvent::Correction(c) => c.receive_ts,
        MarketEvent::Cancel(c) => c.receive_ts,
        MarketEvent::Status(s) => s.receive_ts,
    }
}

/// A halt or resumption as the alerts' input, or `None` for any other status (or one with no
/// symbol). Both the ordered ingest and the status lane build it here, so the two copies of one
/// status are equal and the halt tracker can tell the second for a duplicate.
pub(crate) fn status_input(s: &market_events::Status) -> Option<crate::alerts::eval::Input> {
    if !matches!(
        s.kind,
        market_events::StatusKind::Halt | market_events::StatusKind::Resume
    ) {
        return None;
    }
    let symbol = s.symbol.as_ref()?;
    let reason = if !s.reason.trim().is_empty() {
        s.reason.clone()
    } else if s.code.trim() == "P" {
        // Nasdaq's status code for a volatility pause; as a *reason*, `P` is NYSE's news pending.
        "LUDP".to_owned()
    } else {
        s.code.clone()
    };
    Some(crate::alerts::eval::Input::Status {
        symbol: symbol.clone(),
        halted: s.kind == market_events::StatusKind::Halt,
        ts: s.event_ts.millis(),
        session: market_events::classify(s.event_ts).map(|x| (x.date, x.kind)),
        reason,
    })
}

#[cfg(test)]
mod status_input_tests {
    use super::status_input;
    use crate::alerts::eval::Input;
    use crate::alerts::halts::reason_label;
    use market_events::{Source, Status, StatusKind, Tape, UnixNanos};

    fn label(code: &str, reason: &str, tape: Tape) -> String {
        let s = Status {
            symbol: Some("ABCD".into()),
            event_ts: UnixNanos::from_millis(1_766_000_000_000),
            receive_ts: None,
            source: Source::AlpacaSip,
            kind: StatusKind::Halt,
            code: code.into(),
            reason: reason.into(),
            tape,
        };
        let Some(Input::Status { reason, .. }) = status_input(&s) else {
            panic!("not a halt")
        };
        reason_label(&reason)
    }

    /// `P` is news pending as NYSE's reason, and a volatility pause as Nasdaq's status code.
    #[test]
    fn p_is_read_by_the_field_it_came_in() {
        assert_eq!(label("2", "P", Tape::A), "News pending");
        assert_eq!(label("2", "M", Tape::A), "LULD pause");
        assert_eq!(label("P", "", Tape::C), "LULD pause");
        assert_eq!(label("H", "LUDP", Tape::C), "LULD pause");
        assert_eq!(label("H", "", Tape::C), "Trading halt");
    }
}

/// The status lane (`market_providers::alpaca_stream::client`, "Status lane"): each halt and
/// resumption copied straight to the alerts' halt notices the moment the reader read it, so a
/// halt never waits behind the ordered ingest's backlog (2026-11-27: DCX's halt waited 35 s
/// behind the open's prints). The market itself (board, charts, the halted flag) still applies
/// the ordered copy in its place; the halt tracker takes the second sighting as a duplicate.
async fn status_lane(mut rx: mpsc::Receiver<MarketEvent>, market: Market) {
    while let Some(e) = rx.recv().await {
        if let MarketEvent::Status(s) = &e
            && let Some(i) = status_input(s)
        {
            market.offer_status_first(i);
        }
    }
}

async fn ingest(mut items: mpsc::Receiver<FeedItem>, market: Market, sim: Option<Sim>) {
    if market.asleep() {
        market.0.woken.notified().await;
    }
    while let Some(item) = items.recv().await {
        if let Some(s) = &sim {
            s.ingest(&item);
        }
        market.apply(item);
    }
    tracing::warn!("market data provider stream ended");
    let mut st = market.0.status.lock().expect("status lock");
    if st.state == "running" {
        *st = ProviderStatus {
            state: "stopped",
            detail: None,
        };
    }
}

#[cfg(test)]
#[path = "market_latency_tests.rs"]
mod latency_tests;

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod lanes_tests;

#[cfg(test)]
#[path = "market_relay_replay.rs"]
mod relay_replay;

// Not test-only: `tests/ingest_bench.rs` runs it under the production allocator (mimalloc), which
// a lib unit test cannot set. Manual; does nothing unless its BENCH_* variables are set.
#[doc(hidden)]
#[path = "market_ingest_bench.rs"]
pub mod ingest_bench;

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot's schedule reaches the market clock's trading date even when the symbol has no
    /// candles that day: the empty chart before a first print on an early close (2026-11-27,
    /// regular to 13:00), and history from Thursday seen on Monday. One that already reaches the
    /// date (or past it: Saturday, with Monday listed) is left as the engine built it.
    #[test]
    fn the_snapshot_schedule_reaches_the_market_clocks_date() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        let at = |day: &str, h| market_events::session::et(d(day), h, 0, 0, 0).unwrap();
        let ids = |v: &[chart_engine::wire::SessionInfo]| -> Vec<String> {
            v.iter().map(|s| s.id.clone()).collect()
        };

        let empty = schedule_through(Vec::new(), at("2026-11-27", 8));
        let regular = empty
            .iter()
            .find(|s| s.id == "2026-11-27/regular")
            .expect("the early close's regular session");
        assert_eq!(regular.end_ns, at("2026-11-27", 13).0);
        assert!(ids(&empty).contains(&"2026-11-30/regular".to_string()));

        let thursday = chart_engine::session_schedule([d("2026-10-29")].into_iter(), None);
        let monday = schedule_through(thursday, at("2026-11-02", 10));
        assert!(ids(&monday).contains(&"2026-11-02/regular".to_string()));
        assert!(ids(&monday).contains(&"2026-10-29/regular".to_string()));

        let friday = chart_engine::session_schedule([d("2026-10-30")].into_iter(), None);
        let saturday = schedule_through(friday.clone(), at("2026-10-31", 12));
        assert_eq!(ids(&saturday), ids(&friday));
        // 21:00 on Friday is no session; its trading date is Friday itself: still covered.
        assert_eq!(
            ids(&schedule_through(friday.clone(), at("2026-10-30", 21))),
            ids(&friday)
        );
    }

    /// Manual synthetic pressure portion of the real Core critical section; no feed or sockets.
    /// Excludes lock acquisition and every other ingest consumer, and is not production latency.
    #[test]
    #[ignore = "manual Core-lock pressure measurement; run with --ignored --nocapture"]
    fn pressure_cost_under_market_core_lock() {
        use std::time::Instant;

        const COUNT: usize = 100_000;
        const SEC: i64 = 1_000_000_000;
        let day = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
        let start = market_events::session::et(day, 10, 0, 0, 0).unwrap().0;
        for late in [false, true] {
            let market = Market::idle(ClockMode::Live, "synthetic Core pressure bench", None);
            let trades: Vec<_> = (0..COUNT)
                .map(|i| {
                    let now = start + i as i64 * SEC / 1_000;
                    let exec = if late && i > 5_000 && i % 20 == 0 {
                        now - 5 * SEC
                    } else {
                        now
                    };
                    market_events::Trade::new(
                        "COST",
                        UnixNanos(exec),
                        market_events::Price::from_micros(1_000_000 + i as i64 % 100),
                        100,
                        i as u64,
                    )
                })
                .collect();
            let mut ns = Vec::with_capacity(COUNT);
            for trade in &trades {
                let mut core = market.0.core.lock().unwrap();
                let held = Instant::now();
                core.pressure.apply_trade(
                    trade,
                    Counted {
                        ohlc: true,
                        volume: true,
                    },
                );
                let elapsed = held.elapsed().as_nanos();
                drop(core);
                ns.push(elapsed);
            }
            ns.sort_unstable();
            println!(
                "actual_core_pressure_only late={late} n={} mean_ns={} p50_ns={} p95_ns={} p99_ns={} max_ns={} profile=debug synthetic=true lock_acquisition_excluded=true other_ingest_excluded=true",
                ns.len(),
                ns.iter().sum::<u128>() / ns.len() as u128,
                ns[ns.len() / 2],
                ns[ns.len() * 95 / 100],
                ns[ns.len() * 99 / 100],
                ns.last().unwrap(),
            );
        }
    }

    #[test]
    fn no_archive_explicitly_completes_the_running_facts_request() {
        let market = Market::idle(ClockMode::Live, "test", None);
        market.set_rocket_watch(true, crate::rocket::Policy::default());
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let at = market_events::session::et(day, 10, 0, 0, 0).unwrap().0;
        market.0.core.lock().unwrap().rocket.tick(at, |_| None);
        assert_eq!(market.runner_readiness()["running_facts_ready"], false);
        assert!(market.0.running_archive.get().is_none());
        market.load_running_facts(day);
        assert_eq!(market.runner_readiness()["running_facts_ready"], true);
    }

    /// A real held-tail overflow cannot turn the chart/scanner into a repeated full-day
    /// rebuild. Partial coverage ends the hold; only Runners remains guarded for this date.
    #[test]
    fn overflow_adoption_releases_live_engine_and_scanner_but_keeps_runners_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let at = |h, m, s| market_events::session::et(day, h, m, s, 0).unwrap();
        let archive = Archive::new(market_archive::ArchiveConfig {
            root: tmp.path().to_path_buf(),
            retention_days: 0,
            min_free_bytes: 0,
        });
        let mut writer =
            market_archive::LiveWriter::open(&archive, day, 0, "overflow-regression").unwrap();
        writer
            .append(&MarketEvent::Trade(market_events::Trade::new(
                "HOT",
                at(9, 59, 1),
                Price::from_cents(200),
                100,
                1,
            )))
            .unwrap();
        writer.finish().unwrap();
        let market = Market::idle(ClockMode::Live, "test", None);
        market.set_rocket_watch(
            true,
            crate::rocket::Policy {
                fast: false,
                ..Default::default()
            },
        );
        market.set_stock_context(true);
        market.init_history(archive, None, at(10, 1, 0), false, false);
        for i in 0..=crate::history::HELD_MAX {
            let t = UnixNanos(at(10, 0, 1).0 + i as i64 * 10_000);
            market.apply(FeedItem::Event(MarketEvent::Trade(
                market_events::Trade::new("HOT", t, Price::from_cents(200), 100, i as u64 + 2),
            )));
        }
        assert_eq!(market.state_json()["history"]["pending"], 1);
        assert!(market.load_history("HOT").is_some());
        assert_eq!(
            market.state_json()["history"]["pending"],
            0,
            "overflow is a completed partial adoption, not a deferred load"
        );
        assert!(
            market.load_history("HOT").is_none(),
            "the loader cannot repeatedly rebuild a completed adoption"
        );
        market.apply(FeedItem::Advance(at(10, 1, 0)));
        let (engine_before, scanner_before) = {
            let core = market.0.core.lock().unwrap();
            assert!(!core.unloaded.contains_key("HOT"));
            let d = core.context.as_ref().unwrap().decision("HOT").unwrap();
            assert_eq!(d.volume.coverage, stock_context::Coverage::Partial);
            assert_eq!(d.volume.coverage_reason, Some("held_tail_overflow"));
            assert!(d.pillars.iter().all(|p| p.reason != "history_pending"));
            (
                core.engine
                    .snapshot("HOT", Timeframe::M1, None)
                    .unwrap()
                    .candles
                    .iter()
                    .map(|c| c.v)
                    .sum::<u64>(),
                d.volume.shares,
            )
        };
        market.apply(FeedItem::Event(MarketEvent::Trade(
            market_events::Trade::new("HOT", at(10, 1, 1), Price::from_cents(250), 777, 100_000),
        )));
        market.apply(FeedItem::Advance(at(10, 1, 30)));
        let mut core = market.0.core.lock().unwrap();
        let engine_after = core
            .engine
            .snapshot("HOT", Timeframe::M1, None)
            .unwrap()
            .candles
            .iter()
            .map(|c| c.v)
            .sum::<u64>();
        assert_eq!(
            engine_after,
            engine_before + 777,
            "the following print reaches the chart immediately"
        );
        let d = core.context.as_ref().unwrap().decision("HOT").unwrap();
        assert_eq!(
            d.volume.shares,
            scanner_before + 777,
            "the scanner resumes its normal live path"
        );
        assert!(d.pillars.iter().all(|p| p.reason != "history_pending"));
        core.rocket.tick(at(10, 1, 31).0, |_| None);
        assert_eq!(core.rocket.readiness()["unrestored"], 0);
        assert_eq!(core.rocket.readiness()["unavailable"], 1);
        assert_eq!(core.rocket.readiness()["withheld"], 1);
        assert!(core.rocket.alerts().is_empty() && core.rocket.take_notices().is_empty());
    }

    #[test]
    fn an_exchange_test_issue_never_enters_the_market() {
        let market = Market::idle(ClockMode::Live, "test", None);
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let ts = market_events::session::et(day, 10, 0, 0, 0).unwrap();
        for s in ["ZVZZT", "MSAI"] {
            market.apply(FeedItem::Event(MarketEvent::Trade(
                market_events::Trade::new(s, ts, Price::from_cents(200), 1000, 1),
            )));
        }
        assert_eq!(market.symbols(), ["MSAI"]);
    }

    /// Real Market ingest must apply pressure's official status before syncing Runners.
    #[test]
    fn ingest_halt_and_resume_gate_the_next_runner_admission() {
        struct Fixed;
        impl crate::rocket::RocketScorer for Fixed {
            fn id(&self) -> &str {
                "test"
            }
            fn version(&self) -> &str {
                "t1"
            }
            fn score(&self, _: &crate::rocket::Features) -> Option<f64> {
                Some(1.0)
            }
        }
        let market = Market::idle(ClockMode::Live, "test", None);
        let policy = crate::rocket::Policy {
            threshold: Some(crate::rocket::Threshold::Fixed(0.5)),
            fast: false,
            ..Default::default()
        };
        market.set_rocket_watch(true, policy.clone());
        market.0.core.lock().unwrap().rocket =
            crate::rocket::RocketBoard::new(true, Arc::new(Fixed), policy);
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let at = |m, s| market_events::session::et(day, 10, m, s, 0).unwrap();
        let trade = |ts| {
            MarketEvent::Trade(market_events::Trade::new(
                "STOP",
                ts,
                Price::from_cents(200),
                1000,
                1,
            ))
        };
        let status = |ts, kind| {
            MarketEvent::Status(market_events::Status {
                symbol: Some("STOP".into()),
                event_ts: ts,
                receive_ts: None,
                source: market_events::Source::Fixture,
                kind,
                code: if kind == market_events::StatusKind::Halt {
                    "H"
                } else {
                    "T"
                }
                .into(),
                reason: "LUDP".into(),
                tape: market_events::Tape::C,
            })
        };
        market.apply(FeedItem::Event(trade(at(0, 1))));
        market.apply(FeedItem::Event(status(
            at(0, 7),
            market_events::StatusKind::Halt,
        )));
        {
            let mut core = market.0.core.lock().unwrap();
            assert!(core.pressure.halt_state("STOP").0);
            core.rocket.tick(at(0, 16).0, |_| None);
            assert!(core.rocket.alerts().is_empty());
        }
        market.apply(FeedItem::Event(status(
            at(0, 22),
            market_events::StatusKind::Resume,
        )));
        market.apply(FeedItem::Event(trade(at(0, 23))));
        {
            let mut core = market.0.core.lock().unwrap();
            assert_eq!(core.pressure.halt_state("STOP"), (false, Some(at(0, 22).0)));
            core.rocket.tick(at(0, 31).0, |_| None);
            assert!(
                core.rocket.alerts().is_empty(),
                "bar containing resume is withheld"
            );
        }
        market.apply(FeedItem::Event(trade(at(0, 31))));
        let mut core = market.0.core.lock().unwrap();
        core.rocket.tick(at(0, 46).0, |_| None);
        assert_eq!(core.rocket.alerts().len(), 1);
        assert_eq!(
            core.rocket.take_notices()[0].kind,
            crate::rocket::NoticeKind::New
        );
    }

    /// `memory_report` (the `MEM_STATS_SECS` line) counts what a print creates on each board, and
    /// a fast-move tape costs its fixed ring, not something that grows with the prints.
    #[test]
    fn memory_report_counts_per_symbol_state() {
        let market = Market::idle(ClockMode::Live, "test", None);
        market.set_rocket_watch(true, crate::rocket::Policy::default());
        let r = market.memory_report();
        assert_eq!(r["engine_symbols"], 0);
        assert_eq!(r["rocket"]["fast_tapes"], 0);
        assert_eq!(r["zones"]["symbols"], 0);
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let mut seq = 0;
        for s in 0..120 {
            let ts = market_events::session::et(day, 10, 0, 0, 0).unwrap().0 + s * 1_000_000_000;
            for sym in ["AAA", "BBB"] {
                seq += 1;
                market.apply(FeedItem::Event(MarketEvent::Trade(
                    market_events::Trade::new(sym, UnixNanos(ts), Price::from_cents(200), 100, seq),
                )));
            }
        }
        let r = market.memory_report();
        assert_eq!(r["engine_symbols"], 2);
        assert_eq!(r["rocket"]["fast_tapes"], 2);
        assert_eq!(r["zones"]["symbols"], 2);
        let fast = r["rocket"]["fast_bytes"].as_u64().unwrap();
        assert!(
            fast < 2 * 16_384,
            "two fast tapes hold {fast} B after 120 s of prints"
        );
    }

    /// The Runners board's notices reach the phone push from the LIVE market only, after the
    /// lock, without waiting: a replay's are taken and become practice frames (never the sink),
    /// and a full sink costs the notice, never the board.
    #[test]
    fn runners_notices_leave_the_live_market_only() {
        let notice = |s: &str| crate::rocket::Notice {
            spread_bp: None,
            no_quote: false,
            kind: crate::rocket::NoticeKind::New,
            alert_id: format!("x-{s}"),
            symbol: s.into(),
            at_ns: 0,
            price: 1.0,
            from_flag_pct: Some(0.0),
            reasons: vec![],
            since_start_min: None,
            exec_ns: None,
            detail: None,
        };
        for mode in [ClockMode::Live, ClockMode::Replay] {
            let market = Market::idle(mode, "test", None);
            market.set_rocket_watch(true, crate::rocket::Policy::default());
            *market.0.clock.lock().expect("clock lock") = Some(ClockState {
                mode,
                now: UnixNanos(1_792_670_400_000_000_000),
                speed: market_providers::Speed::Times(1),
                playing: true,
                day: None,
                start: None,
                end: None,
                finished: false,
                events: 0,
            });
            let (sink, _inputs, mut notices) = crate::alerts::AlertSink::for_test();
            market.attach_alerts(sink.clone());
            {
                let mut core = market.0.core();
                for s in ["A", "B", "C"] {
                    core.rocket.inject_notice(notice(s));
                }
            }
            market.publish_rocket();
            let mut got = Vec::new();
            while let Ok(n) = notices.try_recv() {
                got.push(n.symbol);
            }
            if mode == ClockMode::Live {
                // The sink holds 2: the third is dropped and counted, the board carries on.
                assert_eq!(got, ["A", "B"]);
                assert_eq!(sink.runners_dropped(), 1);
            } else {
                assert!(got.is_empty(), "a replay never pushes: {got:?}");
                assert_eq!(sink.runners_dropped(), 0);
            }
            // Taken either way: nothing is left to leak into a later tick.
            market.publish_rocket();
            assert!(notices.try_recv().is_err());
        }
    }

    /// A replay's notices, whatever detector offered them, become `practice.notice` frames on
    /// the replay market's own channel and never reach the alert sink (phone push, ntfy, desk
    /// frames, the notices ledger and the Insights log all hang off it). The live market's never
    /// become practice frames. A seek's rebuild offers none at all.
    #[test]
    fn replay_notices_are_practice_frames_and_never_reach_the_alert_sink() {
        let notice = |s: &str| crate::rocket::Notice::test(crate::rocket::NoticeKind::New, s);
        let kinds = [
            crate::rocket::NoticeKind::New,
            crate::rocket::NoticeKind::Breakout,
            crate::rocket::NoticeKind::Burst,
            crate::rocket::NoticeKind::Running,
            crate::rocket::NoticeKind::Run,
            crate::rocket::NoticeKind::Fast,
        ];
        for mode in [ClockMode::Live, ClockMode::Replay] {
            let market = Market::idle(mode, "test", None);
            market.set_rocket_watch(true, crate::rocket::Policy::default());
            market.bench_set_clock(UnixNanos(1_792_670_400_000_000_000));
            let (sink, _inputs, mut offered) = crate::alerts::AlertSink::for_test();
            market.attach_alerts(sink.clone());
            let mut rx = market.subscribe();
            let sent: Vec<_> = kinds
                .iter()
                .map(|k| crate::rocket::Notice::test(*k, "PRAC"))
                .collect();
            market.offer_notices(sent);
            let mut practice = Vec::new();
            while let Ok(o) = rx.try_recv() {
                if let OutKind::Practice(f) = &o.kind {
                    practice.push(serde_json::from_str::<Value>(f).unwrap());
                }
            }
            let mut pushed = 0;
            while offered.try_recv().is_ok() {
                pushed += 1;
            }
            if mode == ClockMode::Live {
                assert!(practice.is_empty(), "live never sends practice frames");
                assert!(pushed > 0, "live notices still reach the sink");
            } else {
                assert_eq!(pushed, 0, "a replay never offers to the sink");
                assert_eq!(sink.runners_dropped(), 0);
                assert_eq!(practice.len(), kinds.len());
                for f in &practice {
                    assert_eq!(f["type"], "practice.notice");
                    assert_eq!(f["practice"], true);
                }
                // Mid-seek: the re-read's decisions are the past, so nothing is offered.
                market.0.core().rebuilding = true;
                market.offer_notices(vec![notice("LATE")]);
                assert!(rx.try_recv().is_err(), "a rebuild sends no practice frame");
                assert!(offered.try_recv().is_err());
            }
        }
    }

    /// ec-1 on both markets: a practice frame on the replay, the alerts task live, silent on a
    /// stock that just rang, and still there after a seek rebuilds the board.
    #[test]
    fn early_climb_reaches_both_markets_and_survives_a_seek() {
        use crate::rocket::{Notice, NoticeKind};
        for mode in [ClockMode::Live, ClockMode::Replay] {
            let market = Market::idle(mode, "test", None);
            market.set_rocket_watch(true, crate::rocket::Policy::default());
            market.enable_early_climb(None);
            assert!(market.0.core().rocket.early_climb_on());
            assert!(market.new_rocket_board().early_climb_on());
            market.bench_set_clock(UnixNanos(1_792_670_400_000_000_000));
            let (sink, _inputs, mut offered) = crate::alerts::AlertSink::for_test();
            market.attach_alerts(sink);
            let mut rx = market.subscribe();
            market.offer_notices(vec![
                Notice::test(NoticeKind::EarlyClimb, "CLMB"),
                Notice::test(NoticeKind::New, "RANG"),
                Notice::test(NoticeKind::EarlyClimb, "RANG"),
            ]);
            let mut practice = Vec::new();
            while let Ok(o) = rx.try_recv() {
                if let OutKind::Practice(f) = &o.kind {
                    practice.push(serde_json::from_str::<Value>(f).unwrap());
                }
            }
            let mut pushed = 0;
            while offered.try_recv().is_ok() {
                pushed += 1;
            }
            // RANG's own alert and CLMB's climb; RANG's climb adds nothing.
            let want = if mode == ClockMode::Live {
                (2, 0)
            } else {
                (0, 2)
            };
            assert_eq!((pushed, practice.len()), want, "{mode:?}");
            if let Some(f) = practice.last() {
                assert_eq!(f["kind"], "v2.early", "{f}");
                assert_eq!(f["symbol"], "CLMB");
            }
        }
    }

    /// Practice holds a fund's setup alerts exactly as the live path does (`fund_held`): the
    /// company's same alert and the fund's burst still come through.
    #[test]
    fn practice_drops_a_funds_setup_alerts_like_live() {
        use crate::rocket::{Notice, NoticeKind};
        let market = Market::idle(ClockMode::Replay, "test", None);
        market.bench_set_clock(UnixNanos(1_792_670_400_000_000_000));
        market.set_assets_for_test(&[
            ("NBIL", "GraniteShares 2x Long NBIS Daily ETF"),
            ("MSAI", "MultiSensor AI Holdings, Inc. Common Stock"),
        ]);
        let mut rx = market.subscribe();
        market.offer_notices(vec![
            Notice::test(NoticeKind::SignalsTrigger, "NBIL"),
            Notice::test(NoticeKind::SignalsTrigger, "MSAI"),
            Notice::test(NoticeKind::Burst, "NBIL"),
        ]);
        let mut got = Vec::new();
        while let Ok(o) = rx.try_recv() {
            if let OutKind::Practice(f) = &o.kind {
                let v: Value = serde_json::from_str(f).unwrap();
                got.push((v["symbol"].clone(), v["kind"].clone()));
            }
        }
        assert_eq!(
            got,
            [
                (json!("MSAI"), json!("signals.trigger")),
                (json!("NBIL"), json!("runners.burst")),
            ]
        );
    }

    /// A big practice order fills over many prints: its progress is broadcast a few times a second,
    /// its end at once with one `paper.fill`, and the last part is never left unsent.
    #[test]
    fn a_big_practice_order_does_not_flood_the_clients() {
        let market = Market::idle(ClockMode::Replay, "test", None);
        let place = |v: Value| {
            let cmd: PlaceCommand = serde_json::from_value(v).unwrap();
            let mut paper = market.0.paper.lock().unwrap();
            paper.place(cmd.into_new_order(), 0, |_| true)
        };
        place(json!({"symbol":"AAA","side":"buy","orderType":"market","qty":10_000}));
        let mut rx = market.subscribe();
        let frames = |rx: &mut broadcast::Receiver<Arc<Outbound>>| {
            let mut got = Vec::new();
            while let Ok(o) = rx.try_recv() {
                if let OutKind::Paper(f) = &o.kind {
                    got.push(serde_json::from_str::<Value>(f).unwrap());
                }
            }
            got
        };
        let p = Price::from_cents(300);
        for i in 0..50 {
            market.paper_print("AAA", p, 100, i);
        }
        assert!(
            frames(&mut rx).len() <= 1,
            "50 part fills, at most one state"
        );
        std::thread::sleep(PAPER_PROGRESS);
        market.paper_print("ZZZ", p, 100, 60);
        let got = frames(&mut rx);
        assert_eq!(got.len(), 1, "another stock's print sends the waiting part");
        assert_eq!(got[0]["orders"][0]["filledQty"], 5_000);
        market.paper_print("AAA", p, 9_000, 70);
        let got = frames(&mut rx);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["orders"][0]["status"], "filled");
        assert_eq!(
            (&got[1]["type"], &got[1]["qty"]),
            (&json!("paper.fill"), &json!(10_000))
        );
    }

    /// The refusal a client toasts: there with the rejected order, and still fresh in the next
    /// state, so a fill a moment later does not take it away.
    #[test]
    fn an_order_beyond_the_cash_is_refused_or_stopped_with_a_reason() {
        let market = Market::idle(ClockMode::Replay, "test", None);
        let place = |b: &mut Broker, qty: i64| {
            let cmd = json!({"symbol":"AAA","side":"buy","orderType":"market","qty":qty});
            let cmd: PlaceCommand = serde_json::from_value(cmd).unwrap();
            b.place(cmd.into_new_order(), 0, |_| true)
        };
        let id = place(&mut market.0.paper.lock().unwrap(), 50_000);
        market.paper_print("AAA", Price::from_cents(1_230), 60_000, 1);
        let v: Value = serde_json::from_str(&market.paper_state_frame()).unwrap();
        assert_eq!(v["orders"][0]["status"], "cancelled");
        assert_eq!(
            v["notice"]["text"],
            "Order stopped: not enough cash in the practice account"
        );
        assert_eq!(v["notice"]["orderId"], id.as_str());
    }

    #[test]
    fn a_refused_practice_order_says_why() {
        let market = Market::idle(ClockMode::Replay, "test", None);
        let cmd = json!({"symbol":"NOPE","side":"buy","orderType":"market","qty":1});
        let id = market.paper_place(serde_json::from_value(cmd).unwrap());
        for _ in 0..2 {
            let v: Value = serde_json::from_str(&market.paper_state_frame()).unwrap();
            assert_eq!(v["notice"]["text"], "Order refused: unknown symbol");
            assert_eq!(v["notice"]["orderId"], id.as_str());
            assert_eq!(v["notice"]["fresh"], true);
            assert_eq!(v["account"]["buyingPower"], 100_000.0);
        }
    }

    /// A print that arrives late, or a history load finishing behind the live tail, does not move
    /// a stock back into (or out of) the price band.
    #[test]
    fn an_older_print_does_not_replace_the_last_price() {
        let mut last = HashMap::new();
        let mut note = |cents, at| {
            note_last_price(&mut last, "AAA", Price::from_cents(cents), UnixNanos(at));
            last["AAA"].price
        };
        assert_eq!(note(2_600, 1_000), Price::from_cents(2_600));
        assert_eq!(note(2_400, 999), Price::from_cents(2_600), "late: ignored");
        assert_eq!(
            note(2_450, 1_000),
            Price::from_cents(2_450),
            "a tie: last in wins"
        );
        assert_eq!(note(2_390, 1_001), Price::from_cents(2_390));
    }

    /// Buying bursts run on both markets (practice parity, owner 2026-11-23): the replay's are
    /// practice notices. A replay builds a new Runners board on every seek and day switch, and
    /// the detector must survive it. `BURST_ALERTS=0` keeps it off.
    #[test]
    fn burst_detector_runs_on_both_markets_and_survives_a_replay_seek() {
        let market = Market::idle(ClockMode::Replay, "test", None);
        market.set_rocket_watch(true, crate::rocket::Policy::default());
        market.enable_burst(crate::rocket::burst::BurstPolicy::default(), None);
        assert!(market.0.core().rocket.burst().is_some());
        let clock = ClockState {
            mode: ClockMode::Replay,
            now: UnixNanos(1_792_670_400_000_000_000),
            speed: market_providers::Speed::Times(1),
            playing: false,
            day: None,
            start: None,
            end: None,
            finished: false,
            events: 0,
        };
        market.apply(FeedItem::Reset(clock));
        assert!(
            market.0.core().rocket.burst().is_some(),
            "a seek's new board keeps the burst detector"
        );
    }

    #[test]
    fn burst_detector_follows_its_policy() {
        use crate::rocket::burst::BurstPolicy;
        for (mode, policy, on) in [
            (ClockMode::Live, BurstPolicy::default(), true),
            (ClockMode::Replay, BurstPolicy::default(), true),
            (
                ClockMode::Replay,
                BurstPolicy {
                    enabled: false,
                    ..BurstPolicy::default()
                },
                false,
            ),
            (
                ClockMode::Live,
                BurstPolicy {
                    enabled: false,
                    ..BurstPolicy::default()
                },
                false,
            ),
        ] {
            let market = Market::idle(mode, "test", None);
            market.set_rocket_watch(true, crate::rocket::Policy::default());
            market.enable_burst(policy, None);
            let core = market.0.core();
            assert_eq!(core.rocket.burst().is_some(), on, "{mode:?}");
        }
    }

    #[test]
    fn unavailable_live_detection_clock_samples_actual_admission_now() {
        let before = crate::observe::wall_now();
        let at = unavailable_detection_clock(&MarketConfig::default(), ClockMode::Live);
        let after = crate::observe::wall_now();
        assert!((before..=after).contains(&at.0));
    }

    /// The drain's stage clock is read with the core lock already held.
    ///
    /// Codex's review of the first slice caught the opposite: the sample was taken before
    /// `core.lock()`, so the wait for the lock fell outside barrier-to-drain and the segment
    /// under-reported under contention. The clock closure here proves where the read happens —
    /// `Mutex::try_lock` from the thread that already holds the guard cannot succeed, so a
    /// re-hoisted sample fails this test with no contention to arrange.
    #[test]
    fn the_drain_stage_clock_is_read_under_the_core_lock() {
        let market = Market::idle(ClockMode::Replay, "test", None);
        market.set_stock_context(true);
        assert!(
            market.0.core().context.is_some(),
            "the default band is the pillar policy's band, so a board exists"
        );
        let mut reads = 0u32;
        let mut clock = || {
            reads += 1;
            assert!(
                market.0.core.try_lock().is_err(),
                "the stage time must be read under the core lock, not before it"
            );
            0
        };
        let took = market.drain_context_at(&mut clock);
        assert!(took.is_empty(), "an idle market published nothing yet");
        assert_eq!(reads, 1, "read once per drain, inside the critical section");

        // And with no board at all the clock is not read: nothing was drained to stamp.
        market.set_stock_context(false);
        let mut never = || panic!("no board, no stage time");
        assert!(market.drain_context_at(&mut never).is_empty());
    }

    /// A stalled shadow append holds neither the reporter nor the publisher — and the
    /// synchronous call they used to make would block on exactly the same stall.
    ///
    /// The capture folded and appended from the quotes publisher and from the reporter, so a slow
    /// append sat on a runtime worker and behind whoever asked for a figure. The write is gated
    /// here (a `cfg(test)` latch, with no production path to it) to show the difference rather
    /// than assert it.
    ///
    /// A record is deliberately queued **after** the first append has blocked. Without it a
    /// restored synchronous absorb inside the reporter would find an empty queue, write nothing
    /// and return promptly — and this test would pass over the very thing it is for.
    #[test]
    fn a_stalled_shadow_append_holds_neither_the_reporter_nor_the_publisher() {
        use crate::shadow::{Lifecycle, LifecycleKind, ShadowEvent, ShadowSink};
        use std::sync::mpsc;
        use std::time::Instant;

        let tmp = tempfile::tempdir().expect("tmp");
        let (log, epoch) = crate::shadow::reserve_segment(tmp.path());
        assert!(
            log.is_some(),
            "a segment was reserved, so a write really is attempted"
        );
        let sink = Arc::new(ShadowSink::new(
            crate::shadow::QUEUE_CAPACITY,
            log,
            "testbuild".into(),
            "testcode00000001".into(),
            epoch,
        ));
        sink.hold_writes(true);

        let market = Market::idle(ClockMode::Replay, "test", None);
        market
            .0
            .shadow
            .set(sink.clone())
            .map_err(|_| "already set")
            .expect("a fresh market");
        market.set_stock_context(true);

        let date = chrono::NaiveDate::from_ymd_opt(2026, 10, 16).expect("valid");
        let event = |cutoff: i64| ShadowEvent {
            run_id: "replay".into(),
            source: "replay".into(),
            fidelity: "SyntheticFixture".into(),
            policy: "pillars-v2@fixture".into(),
            trading_date: date,
            symbol: "ABCD".into(),
            cutoff,
            candidate: true,
            strict: false,
            four_decided: true,
            rvol_decided: true,
            rvol_value: None,
            rvol_same_time_milli: None,
            rvol_recent_milli: None,
        };
        sink.capture_lifecycle(Lifecycle {
            run_id: "replay".into(),
            source: "replay".into(),
            fidelity: "SyntheticFixture".into(),
            kind: LifecycleKind::Start,
            at: 1,
        });
        sink.capture(event(2));

        // The synchronous call the publisher used to make: it blocks inside the gated append.
        let blocked = {
            let s = sink.clone();
            std::thread::spawn(move || s.absorb())
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !blocked.is_finished(),
            "a synchronous absorb waits for the append, which is why the publisher must not \
             make one"
        );

        // One more record, queued while the write is stuck. A reporter that folded would now
        // have something to write, and would block.
        sink.capture(event(3));

        // The reporter and the publisher, on a thread, so a regression fails rather than hangs.
        let (done, waited) = mpsc::channel();
        let reporter = {
            let market = market.clone();
            std::thread::spawn(move || {
                let t = Instant::now();
                let r = market.shadow_report().expect("a capture");
                market.drain_context();
                market.publish_context();
                let _ = done.send(t.elapsed());
                r
            })
        };
        let quick = waited.recv_timeout(Duration::from_secs(2));
        // Released before any assertion that could fail, so nothing is left hanging either way.
        sink.hold_writes(false);
        let took = quick.expect(
            "the reporter and the publisher returned while the append was stalled; a \
             synchronous fold inside either of them would have waited for it",
        );
        assert!(
            took < Duration::from_millis(500),
            "and returned promptly: {took:?}"
        );
        let r = reporter.join().expect("the reporter thread");
        assert!(r.captured >= 3, "the records were handed off: {r:?}");

        // The write lands once released, and the figures catch up.
        let folded = blocked.join().expect("the absorb finishes once released");
        assert!(
            folded >= 2,
            "it folded what was queued when it ran: {folded}"
        );
        sink.absorb();
        let r = sink.report();
        assert_eq!(r.persisted, r.absorbed, "{r:?}");
        assert!(r.absorbed >= 3, "{r:?}");
    }

    /// Warmup requests are fair across ticks: a first batch that never resolves does not block
    /// the candidates behind it.
    ///
    /// Codex's review of the warmup slice caught the opposite. `missing_evidence` took the first
    /// `WARMUP_SCAN_MAX` candidates in the engine's stable symbol order and the requester only
    /// discarded the already-asked ones *afterwards*, so with no evidence ever arriving the
    /// alphabetically first 200 were re-selected on every tick and nothing after them was ever
    /// requested. This drives the production path — `Market::request_warmups` — over more
    /// candidates than the budget, with an unresolved first batch, across several ticks.
    #[test]
    fn warmup_requests_move_past_an_unresolved_first_batch() {
        use market_events::{Price, Trade, UnixNanos};
        let tmp = tempfile::tempdir().unwrap();
        let a = Archive::new(market_archive::ArchiveConfig {
            root: tmp.path().join("archive"),
            retention_days: 0,
            min_free_bytes: 0,
        });
        let day = NaiveDate::from_ymd_opt(2026, 10, 16).expect("valid");
        let market = Market::idle(ClockMode::Replay, "test", None);
        market.set_stock_context(true);
        // A zero period loads once, synchronously, and spawns nothing: safe outside a runtime.
        market.init_evidence(
            a.clone(),
            Price::from_cents(2500),
            std::time::Duration::ZERO,
        );
        market.load_evidence(Some(day));

        // 250 symbols trading in the band with no stored evidence of any kind, so every one of
        // them is a candidate and none of them can ever resolve here.
        let n = crate::evidence::WARMUP_SCAN_MAX + 50;
        let open = market_events::session::et(day, 9, 30, 0, 0)
            .expect("valid")
            .nanos();
        {
            let mut core = market.0.core();
            let cx = core.context.as_mut().expect("a board");
            let closes = market_archive::PrevCloses::default();
            let counted = crate::quotes::Counted {
                ohlc: true,
                volume: true,
            };
            for k in 0..n {
                let sym = format!("S{k:04}");
                for j in 0..3u64 {
                    let ts =
                        UnixNanos(open + (k as i64) * 1_000_000_000 + (j as i64) * 100_000_000);
                    let tr = Trade::new(&sym, ts, Price::from_cents(300), 10_000, j);
                    cx.apply_trade(&tr, counted, &closes);
                }
            }
            cx.advance(UnixNanos(open + (n as i64 + 60) * 1_000_000_000));
        }

        // Tick one: the budget's worth, and no more.
        market.request_warmups();
        let first = a.pending_warmups(day, 10_000).expect("inbox");
        assert_eq!(
            first.len(),
            crate::evidence::WARMUP_SCAN_MAX,
            "the first tick files its budget"
        );

        // Tick two, with nothing resolved: the symbols behind the first batch are asked for.
        market.request_warmups();
        let second = a.pending_warmups(day, 10_000).expect("inbox");
        assert_eq!(
            second.len(),
            n,
            "every candidate is asked for by the second tick"
        );
        let before: std::collections::BTreeSet<&str> =
            first.iter().map(|r| r.symbol.as_str()).collect();
        let added: Vec<&str> = second
            .iter()
            .map(|r| r.symbol.as_str())
            .filter(|s| !before.contains(s))
            .collect();
        assert_eq!(
            added.len(),
            50,
            "the tail, not the same batch again: {added:?}"
        );
        assert!(
            added.contains(&format!("S{:04}", n - 1).as_str()),
            "including the last one: {added:?}"
        );

        // Tick three: everything is known, so nothing new is filed and nothing is re-asked.
        market.request_warmups();
        assert_eq!(a.pending_warmups(day, 10_000).expect("inbox").len(), n);
        let w = market.warmup_stats();
        assert_eq!(w.filed, n as u64, "each symbol filed once: {w:?}");
        assert_eq!(w.full, 0, "the queue was never overrun: {w:?}");
        assert_eq!(w.flush_errors, 0, "{w:?}");
        assert_eq!(w.tracked, n, "one dedup entry per symbol, for one date");
    }

    /// The dedup state is per session date and rolls: a long-running market does not accumulate
    /// an entry per symbol and date for its lifetime.
    #[test]
    fn the_warmup_dedup_state_rolls_with_the_session_date() {
        use market_providers::warmup::{Enqueue, WarmupQueue};
        let q = WarmupQueue::new(1_000);
        let now = Utc::now();
        let d1 = NaiveDate::from_ymd_opt(2026, 10, 15).expect("valid");
        let d2 = NaiveDate::from_ymd_opt(2026, 10, 16).expect("valid");
        for k in 0..100 {
            q.request(&format!("S{k:03}"), d1, "test", now);
        }
        assert_eq!(q.tracked(), 100);
        assert_eq!(q.rolled(), 0);

        // The date rolls: the old day's dedup goes, and the same symbol is askable again.
        assert_eq!(q.request("S000", d2, "test", now), Enqueue::Queued);
        assert_eq!(q.tracked(), 1, "only the new date is tracked");
        assert_eq!(q.rolled(), 1, "and it says what it dropped");
        assert_eq!(q.request("S000", d2, "test", now), Enqueue::Known);
    }

    #[test]
    fn a_halt_watcher_card_on_the_wire() {
        use crate::pressure::{Risk, Score};
        let card = Card {
            symbol: Arc::from("AAA"),
            score: Score {
                pressure: 72,
                buy_share: 0.876,
                pace: 4.26,
            },
            risk: Risk {
                risk: 81,
                rise: 45,
                up: true,
                band: Price::from_cents(550),
                to_band: 0.012_345,
                moved: 0.02,
                secs_to_band: Some(18.5),
                half_width: 0.1,
            },
            halt: None,
        };
        let mut last = HashMap::new();
        note_last_price(&mut last, "AAA", Price::from_cents(543), UnixNanos(1));
        let w = PressureCardWire::new(&card, &QuoteBoard::new(), &last);
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            json!({
                "s": "AAA", "p": 5.43, "o": 5.43,
                "risk": 81, "side": "bull", "rise": 45, "riseSecs": 30,
                "band": 5.5, "toBand": 1.23, "toBandSecs": 19,
                "pressure": 72, "buyShare": 0.88, "pace": 4.3
            })
        );
        // Halted: the frozen projection is not a countdown, so it is left off.
        let halted = Card {
            halt: Some(crate::pressure::HaltInfo {
                start: 1,
                reason: "LUDP".into(),
                reopen_est: None,
                extended: None,
            }),
            ..card.clone()
        };
        let w = PressureCardWire::new(&halted, &QuoteBoard::new(), &last);
        assert_eq!(serde_json::to_value(&w).unwrap().get("toBandSecs"), None);
        // Not moving toward the band: none either.
        let away = Card {
            risk: Risk {
                secs_to_band: None,
                ..card.risk
            },
            ..card
        };
        let w = PressureCardWire::new(&away, &QuoteBoard::new(), &last);
        assert_eq!(serde_json::to_value(&w).unwrap().get("toBandSecs"), None);
    }

    #[test]
    fn control_parsing() {
        assert_eq!(parse_control("play", None), Ok(Command::Play));
        assert_eq!(
            parse_control("speed", Some(&json!(0))),
            Ok(Command::Speed(Speed::Max))
        );
        assert_eq!(
            parse_control("speed", Some(&json!("60x"))),
            Ok(Command::Speed(Speed::Times(60)))
        );
        assert_eq!(
            parse_control("stepInterval", Some(&json!("15s"))),
            Ok(Command::StepInterval(15_000_000_000))
        );
        assert_eq!(
            parse_control("seek", Some(&json!(1_792_072_800_000_i64))),
            Ok(Command::Seek(UnixNanos::from_millis(1_792_072_800_000)))
        );
        assert!(parse_control("speed", Some(&json!(1.5))).is_err());
        assert_eq!(
            parse_control("day", Some(&json!("2026-10-14"))),
            Ok(Command::Day(NaiveDate::from_ymd_opt(2026, 10, 14).unwrap()))
        );
        assert!(parse_control("day", Some(&json!("10/14/2026"))).is_err());
        assert!(parse_control("day", Some(&json!(20261014))).is_err());
        assert!(parse_control("day", None).is_err());
        assert!(parse_control("rewind", None).is_err());
    }
}

/// One line of the cue-transition log (`crate::oplog`): the engine's transition as it serializes
/// it, tagged `kind: "transition"`, `v: 1`.
pub(crate) fn transition_line(t: &stock_context::DetectionTransition) -> String {
    let mut v = serde_json::to_value(t).unwrap_or(serde_json::Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.insert("kind".into(), "transition".into());
        o.insert("v".into(), 1.into());
    }
    v.to_string()
}

#[cfg(test)]
mod symbols_tests {
    use super::*;

    fn frames(rx: &mut broadcast::Receiver<Arc<Outbound>>) -> Vec<(u64, Value)> {
        let mut out = Vec::new();
        while let Ok(o) = rx.try_recv() {
            if let OutKind::Symbols(f) = &o.kind {
                out.push((o.seq, serde_json::from_str(f).unwrap()));
            }
        }
        out
    }

    /// crate::symbols: nothing is walked or sent without a subscriber; a stock entering and
    /// leaving the band is one update each, numbered after the snapshot's `rev`.
    #[test]
    fn the_band_set_is_pushed_only_when_it_changes() {
        let market = Market::idle(ClockMode::Live, "test", None);
        let mut rx = market.subscribe();
        let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
        let at = |s| market_events::session::et(day, 10, 0, s, 0).unwrap();
        let trade = |sym: &str, s, cents| {
            FeedItem::Event(MarketEvent::Trade(market_events::Trade::new(
                sym,
                at(s),
                Price::from_cents(cents),
                100,
                s as u64,
            )))
        };
        market.apply(trade("AAA", 1, 200));
        market.publish_symbols(1);
        assert!(frames(&mut rx).is_empty(), "no subscriber, no work");

        let _guard = market.symbols_subscribe();
        let (rev, snap) = market.symbols_snapshot();
        let snap: Value = serde_json::from_str(&snap).unwrap();
        assert_eq!(snap["symbols"], json!(["AAA"]));
        assert_eq!(snap["mode"], "live");
        // Bringing the baseline up to date on subscribe may itself publish (rev <= the snapshot's).
        assert!(frames(&mut rx).iter().all(|(r, _)| *r <= rev));

        market.publish_symbols(2);
        assert!(frames(&mut rx).is_empty(), "unchanged: nothing sent");

        market.apply(trade("BBB", 2, 500));
        market.apply(trade("AAA", 3, 3000)); // $30: out of the default $0.10–$25 band
        market.publish_symbols(3);
        let got = frames(&mut rx);
        assert_eq!(got.len(), 1);
        let (seq, f) = &got[0];
        assert_eq!(*seq, rev + 1);
        assert_eq!(f["type"], "symbols.update");
        assert_eq!(f["rev"].as_u64(), Some(rev + 1));
        assert_eq!(f["added"], json!(["BBB"]));
        assert_eq!(f["removed"], json!(["AAA"]));
        assert_eq!(f["screened"], json!({"total": 2, "candidates": 1}));
        assert_eq!(market.symbols_json()["symbols"], json!(["BBB"]));
    }
}

#[cfg(test)]
mod transition_log_tests {
    use super::transition_line;
    use stock_context::{Certainty, DetectionTransition, Family, State};

    #[test]
    fn a_transition_line_is_the_engines_record_tagged_for_the_log() {
        let t = DetectionTransition {
            seq: 7,
            transition_id: "e1:t7".into(),
            episode_id: "e1".into(),
            symbol: "SRTM".into(),
            family: Family::MicroPullback,
            variant: "micro_pullback_mp5".into(),
            from: Some(State::PullbackForming),
            to: State::Armed,
            event: "armed",
            reason: "levels_fixed",
            certainty: Certainty::Provisional,
            observed_at: 1_793_017_427_000_000_000,
            bar_end: None,
            cutoff: None,
            trade: None,
            features: None,
            level: None,
            anchors: None,
            checks: Vec::new(),
            correction_of: None,
            warmup: false,
            default_visible: true,
            related_episode_ids: Vec::new(),
        };
        let v: serde_json::Value = serde_json::from_str(&transition_line(&t)).unwrap();
        assert_eq!(v["kind"], "transition");
        assert_eq!(v["v"], 1);
        assert_eq!(v["symbol"], "SRTM");
        assert_eq!(v["episode_id"], "e1");
        assert_eq!(v["observed_at"], 1_793_017_427_000_000_000_i64);
    }
}
