//! Chart context computed here and pushed: the **key levels and opening ranges** (`levels.v1`)
//! and the **automatic supply/demand zones** (`zones.v1`) the charts draw. The clients used to
//! work all three out from the candles they held (packages/chart-core `keyLevels`,
//! `openingRanges`, `autoZones`); now Rust computes them once per chart and the clients only
//! render (owner rule: heavy and realtime work runs in Rust and is pushed). Owned by the market
//! core next to the chart engine, under the same lock (`Core::chart_context`), like the indicator
//! registry (crate::indicators), whose demand and lease pattern it follows.
//!
//! # What is computed
//!
//! - **Levels** (chart_engine::levels: premarket high/low, high/low of day, the regular open, the
//!   previous close) are a property of the symbol, read off its 1-minute candles once per symbol.
//!   The previous close is the server's official one (the closes file, as `chart.snapshot`'s
//!   `prevClose`) when known, else the latest earlier regular close the engine still holds: the
//!   client's rule, decided here. The previous day's high comes from the archive's daily bars
//!   (crate::prev_highs), as the engine holds one trading date.
//! - **Opening ranges** belong to (symbol, timeframe): the first regular candle of THAT timeframe
//!   per trading day, `forming` while it is open, ending at the NYSE calendar's regular close
//!   (13:00 on an early close, which the clients only knew for the current session).
//! - **Zones** belong to a chart key (symbol, timeframe, rth): crate::auto_zones' rule (the TS
//!   rule ported bit for bit) over every retained candle of that timeframe, the forming one
//!   included as the client did, regular session only with rth. The Runners rows' demand-zone
//!   mark reads the same results for (symbol, 1m, extended hours) (crate::auto_zones::ZoneCache),
//!   so the mark and the chart a tap opens never disagree.
//!
//! # When
//!
//! - **Levels and ranges** on every engine increment of a watched symbol, but only recomputed
//!   when chart_engine's skip rules say the increment can move a value (a new extreme, a revision
//!   of the candle that set one, a new day, a removal): most trades cost a comparison. A frame
//!   goes out only when the frame's content changed.
//! - **Zones** at once when a bar finalizes, or an older bar is revised or removed; a change to
//!   the forming bar alone marks the key dirty, and it is recomputed at most once per
//!   [`ZONE_FORMING_EVERY`] (inline when the last computation is older, else by the 1 Hz
//!   broadcast tick's [`ContextRegistry::flush`]). The limit is wall time on purpose: it budgets
//!   CPU under the core lock, and a replay at 10x must not cost 10x. It decides nothing about the
//!   market, so it is not the market clock's business.
//! - **"Changed" means changed from the last BROADCAST**, which every holder of the key has. A
//!   slot's own snapshot (subscribe, layer on) is computed afresh and may be ahead of it: a
//!   forming-bar change still inside the throttle, or a state no increment announced (the closes
//!   file reloaded, old days pruned). It then leaves the broadcast baseline alone and marks the
//!   key due, and the 1 Hz flush sends the others the new state; the snapshot's slot, already
//!   current to that seq, skips it (crates/server/src/ws.rs `Sub::lvl_seq`). Resetting the
//!   baseline to the snapshot instead (the first version) left the other connections on the old
//!   zones until the next change. A resync clears it outright, every slot getting a fresh frame.
//!
//! # Frames (JSON, times in epoch ms like `CandleWire.t`, each with its exchange-ns twin `tNs` /
//! `endNs` beside it (`times.ns.v1`, chart_engine::wire module docs); absent values `null`)
//!
//! - `chart.levels {symbol, timeframe, day, pmHigh, pmLow, hod, lod, open, prevClose,
//!   prevHigh, openingRanges: [{day, t, tNs, end, endNs, high, low, forming}]}`: the whole state, replacing the
//!   client's. One per chart (symbol, timeframe), although the levels are the symbol's: the
//!   client keys everything by chart and routes by it, and a frame per symbol would need its own
//!   ordering across timeframes. Sent after a slot's `chart.snapshot`, on every resync, and
//!   broadcast when its content changes. `day` is null (and everything empty) for a symbol with
//!   no candle yet.
//!   In the **live** market (`levels.odds.v1`, crate::level_odds) the frame also carries `walls:
//!   [{kind: "hvn"|"poc", lo, hi}]` (today's volume walls, the key-levels research's definitions)
//!   and `odds` (the research's measured odds per line, a fixed table for the chart's timeframe).
//!   Walls are recomputed when a 1-minute bar of the symbol finalizes (the research's cadence: the
//!   walls in force at a bar's start are the profile through the previous bar), and on a slot's
//!   snapshot; a frame goes out only when they changed. The replay market's frames have neither.
//! - `chart.zones {symbol, timeframe, rth, zones: [{kind, lo, hi, t, tNs, tested}]}`: the whole set,
//!   nearest first per side then by `t` as autoZones gave them. Only to a slot that asked
//!   (`zones: true`, the Levels menu layer on); sent when it asks, on every resync, and broadcast
//!   when the set changes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chart_engine::indicators::Bar;
use chart_engine::levels::{KeyLevels, OpeningRange, ranges_may_change};
use chart_engine::wire::{CandleWire, ChartUpdate};
use chart_engine::{ChartEngine, Timeframe};
use chrono::NaiveDate;
use market_events::session::SessionId;
use serde::Serialize;

use crate::auto_zones::{AutoZone, ZoneKind, auto_zones};
use crate::indicators::ChartKey;
use crate::level_odds::{Wall, odds_json, walls as day_walls};
use crate::prev_highs::PrevHighs;

/// The `welcome.features` entry for `chart.levels`. A client asks (`levels: true` on
/// `chart.subscribe`) only when it sees it, so a new client on an old server computes its own.
pub const LEVELS_FEATURE: &str = "levels.v1";
/// The `welcome.features` entry for the snapshot's session schedule (`chart.snapshot.sessions`,
/// chart_engine::wire::ChartSnapshot::sessions): clients filter and shade sessions by it, early
/// closes included. The field is additive, so a client reads it whenever it is present; the flag
/// says this server sends it.
pub const SESSIONS_FEATURE: &str = "sessions.v1";
/// The `welcome.features` entry for `chart.zones` (`zones: true` on `chart.subscribe` /
/// `chart.indicators.set`).
pub const ZONES_FEATURE: &str = "zones.v1";

/// How often, at most, a change to the forming bar alone recomputes a chart's zones.
pub const ZONE_FORMING_EVERY: Duration = Duration::from_secs(1);

/// The timeframe the symbol's levels are read from. Any would give the same extremes (the same
/// trades); 1 minute holds a whole 04:00–20:00 day in the ring with the fewest buckets.
const LEVELS_TF: Timeframe = Timeframe::M1;

/// A chart's levels frame: (symbol, timeframe).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelsKey {
    pub symbol: String,
    pub timeframe: Timeframe,
}

/// What a slot (or the Runners mark) holds demand for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextKey {
    Levels(LevelsKey),
    Zones(ChartKey),
}

/// A frame to broadcast, with what it is for.
#[derive(Debug)]
pub enum ContextFrame {
    Levels(LevelsKey, String),
    Zones(ChartKey, String),
}

#[derive(Debug, Default)]
struct LevelsChart {
    demand: u32,
    ranges: Vec<OpeningRange>,
    /// The last frame BROADCAST for this chart, what every holder has (or the first snapshot's,
    /// when nobody had one): an unchanged one is not resent. A later slot's own snapshot does not
    /// move it, or a change that slot's snapshot already carried would never reach the others.
    sent: Option<String>,
    /// A slot's snapshot found a state other than `sent` with no increment to say so (the closes
    /// file reloaded, the engine pruned old days): the next [`ContextRegistry::flush`] broadcasts
    /// it.
    stale: bool,
}

#[derive(Debug, Default)]
struct ZonesChart {
    /// Slots asking for `chart.zones`.
    slots: u32,
    /// Readers inside the server (the Runners mark): kept computed, never broadcast for them.
    internal: u32,
    /// `None` until computed (or after the engine changed underneath).
    zones: Option<Vec<AutoZone>>,
    /// The forming bar changed since `computed_at`.
    dirty: bool,
    computed_at: Option<Instant>,
    /// The last frame broadcast to the slots, as `LevelsChart::sent` (same rule: once set, a
    /// slot's own snapshot never moves it; one that differs marks the key `dirty` instead).
    sent: Option<String>,
}

#[derive(Debug, Default)]
pub struct ContextRegistry {
    /// Per symbol with any levels chart: its levels, `None` until computed.
    levels: HashMap<String, Option<KeyLevels>>,
    charts: HashMap<LevelsKey, LevelsChart>,
    zones: HashMap<ChartKey, ZonesChart>,
    /// Symbols with any demand, so an increment for one of the other ten thousand costs a lookup.
    symbols: HashSet<String>,
    /// The live market: levels frames carry `walls` and `odds` (`levels.odds.v1`).
    odds: bool,
    /// Per symbol with any levels chart (with `odds` on): its volume walls of the levels' day,
    /// `None` until computed.
    walls: HashMap<String, Option<Vec<Wall>>>,
    /// The previous day's highs of this market's archive, when it has one.
    highs: Option<Arc<PrevHighs>>,
    /// The charts' days whose table was in memory at the last [`ContextRegistry::sync_highs`].
    highs_on: Vec<NaiveDate>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RangeWire {
    day: String,
    t: i64,
    /// `t` and `end` in exchange-time ns (`times.ns.v1`, chart_engine::wire module docs).
    t_ns: i64,
    end: i64,
    end_ns: i64,
    high: f64,
    low: f64,
    forming: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LevelsWire<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    symbol: &'a str,
    timeframe: Timeframe,
    day: Option<String>,
    pm_high: Option<f64>,
    pm_low: Option<f64>,
    hod: Option<f64>,
    lod: Option<f64>,
    open: Option<f64>,
    prev_close: Option<f64>,
    /// The previous trading day's regular-hours high (crate::prev_highs).
    prev_high: Option<f64>,
    opening_ranges: Vec<RangeWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    walls: Option<&'a [Wall]>,
}

#[derive(Serialize)]
struct ZoneWire {
    kind: &'static str,
    lo: f64,
    hi: f64,
    t: i64,
    /// `t` in exchange-time ns (`times.ns.v1`).
    #[serde(rename = "tNs")]
    t_ns: i64,
    tested: bool,
}

/// A bar start or session end in exchange ns. Both are whole seconds on the NYSE calendar, so the
/// ms value the level and zone math keeps loses nothing and the product is the engine's own ns.
fn bar_ns(ms: i64) -> i64 {
    market_events::UnixNanos::from_millis(ms).nanos()
}

#[derive(Serialize)]
struct ZonesWire<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    symbol: &'a str,
    timeframe: Timeframe,
    rth: bool,
    zones: Vec<ZoneWire>,
}

/// The official previous close of `symbol` before `day`, in dollars (the quote board's closes).
pub type PrevCloseFn<'a> = &'a dyn Fn(&str, NaiveDate) -> Option<f64>;

/// What the live market adds to a levels frame: the walls, and with them the odds table.
type Extras<'a> = Option<&'a [Wall]>;

fn levels_json(
    key: &LevelsKey,
    levels: Option<&KeyLevels>,
    ranges: &[OpeningRange],
    prev_close: PrevCloseFn,
    highs: Option<&PrevHighs>,
    extras: Extras,
) -> String {
    let official = levels.and_then(|k| prev_close(&key.symbol, k.day).filter(|p| *p > 0.0));
    let mut json = serde_json::to_string(&LevelsWire {
        kind: "chart.levels",
        symbol: &key.symbol,
        timeframe: key.timeframe,
        day: levels.map(|k| k.day.to_string()),
        pm_high: levels.and_then(|k| k.pm_high),
        pm_low: levels.and_then(|k| k.pm_low),
        hod: levels.and_then(|k| k.hod),
        lod: levels.and_then(|k| k.lod),
        open: levels.and_then(|k| k.open),
        // The official close wins over the one read off the candles (levels.ts rule).
        prev_close: official.or(levels.and_then(|k| k.prev_close)),
        prev_high: levels
            .zip(highs)
            .and_then(|(k, h)| h.get(&key.symbol, k.day)),
        opening_ranges: ranges
            .iter()
            .map(|r| RangeWire {
                day: r.day.to_string(),
                t: r.t,
                t_ns: bar_ns(r.t),
                end: r.end,
                end_ns: bar_ns(r.end),
                high: r.high,
                low: r.low,
                forming: r.forming,
            })
            .collect(),
        walls: extras,
    })
    .expect("levels frames serialize");
    if extras.is_some() {
        // The odds are a fixed table per timeframe, serialized once (crate::level_odds): spliced
        // in rather than serialized with every frame.
        json.pop();
        json.push_str(",\"odds\":");
        json.push_str(odds_json(key.timeframe));
        json.push('}');
    }
    json
}

/// The walls of `symbol` on its levels' day, from the engine.
fn compute_walls(engine: &ChartEngine, symbol: &str, levels: Option<&KeyLevels>) -> Vec<Wall> {
    levels
        .and_then(|k| engine.day_volume(symbol, k.day))
        .map(|d| day_walls(&d))
        .unwrap_or_default()
}

fn zones_json(key: &ChartKey, zones: &[AutoZone]) -> String {
    serde_json::to_string(&ZonesWire {
        kind: "chart.zones",
        symbol: &key.symbol,
        timeframe: key.timeframe,
        rth: key.rth,
        zones: zones
            .iter()
            .map(|z| ZoneWire {
                kind: match z.kind {
                    ZoneKind::Supply => "supply",
                    ZoneKind::Demand => "demand",
                },
                lo: z.lo,
                hi: z.hi,
                t: z.t,
                t_ns: bar_ns(z.t),
                tested: z.tested,
            })
            .collect(),
    })
    .expect("zone frames serialize")
}

/// The chart context of candles that are not in the engine (the Insights ticker page's finished
/// day, crate::insights::package): the `chart.levels` frame, the `chart.zones` frames with
/// extended hours on and off, and the session schedule, by the live chart's own rules, so that
/// page draws levels, ranges and zones from the server like every other chart instead of reading
/// them off its candles. Each bar's session is the NYSE calendar's (`classify`); `prev_close` is
/// the official close of the day before, when known.
pub fn day_context(
    symbol: &str,
    timeframe: Timeframe,
    bars: &[CandleWire],
    prev_close: Option<f64>,
) -> serde_json::Value {
    let sessions: Vec<(SessionId, CandleWire)> = bars
        .iter()
        .filter_map(|c| {
            market_events::session::classify(market_events::UnixNanos::from_millis(c.t))
                .map(|s| (s, c.clone()))
        })
        .collect();
    let levels = chart_engine::levels::key_levels(sessions.iter().rev().cloned());
    let ranges = chart_engine::levels::opening_ranges(sessions.iter().cloned());
    let official = move |_: &str, _: NaiveDate| prev_close;
    let key = LevelsKey {
        symbol: symbol.to_string(),
        timeframe,
    };
    let zones = |rth: bool| {
        let cs: Vec<CandleWire> = sessions
            .iter()
            .filter(|(s, _)| Bar::keep(*s, rth))
            .map(|(_, c)| c.clone())
            .collect();
        let key = ChartKey {
            symbol: symbol.to_string(),
            timeframe,
            rth,
        };
        serde_json::from_str::<serde_json::Value>(&zones_json(&key, &auto_zones(&cs)))
            .expect("zone frames are JSON")
    };
    serde_json::json!({
        "levels": serde_json::from_str::<serde_json::Value>(&levels_json(&key, levels.as_ref(), &ranges, &official, None, None))
            .expect("level frames are JSON"),
        "zones": zones(false),
        "zonesRth": zones(true),
        "sessions": chart_engine::session_schedule(sessions.iter().map(|(s, _)| s.date), None),
    })
}

fn compute_zones(engine: &ChartEngine, key: &ChartKey) -> Vec<AutoZone> {
    engine
        .chart_candles(&key.symbol, key.timeframe, key.rth)
        .map(|cs| auto_zones(&cs))
        .unwrap_or_default()
}

impl ContextRegistry {
    /// Whether any chart of `symbol` has demand here (the ingest builds a print's candle
    /// increments only for a symbol some consumer reads: `ChartEngine::apply_revising_with`).
    pub(crate) fn has_symbol(&self, symbol: &str) -> bool {
        self.symbols.contains(symbol)
    }

    /// A slot took `key` (subscribe, or a zones change on `chart.indicators.set`).
    pub fn acquire(&mut self, key: &ContextKey) {
        match key {
            ContextKey::Levels(k) => {
                self.charts.entry(k.clone()).or_default().demand += 1;
                self.levels.entry(k.symbol.clone()).or_default();
                if self.odds {
                    self.walls.entry(k.symbol.clone()).or_default();
                }
                self.symbols.insert(k.symbol.clone());
            }
            ContextKey::Zones(k) => {
                self.zones.entry(k.clone()).or_default().slots += 1;
                self.symbols.insert(k.symbol.clone());
            }
        }
    }

    /// A slot let go of `key`. Nothing lingers: a recompute from the engine is cheap and exact,
    /// so a chart that comes back simply computes again.
    pub fn release(&mut self, key: &ContextKey) {
        match key {
            ContextKey::Levels(k) => {
                if let Some(c) = self.charts.get_mut(k) {
                    c.demand -= 1;
                    if c.demand == 0 {
                        self.charts.remove(k);
                        if !self.charts.keys().any(|o| o.symbol == k.symbol) {
                            self.levels.remove(&k.symbol);
                            self.walls.remove(&k.symbol);
                        }
                    }
                }
            }
            ContextKey::Zones(k) => {
                if let Some(z) = self.zones.get_mut(k) {
                    z.slots -= 1;
                    if z.slots == 0 && z.internal == 0 {
                        self.zones.remove(k);
                    }
                }
            }
        }
        self.symbols = self
            .charts
            .keys()
            .map(|k| k.symbol.clone())
            .chain(self.zones.keys().map(|k| k.symbol.clone()))
            .collect();
    }

    /// A reader inside the server (the Runners mark) keeps `key`'s zones computed.
    pub fn acquire_internal(&mut self, key: &ChartKey) {
        self.zones.entry(key.clone()).or_default().internal += 1;
        self.symbols.insert(key.symbol.clone());
    }

    pub fn release_internal(&mut self, key: &ChartKey) {
        if let Some(z) = self.zones.get_mut(key) {
            z.internal -= 1;
            if z.slots == 0 && z.internal == 0 {
                self.zones.remove(key);
                self.symbols = self
                    .charts
                    .keys()
                    .map(|k| k.symbol.clone())
                    .chain(self.zones.keys().map(|k| k.symbol.clone()))
                    .collect();
            }
        }
    }

    /// The engine was replaced (a seek or day switch): every computed value goes, the demand
    /// stays, and the resync snapshots compute afresh.
    pub fn clear_computed(&mut self) {
        for l in self.levels.values_mut() {
            *l = None;
        }
        for w in self.walls.values_mut() {
            *w = None;
        }
        for c in self.charts.values_mut() {
            c.ranges.clear();
            c.sent = None;
            c.stale = false;
        }
        for z in self.zones.values_mut() {
            z.zones = None;
            z.dirty = false;
            z.sent = None;
        }
    }

    /// The engine adopted `symbol`'s history (live): what was computed from the partial chart
    /// goes; the `Loaded` snapshots that follow compute afresh.
    pub fn invalidate_symbol(&mut self, symbol: &str) {
        if !self.symbols.contains(symbol) {
            return;
        }
        if let Some(l) = self.levels.get_mut(symbol) {
            *l = None;
        }
        if let Some(w) = self.walls.get_mut(symbol) {
            *w = None;
        }
        for (k, c) in self.charts.iter_mut() {
            if k.symbol == symbol {
                c.ranges.clear();
                c.sent = None;
            }
        }
        for (k, z) in self.zones.iter_mut() {
            if k.symbol == symbol {
                z.zones = None;
                z.sent = None;
            }
        }
    }

    /// A `chart.levels` frame for `key`, computed afresh from the engine (a snapshot never trusts
    /// a cache). Call under the core lock, like the `chart.snapshot` it follows.
    pub fn levels_frame(
        &mut self,
        engine: &ChartEngine,
        prev_close: PrevCloseFn,
        key: &LevelsKey,
    ) -> String {
        let levels = engine.key_levels(&key.symbol, LEVELS_TF);
        let ranges = engine.opening_ranges(&key.symbol, key.timeframe);
        let walls = self
            .odds
            .then(|| compute_walls(engine, &key.symbol, levels.as_ref()));
        let json = levels_json(
            key,
            levels.as_ref(),
            &ranges,
            prev_close,
            self.highs.as_deref(),
            walls.as_deref(),
        );
        // Only a chart someone holds keeps the values (a frame for a key nobody holds yet, e.g.
        // asked just before its lease, would otherwise leave an entry nobody releases).
        if let Some(c) = self.charts.get_mut(key) {
            c.ranges = ranges;
            match &c.sent {
                None => c.sent = Some(json.clone()),
                // The other holders still have `sent`: the flush brings them up to this.
                Some(s) if *s != json => c.stale = true,
                Some(_) => {}
            }
            if let Some(l) = self.levels.get_mut(&key.symbol) {
                *l = levels;
            }
            if let (Some(w), Some(fresh)) = (self.walls.get_mut(&key.symbol), walls) {
                *w = Some(fresh);
            }
        }
        json
    }

    /// A `chart.zones` frame for `key`, computed afresh from the engine. Like
    /// [`ContextRegistry::levels_frame`] it leaves what the other slots were sent alone: a set
    /// that differs from it (a forming-bar change still inside the throttle) stays due for the
    /// flush, which broadcasts it to them.
    pub fn zones_frame(&mut self, engine: &ChartEngine, key: &ChartKey, now: Instant) -> String {
        let zones = compute_zones(engine, key);
        let json = zones_json(key, &zones);
        if let Some(z) = self.zones.get_mut(key) {
            match &z.sent {
                None => {
                    z.zones = Some(zones);
                    z.dirty = false;
                    z.computed_at = Some(now);
                    z.sent = Some(json.clone());
                }
                Some(s) if *s != json => z.dirty = true,
                Some(_) => {}
            }
        }
        json
    }

    /// `key`'s zones for a reader inside the server (the Runners mark, which holds
    /// [`ContextRegistry::acquire_internal`]): the kept results, computed if there are none.
    pub fn zones_for(
        &mut self,
        engine: &ChartEngine,
        key: &ChartKey,
        now: Instant,
    ) -> Vec<AutoZone> {
        let Some(z) = self.zones.get_mut(key) else {
            return compute_zones(engine, key);
        };
        if z.zones.is_none() {
            z.zones = Some(compute_zones(engine, key));
            z.dirty = false;
            z.computed_at = Some(now);
        }
        z.zones.clone().unwrap_or_default()
    }

    /// Follows one engine apply's increments (module docs, "When") and returns the frames whose
    /// content changed.
    pub fn on_updates(
        &mut self,
        engine: &ChartEngine,
        prev_close: PrevCloseFn,
        ups: &[ChartUpdate],
        now: Instant,
    ) -> Vec<ContextFrame> {
        if self.symbols.is_empty() {
            return Vec::new();
        }
        let mut levels_due: Vec<String> = Vec::new();
        let mut walls_due: Vec<String> = Vec::new();
        let mut ranges_due: Vec<LevelsKey> = Vec::new();
        let mut zones_due: Vec<ChartKey> = Vec::new();
        for u in ups {
            let Some(tf) = u.timeframe() else { continue };
            if !self.symbols.contains(u.symbol()) {
                continue;
            }
            let symbol = u.symbol();
            let candle = match u {
                ChartUpdate::Candle(c) => match c.session.parse::<SessionId>() {
                    Ok(s) => Some((s, &c.candle)),
                    Err(_) => continue,
                },
                // A removal (a cancel's emptied interval, a gap over a former candle) can take
                // away whatever a value came from: always recompute.
                _ => None,
            };
            if tf == LEVELS_TF
                && let Some(cached) = self.levels.get(symbol)
                && !levels_due.iter().any(|s| s == symbol)
            {
                let due = match (cached, candle) {
                    (Some(k), Some((s, c))) => k.may_change(s, c),
                    _ => true,
                };
                if due {
                    levels_due.push(symbol.to_string());
                }
            }
            // Walls: when a 1-minute bar finalizes, a removal, or none computed yet.
            if tf == LEVELS_TF
                && let Some(w) = self.walls.get(symbol)
                && !walls_due.iter().any(|s| s == symbol)
                && (w.is_none() || candle.is_none_or(|(_, c)| c.is_final))
            {
                walls_due.push(symbol.to_string());
            }
            let lk = LevelsKey {
                symbol: symbol.to_string(),
                timeframe: tf,
            };
            if let Some(c) = self.charts.get(&lk)
                && !ranges_due.contains(&lk)
                && candle.is_none_or(|(s, k)| ranges_may_change(&c.ranges, s, k.t))
            {
                ranges_due.push(lk);
            }
            for rth in [false, true] {
                let key = ChartKey {
                    symbol: symbol.to_string(),
                    timeframe: tf,
                    rth,
                };
                let Some(z) = self.zones.get_mut(&key) else {
                    continue;
                };
                match candle {
                    Some((s, _)) if !Bar::keep(s, rth) => {}
                    // The forming bar: throttled.
                    Some((_, c)) if !c.is_final => {
                        z.dirty = true;
                        let stale = z
                            .computed_at
                            .is_none_or(|t| now.duration_since(t) >= ZONE_FORMING_EVERY);
                        if stale && !zones_due.contains(&key) {
                            zones_due.push(key);
                        }
                    }
                    _ => {
                        if !zones_due.contains(&key) {
                            zones_due.push(key);
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for symbol in &levels_due {
            let fresh = engine.key_levels(symbol, LEVELS_TF);
            let changed = self.levels.get(symbol).is_none_or(|old| *old != fresh);
            self.levels.insert(symbol.clone(), fresh);
            if changed {
                for k in self.charts.keys() {
                    if k.symbol == *symbol && !ranges_due.contains(k) {
                        ranges_due.push(k.clone());
                    }
                }
            }
        }
        for symbol in &walls_due {
            let levels = self.levels.get(symbol).and_then(|l| l.as_ref());
            let fresh = compute_walls(engine, symbol, levels);
            let changed = self
                .walls
                .get(symbol)
                .is_none_or(|old| old.as_ref() != Some(&fresh));
            self.walls.insert(symbol.clone(), Some(fresh));
            if changed {
                for k in self.charts.keys() {
                    if k.symbol == *symbol && !ranges_due.contains(k) {
                        ranges_due.push(k.clone());
                    }
                }
            }
        }
        for key in ranges_due {
            out.extend(self.recompute_levels(engine, prev_close, key));
        }
        for key in zones_due {
            out.extend(self.recompute_zones(engine, key, now));
        }
        out
    }

    /// Levels frames take the previous day's high from `highs`. Returns the trading days the
    /// levels charts are on whose table is not in memory; a day whose table has arrived since
    /// marks its charts for the next [`ContextRegistry::flush`]. From the 1 Hz tick.
    pub fn sync_highs(&mut self, highs: &Arc<PrevHighs>) -> Vec<NaiveDate> {
        self.highs = Some(highs.clone());
        let mut days: Vec<NaiveDate> = self.levels.values().flatten().map(|k| k.day).collect();
        days.sort_unstable();
        days.dedup();
        let (have, missing): (Vec<_>, Vec<_>) = days.into_iter().partition(|d| highs.has(*d));
        for (k, c) in self.charts.iter_mut() {
            let day = self.levels.get(&k.symbol).and_then(|l| l.as_ref());
            c.stale |=
                day.is_some_and(|l| have.contains(&l.day) && !self.highs_on.contains(&l.day));
        }
        self.highs_on = have;
        missing
    }

    /// From the 1 Hz broadcast tick: the zones whose forming bar changed and whose last
    /// computation is at least [`ZONE_FORMING_EVERY`] old, and the levels charts a slot's snapshot
    /// found [`LevelsChart::stale`].
    pub fn flush(
        &mut self,
        engine: &ChartEngine,
        prev_close: PrevCloseFn,
        now: Instant,
    ) -> Vec<ContextFrame> {
        let stale: Vec<LevelsKey> = self
            .charts
            .iter()
            .filter(|(_, c)| c.stale)
            .map(|(k, _)| k.clone())
            .collect();
        let mut out: Vec<ContextFrame> = stale
            .into_iter()
            .filter_map(|k| self.recompute_levels(engine, prev_close, k))
            .collect();
        let due: Vec<ChartKey> = self
            .zones
            .iter()
            .filter(|(_, z)| {
                z.dirty
                    && z.computed_at
                        .is_none_or(|t| now.duration_since(t) >= ZONE_FORMING_EVERY)
            })
            .map(|(k, _)| k.clone())
            .collect();
        out.extend(
            due.into_iter()
                .filter_map(|k| self.recompute_zones(engine, k, now)),
        );
        out
    }

    /// `key`'s opening ranges afresh, with the symbol's kept levels: a frame when the content
    /// differs from the last one broadcast.
    fn recompute_levels(
        &mut self,
        engine: &ChartEngine,
        prev_close: PrevCloseFn,
        key: LevelsKey,
    ) -> Option<ContextFrame> {
        let ranges = engine.opening_ranges(&key.symbol, key.timeframe);
        let levels = self.levels.get(&key.symbol).and_then(|l| l.as_ref());
        let walls = self.odds.then(|| {
            self.walls
                .get(&key.symbol)
                .and_then(|w| w.as_deref())
                .unwrap_or_default()
        });
        let json = levels_json(
            &key,
            levels,
            &ranges,
            prev_close,
            self.highs.as_deref(),
            walls,
        );
        let c = self.charts.get_mut(&key)?;
        c.ranges = ranges;
        c.stale = false;
        if c.sent.as_deref() == Some(json.as_str()) {
            return None;
        }
        c.sent = Some(json.clone());
        Some(ContextFrame::Levels(key, json))
    }

    fn recompute_zones(
        &mut self,
        engine: &ChartEngine,
        key: ChartKey,
        now: Instant,
    ) -> Option<ContextFrame> {
        let zones = compute_zones(engine, &key);
        let z = self.zones.get_mut(&key)?;
        z.dirty = false;
        z.computed_at = Some(now);
        z.zones = Some(zones);
        // Only slots get frames; the Runners mark reads `zones` directly. Compared with what the
        // slots were sent, not with the kept set: a slot's snapshot may have moved past `sent`
        // (ContextRegistry::zones_frame) with the kept set unchanged since.
        if z.slots == 0 {
            return None;
        }
        let json = zones_json(&key, z.zones.as_deref().unwrap_or_default());
        if z.sent.as_deref() == Some(json.as_str()) {
            return None;
        }
        z.sent = Some(json.clone());
        Some(ContextFrame::Zones(key, json))
    }

    /// The live market's registry: levels frames carry walls and odds (`levels.odds.v1`).
    pub fn enable_odds(&mut self) {
        self.odds = true;
        for s in self.levels.keys() {
            self.walls.entry(s.clone()).or_default();
        }
    }

    /// Charts with levels demand and chart keys with zones (tests and the cost measurement).
    pub fn held(&self) -> (usize, usize) {
        (self.charts.len(), self.zones.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chart_engine::wire::CandleWire;
    use market_events::session::{SessionKind, classify, et};
    use market_events::{MarketEvent, Price, Trade, UnixNanos};
    use serde_json::Value;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 15).unwrap()
    }

    fn trade(h: u32, m: u32, s: u32, cents: i64, seq: u64) -> MarketEvent {
        MarketEvent::Trade(Trade::new(
            "SMPL",
            et(day(), h, m, s, 0).unwrap(),
            Price::from_cents(cents),
            100,
            seq,
        ))
    }

    fn no_close(_: &str, _: NaiveDate) -> Option<f64> {
        None
    }

    fn lkey(tf: Timeframe) -> LevelsKey {
        LevelsKey {
            symbol: "SMPL".into(),
            timeframe: tf,
        }
    }

    fn zkey(tf: Timeframe, rth: bool) -> ChartKey {
        ChartKey {
            symbol: "SMPL".into(),
            timeframe: tf,
            rth,
        }
    }

    fn levels_of(frames: &[ContextFrame]) -> Vec<Value> {
        frames
            .iter()
            .filter_map(|f| match f {
                ContextFrame::Levels(_, j) => Some(serde_json::from_str(j).unwrap()),
                _ => None,
            })
            .collect()
    }

    /// The previous day's high arrives after the first frame (its file is read off the lock): the
    /// next tick sends it, once, and a market with no archive says null.
    #[test]
    fn yesterdays_high_follows_when_its_table_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let archive = market_archive::Archive::new(market_archive::ArchiveConfig {
            root: dir.path().to_path_buf(),
            ..Default::default()
        });
        let raw = serde_json::json!({"schema": 1, "date": "2026-10-14", "adjustment": "raw",
            "no_bar": [], "fetches": [], "bars": {"SMPL": {"h": 3.45, "c": 3.0}}});
        archive
            .write_raw_bars(&serde_json::from_value(raw).unwrap())
            .unwrap();
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        e.apply(&trade(9, 30, 5, 310, 1));
        ctx.acquire(&ContextKey::Levels(lkey(Timeframe::M1)));
        let first: Value =
            serde_json::from_str(&ctx.levels_frame(&e, &no_close, &lkey(Timeframe::M1))).unwrap();
        assert!(first["prevHigh"].is_null());
        let highs = Arc::new(PrevHighs::new(archive));
        assert_eq!(ctx.sync_highs(&highs), [day()]);
        assert!(ctx.flush(&e, &no_close, Instant::now()).is_empty());
        assert!(highs.load(day()));
        assert!(ctx.sync_highs(&highs).is_empty());
        let lv = levels_of(&ctx.flush(&e, &no_close, Instant::now()));
        assert_eq!(lv.len(), 1);
        assert_eq!(lv[0]["prevHigh"], 3.45);
        ctx.sync_highs(&highs);
        assert!(ctx.flush(&e, &no_close, Instant::now()).is_empty());
    }

    /// The snapshot carries every level and the opening range; a trade inside the range sends
    /// nothing; a new high of day sends the new state; the official close wins over the candles'.
    #[test]
    fn levels_follow_the_trades_that_move_them() {
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        e.apply(&trade(8, 0, 5, 300, 1));
        e.apply(&trade(9, 10, 5, 280, 2));
        e.apply(&trade(9, 30, 5, 310, 3));
        e.apply(&trade(9, 30, 40, 320, 4));
        ctx.acquire(&ContextKey::Levels(lkey(Timeframe::M1)));
        ctx.acquire(&ContextKey::Levels(lkey(Timeframe::M5)));
        let official = |_: &str, d: NaiveDate| (d == day()).then_some(2.5);
        let snap: Value =
            serde_json::from_str(&ctx.levels_frame(&e, &official, &lkey(Timeframe::M1))).unwrap();
        assert_eq!(snap["type"], "chart.levels");
        assert_eq!(snap["day"], "2026-10-15");
        assert_eq!(
            (snap["pmHigh"].as_f64(), snap["pmLow"].as_f64()),
            (Some(3.0), Some(2.8))
        );
        assert_eq!(
            (snap["hod"].as_f64(), snap["lod"].as_f64()),
            (Some(3.2), Some(3.1))
        );
        assert_eq!(snap["open"], 3.1);
        assert_eq!(snap["prevClose"], 2.5, "the official close");
        let r = &snap["openingRanges"][0];
        assert_eq!(
            (r["high"].as_f64(), r["low"].as_f64()),
            (Some(3.2), Some(3.1))
        );
        assert_eq!(r["forming"], true);
        assert_eq!(r["end"], et(day(), 16, 0, 0, 0).unwrap().millis());
        // The exchange-ns twins (`times.ns.v1`).
        assert_eq!(r["endNs"], et(day(), 16, 0, 0, 0).unwrap().nanos());
        assert_eq!(r["tNs"], et(day(), 9, 30, 0, 0).unwrap().nanos());
        ctx.levels_frame(&e, &official, &lkey(Timeframe::M5));

        // The 09:31 trade finalizes the 1m opening candle: only that chart's range flips.
        let ups = e.apply(&trade(9, 31, 0, 315, 5));
        let lv = levels_of(&ctx.on_updates(&e, &official, &ups, Instant::now()));
        assert_eq!(lv.len(), 1, "{lv:?}");
        assert_eq!(lv[0]["timeframe"], "1m");
        assert_eq!(lv[0]["openingRanges"][0]["forming"], false);
        // Inside the day's range, after the first candle: nothing moves.
        let ups = e.apply(&trade(9, 31, 5, 312, 6));
        assert!(
            ctx.on_updates(&e, &official, &ups, Instant::now())
                .is_empty()
        );
        // A new high: both charts, which share the symbol's levels.
        let ups = e.apply(&trade(9, 31, 9, 340, 7));
        let lv = levels_of(&ctx.on_updates(&e, &official, &ups, Instant::now()));
        assert_eq!(lv.len(), 2);
        assert!(lv.iter().all(|f| f["hod"] == 3.4));
        // The 5m opening candle (09:30-09:35) took the new high; the 1m one is final.
        let m5 = lv.iter().find(|f| f["timeframe"] == "5m").unwrap();
        assert_eq!(m5["openingRanges"][0]["high"], 3.4);
        // Released: no more frames, nothing kept.
        ctx.release(&ContextKey::Levels(lkey(Timeframe::M1)));
        ctx.release(&ContextKey::Levels(lkey(Timeframe::M5)));
        let ups = e.apply(&trade(9, 32, 0, 400, 8));
        assert!(
            ctx.on_updates(&e, &official, &ups, Instant::now())
                .is_empty()
        );
        assert_eq!(ctx.held(), (0, 0));
        assert!(ctx.levels.is_empty() && ctx.symbols.is_empty());
    }

    /// The forming bar recomputes the zones at most once per ZONE_FORMING_EVERY (inline or by
    /// `flush`); a finalized bar recomputes at once; an unchanged set sends nothing.
    #[test]
    fn zones_follow_finalized_bars_and_throttle_the_forming_one() {
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        let key = zkey(Timeframe::M1, false);
        ctx.acquire(&ContextKey::Zones(key.clone()));
        let t0 = Instant::now();
        let snap: Value = serde_json::from_str(&ctx.zones_frame(&e, &key, t0)).unwrap();
        assert_eq!(snap["type"], "chart.zones");
        assert_eq!(snap["zones"], serde_json::json!([]));
        // 14 ordinary minutes, then a quiet base and a decisive rally: a demand zone.
        let mut seq = 0;
        let mut minute = |e: &mut ChartEngine, m: u32, o: i64, h: i64, l: i64, c: i64| {
            let mut ups = Vec::new();
            for (s, p) in [(1, o), (10, h), (20, l), (50, c)] {
                seq += 1;
                ups.extend(e.apply(&MarketEvent::Trade(Trade::new(
                    "SMPL",
                    et(day(), 10, m, s, 0).unwrap(),
                    Price::from_cents(p),
                    100,
                    seq,
                ))));
            }
            ups
        };
        for m in 0..14 {
            minute(&mut e, m, 500, 506, 496, if m % 2 == 1 { 504 } else { 498 });
        }
        minute(&mut e, 14, 500, 504, 496, 501);
        minute(&mut e, 15, 501, 505, 498, 500);
        minute(&mut e, 16, 500, 540, 499, 538);
        // The 10:17 trades finalize 10:16: the zone appears at once, whatever the throttle.
        let ups = minute(&mut e, 17, 538, 550, 536, 548);
        let frames = ctx.on_updates(&e, &no_close, &ups, t0);
        let zones: Vec<Value> = frames
            .iter()
            .filter_map(|f| match f {
                ContextFrame::Zones(k, j) if *k == key => Some(serde_json::from_str(j).unwrap()),
                _ => None,
            })
            .collect();
        assert_eq!(zones.len(), 1, "one frame per apply that changed it");
        assert_eq!(zones[0]["zones"][0]["kind"], "demand");
        assert_eq!(zones[0]["zones"][0]["lo"], 4.96);
        assert_eq!(
            zones[0]["zones"][0]["tNs"].as_i64(),
            zones[0]["zones"][0]["t"].as_i64().map(|t| t * 1_000_000)
        );
        // Forming-bar trades within the second: marked, not computed.
        let ups = e.apply(&trade(10, 17, 55, 549, 900));
        assert!(ctx.on_updates(&e, &no_close, &ups, t0).is_empty());
        assert!(ctx.zones[&key].dirty);
        assert!(
            ctx.flush(&e, &no_close, t0 + Duration::from_millis(500))
                .is_empty()
        );
        assert!(ctx.zones[&key].dirty, "still waiting");
        // A second later the flush computes it; the set did not change, so no frame.
        assert!(ctx.flush(&e, &no_close, t0 + ZONE_FORMING_EVERY).is_empty());
        assert!(!ctx.zones[&key].dirty);
        // 10:18 opens (10:17 final: recomputed at once, unchanged, so no frame), then its forming
        // candle closes below the base, which breaks the zone: throttled, then the flush says so.
        let t1 = t0 + 2 * ZONE_FORMING_EVERY;
        let ups = e.apply(&trade(10, 18, 5, 549, 901));
        assert!(ctx.on_updates(&e, &no_close, &ups, t1).is_empty());
        let ups = e.apply(&trade(10, 18, 30, 480, 902));
        let later = t1 + Duration::from_millis(100);
        assert!(
            ctx.on_updates(&e, &no_close, &ups, later).is_empty(),
            "throttled"
        );
        let frames = ctx.flush(&e, &no_close, t1 + ZONE_FORMING_EVERY);
        let Some(ContextFrame::Zones(_, j)) = frames.first() else {
            panic!("{frames:?}")
        };
        let v: Value = serde_json::from_str(j).unwrap();
        assert_eq!(
            v["zones"],
            serde_json::json!([]),
            "broken by the forming close"
        );
        // rth=true for the same chart is its own key: nobody asked, nothing computed.
        assert!(!ctx.zones.contains_key(&zkey(Timeframe::M1, true)));
    }

    /// A snapshot for one slot must not swallow a change the other holders of the key have not
    /// had: a throttled forming-bar change, then a second slot subscribing (its own fresh
    /// `chart.zones`), and the flush still broadcasts the change for the first slot.
    #[test]
    fn a_snapshot_does_not_swallow_a_pending_broadcast() {
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        let key = zkey(Timeframe::M1, false);
        ctx.acquire(&ContextKey::Zones(key.clone()));
        let t0 = Instant::now();
        ctx.zones_frame(&e, &key, t0);
        let mut seq = 0;
        let mut minute = |e: &mut ChartEngine, m: u32, o: i64, h: i64, l: i64, c: i64| {
            let mut ups = Vec::new();
            for (s, p) in [(1, o), (10, h), (20, l), (50, c)] {
                seq += 1;
                ups.extend(e.apply(&MarketEvent::Trade(Trade::new(
                    "SMPL",
                    et(day(), 10, m, s, 0).unwrap(),
                    Price::from_cents(p),
                    100,
                    seq,
                ))));
            }
            ups
        };
        let mut all = Vec::new();
        for m in 0..14 {
            all.extend(minute(
                &mut e,
                m,
                500,
                506,
                496,
                if m % 2 == 1 { 504 } else { 498 },
            ));
        }
        all.extend(minute(&mut e, 14, 500, 504, 496, 501));
        all.extend(minute(&mut e, 15, 501, 505, 498, 500));
        all.extend(minute(&mut e, 16, 500, 540, 499, 538));
        all.extend(minute(&mut e, 17, 538, 550, 536, 548));
        let frames = ctx.on_updates(&e, &no_close, &all, t0);
        assert_eq!(frames.len(), 1, "the demand zone, to slot A");
        // The forming 10:18 candle breaks the zone, within the throttle: pending for slot A.
        let t1 = t0 + 2 * ZONE_FORMING_EVERY;
        let ups = e.apply(&trade(10, 18, 5, 549, 901));
        ctx.on_updates(&e, &no_close, &ups, t1);
        let ups = e.apply(&trade(10, 18, 30, 480, 902));
        assert!(
            ctx.on_updates(&e, &no_close, &ups, t1 + Duration::from_millis(100))
                .is_empty()
        );
        // Slot B subscribes: its snapshot already has the broken zone.
        ctx.acquire(&ContextKey::Zones(key.clone()));
        let b: Value =
            serde_json::from_str(&ctx.zones_frame(&e, &key, t1 + Duration::from_millis(200)))
                .unwrap();
        assert_eq!(b["zones"], serde_json::json!([]));
        // Slot A still has the zone: the flush must broadcast the empty set.
        let frames = ctx.flush(&e, &no_close, t1 + ZONE_FORMING_EVERY);
        let Some(ContextFrame::Zones(_, j)) = frames.first() else {
            panic!("the change was swallowed by slot B's snapshot: {frames:?}")
        };
        let v: Value = serde_json::from_str(j).unwrap();
        assert_eq!(v["zones"], serde_json::json!([]));
    }

    /// The Runners mark's demand keeps zones computed but never broadcasts them.
    #[test]
    fn internal_demand_is_never_broadcast() {
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        let key = zkey(Timeframe::M1, false);
        ctx.acquire_internal(&key);
        assert!(ctx.zones_for(&e, &key, Instant::now()).is_empty());
        let ups = e.apply(&trade(10, 0, 1, 500, 1));
        let ups2 = e.apply(&trade(10, 1, 1, 501, 2));
        assert!(
            ctx.on_updates(&e, &no_close, &ups, Instant::now())
                .is_empty()
        );
        assert!(
            ctx.on_updates(&e, &no_close, &ups2, Instant::now())
                .is_empty()
        );
        assert!(ctx.zones[&key].zones.is_some(), "kept computed");
        ctx.release_internal(&key);
        assert_eq!(ctx.held(), (0, 0));
    }

    /// The zones over the engine's sessions equal autoZones over the client's (extended hours on
    /// and off) on the level fixtures, generated by the TS (packages/chart-core/src/
    /// levelFixtures.ts): two full trading days, where the two calendars agree.
    #[test]
    fn zones_match_the_ts_with_and_without_extended_hours() {
        let fx: Vec<Value> = serde_json::from_str(include_str!(
            "../../chart-engine/tests/fixtures/level_fixtures.json"
        ))
        .unwrap();
        let mut zones = 0;
        for f in &fx {
            let all: Vec<(SessionKind, CandleWire)> = f["candles"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    let t = r[0].as_i64().unwrap();
                    let c = CandleWire {
                        t,
                        t_ns: t * 1_000_000,
                        o: r[1].as_f64().unwrap(),
                        h: r[2].as_f64().unwrap(),
                        l: r[3].as_f64().unwrap(),
                        c: r[4].as_f64().unwrap(),
                        v: 1000,
                        n: 10,
                        is_final: r[5].as_bool().unwrap(),
                    };
                    (classify(UnixNanos::from_millis(t)).unwrap().kind, c)
                })
                .collect();
            for (rth, field) in [(false, "zonesExt"), (true, "zonesRth")] {
                let cs: Vec<CandleWire> = all
                    .iter()
                    .filter(|(k, _)| !rth || *k == SessionKind::Regular)
                    .map(|(_, c)| c.clone())
                    .collect();
                let got = auto_zones(&cs);
                let want = f[field].as_array().unwrap();
                assert_eq!(got.len(), want.len(), "{} {field}", f["name"]);
                // Bit for bit (a JSON comparison would tell 9.0 from the TS's 9).
                for (g, w) in got.iter().zip(want) {
                    let kind = if g.kind == ZoneKind::Demand {
                        "demand"
                    } else {
                        "supply"
                    };
                    assert_eq!(kind, w["kind"], "{}", f["name"]);
                    assert_eq!(
                        g.lo.to_bits(),
                        w["lo"].as_f64().unwrap().to_bits(),
                        "{}",
                        f["name"]
                    );
                    assert_eq!(
                        g.hi.to_bits(),
                        w["hi"].as_f64().unwrap().to_bits(),
                        "{}",
                        f["name"]
                    );
                    assert_eq!(g.t, w["t"].as_i64().unwrap(), "{}", f["name"]);
                    assert_eq!(g.tested, w["tested"], "{}", f["name"]);
                }
                zones += got.len();
            }
        }
        assert!(zones > 40, "{zones}");
    }

    /// Module docs, "When": the cost under the core lock of following a watched symbol through the
    /// whole fixture day (every print, 04:00-20:00), with levels on four charts and zones on two
    /// keys, against the engine's own apply. Measured 2026-10-31: 1.6 us a print in a release build
    /// (the engine's apply 1.4 us), 3x the engine in debug. Fails only past 5x the engine in any
    /// build, so a skip rule that stops skipping is caught.
    /// The live registry's frames carry the walls and the odds table; a finalized minute that
    /// moves the walls sends a frame; the replay registry's frames have neither.
    #[test]
    fn walls_and_odds_ride_the_live_frames() {
        let mut e = ChartEngine::default();
        let mut live = ContextRegistry::default();
        live.enable_odds();
        let mut replay = ContextRegistry::default();
        // A heavy shelf at $3.00 in premarket, thin prints around it.
        let mut seq = 0;
        for (m, cents, n) in [
            (0, 300, 30),
            (1, 301, 2),
            (2, 302, 1),
            (3, 296, 1),
            (4, 299, 1),
        ] {
            for _ in 0..n {
                seq += 1;
                e.apply(&trade(8, m, 1, cents, seq));
            }
        }
        for c in [&mut live, &mut replay] {
            c.acquire(&ContextKey::Levels(lkey(Timeframe::M1)));
        }
        let snap: Value =
            serde_json::from_str(&live.levels_frame(&e, &no_close, &lkey(Timeframe::M1))).unwrap();
        let walls = snap["walls"].as_array().unwrap();
        let poc = walls.iter().find(|w| w["kind"] == "poc").unwrap();
        let (lo, hi) = (poc["lo"].as_f64().unwrap(), poc["hi"].as_f64().unwrap());
        assert!((lo - 3.0).abs() < 1e-9 && (hi - 3.03).abs() < 1e-9, "{poc}");
        assert!(walls.iter().any(|w| w["kind"] == "hvn"));
        assert_eq!(snap["odds"]["days"], 118);
        assert_eq!(snap["odds"]["levels"]["luldUp"]["glyph"], "bounce");
        assert!(snap["odds"]["levels"]["orHigh"].is_object());
        let plain: Value =
            serde_json::from_str(&replay.levels_frame(&e, &no_close, &lkey(Timeframe::M1)))
                .unwrap();
        assert!(plain.get("walls").is_none() && plain.get("odds").is_none());
        // A new heavy price: the walls move when its minute finalizes (the next minute's print).
        seq += 1;
        let ups = e.apply(&trade(8, 5, 1, 320, seq));
        assert_eq!(
            levels_of(&live.on_updates(&e, &no_close, &ups, Instant::now())).len(),
            1,
            "a new premarket high"
        );
        let mut frames = Vec::new();
        for _ in 0..60 {
            seq += 1;
            let ups = e.apply(&trade(8, 5, 1, 320, seq));
            frames.extend(live.on_updates(&e, &no_close, &ups, Instant::now()));
        }
        assert!(
            levels_of(&frames).is_empty(),
            "the forming minute leaves the walls alone"
        );
        seq += 1;
        let ups = e.apply(&trade(8, 6, 1, 320, seq));
        let lv = levels_of(&live.on_updates(&e, &no_close, &ups, Instant::now()));
        assert_eq!(lv.len(), 1);
        let poc = lv[0]["walls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["kind"] == "poc")
            .unwrap()
            .clone();
        assert!((poc["lo"].as_f64().unwrap() - 3.18).abs() < 1e-9, "{poc}");
        let rv = levels_of(&replay.on_updates(&e, &no_close, &ups, Instant::now()));
        assert!(
            rv.iter()
                .all(|f| f.get("walls").is_none() && f.get("odds").is_none())
        );
    }

    #[test]
    fn cost_of_a_watched_symbol_over_a_day() {
        use market_archive::fixture::{DEFAULT_SEED, fixture_symbol, symbol_params};
        let (seed, scale) = symbol_params(DEFAULT_SEED, 0, "SMPL");
        let events = fixture_symbol(day(), "SMPL", seed, scale).unwrap();
        let mut e = ChartEngine::default();
        let mut ctx = ContextRegistry::default();
        // The live market's registry: walls and odds too.
        ctx.enable_odds();
        for tf in [Timeframe::S15, Timeframe::S30, Timeframe::M1, Timeframe::M5] {
            ctx.acquire(&ContextKey::Levels(lkey(tf)));
        }
        ctx.acquire(&ContextKey::Zones(zkey(Timeframe::M1, false)));
        ctx.acquire(&ContextKey::Zones(zkey(Timeframe::S15, true)));
        let (mut in_engine, mut in_ctx) = (Duration::ZERO, Duration::ZERO);
        let (mut frames, mut prints) = (0, 0);
        let start = Instant::now();
        for ev in &events {
            let t = Instant::now();
            let ups = e.apply(ev);
            in_engine += t.elapsed();
            let t = Instant::now();
            // Wall time stands in for the throttle's clock: the run is far faster than real time,
            // so the forming bar is mostly left to finalizations, as at a high replay speed.
            frames += ctx
                .on_updates(&e, &no_close, &ups, start + t.duration_since(start))
                .len();
            in_ctx += t.elapsed();
            prints += 1;
        }
        eprintln!(
            "chart_context cost: {prints} prints, engine {in_engine:?}, levels+walls+zones {in_ctx:?} ({:.2} us/print), {frames} frames",
            in_ctx.as_secs_f64() * 1e6 / prints as f64
        );
        assert!(frames > 0);
        assert!(
            in_ctx < in_engine * 5,
            "levels+zones {in_ctx:?} vs engine {in_engine:?}"
        );
    }
}
