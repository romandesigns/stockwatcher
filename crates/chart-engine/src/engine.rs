use crate::config::{EngineConfig, ring_cap};
use crate::luld::{LuldInputs, LuldPoint, LuldState, Print};
use crate::pause;
use crate::profile::{TickProfile, poc, value_area};
use crate::quality::DataQuality;
use crate::timeframe::Timeframe;
use crate::wire::{
    CandleRemove, CandleUpdate, CandleWire, ChartSnapshot, ChartUpdate, GapReason, GapUpdate,
    GapWire, HaltUpdate, HaltWire, LuldUpdate, LuldWire, ProfileRow, ProfileWire, SessionInfo,
    TapeTrade, ValueArea,
};
use chrono::NaiveDate;
use market_events::{
    Cancel, Correction, EffectReason, MarketEvent, Price, Resolution, SessionId, SessionKind,
    Source, Status, StatusKind, Trade, TradeId, TradeRef, UnixNanos, classify, trade_effect,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque};
use std::sync::Arc;

/// Percent of session volume inside the value area.
pub const VALUE_AREA_PERCENT: u32 = 70;

/// One trading date's volume at each exact price ([`ChartEngine::day_volume`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DayVolume {
    /// The date's first volume-counted print by execution time.
    pub first: Price,
    /// `(price, shares)`, ascending, every volume-counted print of the date's 04:00-20:00.
    pub rows: Vec<(Price, u64)>,
}

/// The retained prints of one symbol in a time window ([`ChartEngine::trade_window`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TradeWindow {
    /// The lowest OHLC-qualifying print; None when the window has none.
    pub low: Option<Price>,
    /// Volume-counted shares and their dollars (price × size): the window's VWAP is the ratio.
    pub shares: u64,
    pub dollars: f64,
    /// The whole window is inside the trade retention, so nothing in it was released.
    pub covered: bool,
}

impl TradeWindow {
    /// The window's volume-weighted price; None with no volume-counted share.
    pub fn vwap(&self) -> Option<f64> {
        (self.shares > 0).then(|| self.dollars / self.shares as f64)
    }
}

/// What an applied correction or cancel did to the engine's own records, for a consumer that keeps
/// running totals of the same prints (the server's quote board) and must stay equal to the candles
/// without re-deriving the rules: which print left, which one (if any) took its place, what each
/// counted for, and the newest price-qualifying print of that trading date afterwards.
///
/// What [`ChartEngine::cost`] counts, summed over every symbol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct EngineCost {
    pub trades: usize,
    pub index: usize,
    pub index_capacity: usize,
    pub buckets: usize,
    pub bucket_capacity: usize,
    pub profiles: usize,
    pub profile_ticks: usize,
    /// Prices held by the key-levels day profile's extra prints (`SymbolState::vol_extra`).
    pub vol_extra_ticks: usize,
    pub halts: usize,
    pub pending: usize,
    /// Prints the engine kept no record of, by why (summed [`DataQuality`] counters).
    pub excluded_late: u64,
    pub excluded_outside_session: u64,
    pub duplicates: u64,
}

/// Only for a revision the engine **applied** (its target was in retention). An unapplied one
/// changes no candle, so there is nothing to follow and [`ChartEngine::apply_revising`] returns
/// `None`, exactly as the candles ignore it.
#[derive(Clone, Debug, PartialEq)]
pub struct Revision {
    pub symbol: String,
    /// Execution time of the revised print (a correction keeps it), so a tally kept per interval
    /// knows which interval changed.
    pub ts: UnixNanos,
    /// The session of the original print (a correction keeps it: same execution time).
    pub session: SessionId,
    /// The print as the engine had counted it.
    pub removed: RevisedPrint,
    /// The corrected print, run through the condition policy again; `None` for a cancel.
    pub added: Option<RevisedPrint>,
    /// The newest OHLC-qualifying print of `session.date` after the revision (the close of the
    /// symbol's latest candle that day) with its execution time. From the retained trades; when
    /// none of that date is retained, the latest base-timeframe candle of that date, its close
    /// stamped with the candle's start (only the interval is known then). `None` when no candle
    /// of that date is left.
    pub last: Option<(Price, UnixNanos)>,
    /// The **highest** OHLC-qualifying price of `session.date` after the revision, as far as this
    /// engine still retains that date, and whether that retention reaches the date's first
    /// candle.
    ///
    /// A consumer that keeps a day high as an aggregate cannot undo a print from it: removing the
    /// print that *was* the high leaves no way to find the next one. This is that answer, from
    /// the retained trades and then the base timeframe's candles. `complete` false makes it a
    /// **lower bound** — earlier candles of the date have been evicted — so a consumer must not
    /// treat it as the high; `None` means no candle of that date is left at all.
    pub day_high: Option<DayHigh>,
}

/// A day's highest OHLC-qualifying price after a revision, with whether the retention it was
/// taken over covers the whole date ([`Revision::day_high`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayHigh {
    pub price: Price,
    pub complete: bool,
}

/// One side of a [`Revision`]: price, size and what the candles count it for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevisedPrint {
    pub price: Price,
    pub size: u64,
    pub ohlc: bool,
    pub volume: bool,
}

impl From<&TradeRec> for RevisedPrint {
    fn from(r: &TradeRec) -> Self {
        RevisedPrint {
            price: r.price,
            size: r.size,
            ohlc: r.ohlc,
            volume: r.volume,
        }
    }
}

/// Total order of trades within a symbol: execution time, then provider sequence (so
/// same-timestamp trades follow `source_seq`), then exchange and source as final tie-breakers.
///
/// It holds exactly the print identity (`market_events::PrintId`: provider reference plus execution
/// time), so it is also the duplicate key: two FINRA TRF prints sharing a `D` id differ in time and
/// are both kept, while a redelivered message repeats every part and is dropped.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct OrderKey {
    ts: i64,
    seq: u64,
    exchange: Venue,
    source: Source,
}

impl OrderKey {
    /// The smallest possible key at `ts` (for range bounds). `Source::AlpacaSip` is the first
    /// variant, so this sorts before every real key at `ts`.
    fn floor(ts: i64) -> Self {
        OrderKey {
            ts,
            seq: 0,
            exchange: Venue::new(""),
            source: Source::AlpacaSip,
        }
    }

    /// The provider reference this key carries (everything but the execution time).
    fn id(&self) -> IdKey {
        IdKey {
            source: self.source,
            exchange: self.exchange.clone(),
            seq: self.seq,
        }
    }

    fn with_id(ts: i64, id: &IdKey) -> Self {
        OrderKey {
            ts,
            seq: id.seq,
            exchange: id.exchange.clone(),
            source: id.source,
        }
    }
}

/// An exchange code held inline: no heap allocation for any real venue code.
///
/// Memory, not style (2026-10-22). The code used to be a `String`, and an `OrderKey` is stored
/// four times per retained trade (the trades map, the record's id, the index key and the index
/// value) **and once in every candle bucket** (`Bucket::last_key`). On a whole-market day that is
/// ~16M buckets plus millions of retained trades at the open, each with its own tiny heap
/// allocation (32 B apiece in glibc), and a fresh clone of one on every fold — four allocations
/// and frees per print. Production's server grew ~7 → 24 GB a day; these allocations were a
/// measurable part of the heap and the main source of the allocator churn behind its
/// fragmentation. Ordering, equality and hashing are those of the string, so every key orders
/// exactly as it did; a code longer than the inline space (none seen from any provider) still
/// works, on the heap.
#[derive(Clone)]
enum Venue {
    Inline { len: u8, bytes: [u8; VENUE_INLINE] },
    Heap(Box<str>),
}

const VENUE_INLINE: usize = 22;

/// Released prints popped per new print and per deadline (`SymbolState::release`): the five
/// minutes a cutoff move releases leave with the trading that follows, not in one clock advance
/// for every symbol at once. Four per print outpaces any arrival rate; the per-deadline share
/// drains a symbol that has gone quiet.
const RELEASE_PER_PRINT: usize = 4;

/// Symbols whose earlier date is dropped per clock advance, from [`PRIOR_DROPS_AFTER_OPEN`] on
/// (`ChartEngine::drain_prior_drops`): a whole market (~13,700 symbols) is through in about ten
/// minutes at one advance a second.
const PRIOR_DROPS_PER_ADVANCE: usize = 24;
/// How long after a trading date's regular open its symbols start dropping the earlier date.
///
/// They used to start at 09:30:00 and to go one per print as well. A symbol's earlier date is
/// memory nothing has read since the evening before, and each drop cost the live ingest 1-10 ms
/// on the VPS instead of microseconds, so the opening flood itself paid for the whole market:
/// about 1,400 of the first prints took over a millisecond, the ingest stood nearly still for its
/// first ten seconds and every alert of the first two minutes was 23-52 s late, on every session
/// of 2026-12-03..24. By 09:35 the flood is over, and prints pay nothing at any time.
const PRIOR_DROPS_AFTER_OPEN: i64 = 300 * market_events::time::NANOS_PER_SEC;
const RELEASE_PER_DEADLINE: usize = 64;

impl Venue {
    fn new(s: &str) -> Self {
        if s.len() <= VENUE_INLINE {
            let mut bytes = [0u8; VENUE_INLINE];
            bytes[..s.len()].copy_from_slice(s.as_bytes());
            Venue::Inline {
                len: s.len() as u8,
                bytes,
            }
        } else {
            Venue::Heap(s.into())
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Venue::Inline { len, bytes } => {
                std::str::from_utf8(&bytes[..*len as usize]).expect("copied from a str")
            }
            Venue::Heap(s) => s,
        }
    }
}

impl PartialEq for Venue {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Venue {}

impl PartialOrd for Venue {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Venue {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl std::hash::Hash for Venue {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.as_str().hash(h);
    }
}

impl std::fmt::Debug for Venue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

/// A provider reference (`TradeId`) without the heap: the index key ([`SymbolState::index`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct IdKey {
    source: Source,
    exchange: Venue,
    seq: u64,
}

impl IdKey {
    fn of(id: &TradeId) -> Self {
        IdKey {
            source: id.source,
            exchange: Venue::new(&id.exchange),
            seq: id.seq,
        }
    }
}

/// The execution times of the retained prints sharing one provider reference. Almost always one
/// (only venue `D`'s TRFs reuse ids), so that case is inline rather than a one-element `Vec`.
#[derive(Clone, Debug)]
enum Times {
    One(i64),
    Many(Vec<i64>),
}

impl Times {
    fn push(&mut self, ts: i64) {
        match self {
            Times::One(a) => *self = Times::Many(vec![*a, ts]),
            Times::Many(v) => v.push(ts),
        }
    }

    fn as_slice(&self) -> &[i64] {
        match self {
            Times::One(a) => std::slice::from_ref(a),
            Times::Many(v) => v,
        }
    }

    /// Removes `ts`; true when nothing is left.
    fn remove(&mut self, ts: i64) -> bool {
        match self {
            Times::One(a) => *a == ts,
            Times::Many(v) => {
                v.retain(|t| *t != ts);
                match v.len() {
                    0 => true,
                    1 => {
                        let a = v[0];
                        *self = Times::One(a);
                        false
                    }
                    _ => false,
                }
            }
        }
    }
}

/// A retained trade, after the condition policy. Its provider reference is in its key
/// ([`OrderKey::id`]): storing it here too was a second copy of the exchange per print.
#[derive(Clone, Debug)]
struct TradeRec {
    price: Price,
    size: u64,
    ohlc: bool,
    volume: bool,
    profile: bool,
    session: SessionId,
}

impl TradeRec {
    fn affects_candles(&self) -> bool {
        self.ohlc || self.volume
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ohlc {
    o: Price,
    h: Price,
    l: Price,
    c: Price,
}

#[derive(Clone, Debug)]
struct Bucket {
    start: i64,
    end: i64,
    session: SessionId,
    ohlc: Option<Ohlc>,
    volume: u64,
    n: u64,
    /// Key of the last trade folded in; a new trade with a greater key folds incrementally,
    /// anything else triggers an exact recompute from the retained trades.
    ///
    /// Boxed, and released (`None`) once the bucket ends before the trade-retention cutoff
    /// ([`ChartEngine::prune`]): no trade can land in such a bucket any more (it is past the
    /// settle window, which the retention exceeds) and no revision can reach it (its prints are
    /// gone), so the key has no reader. Inline it was 48 of the bucket's ~136 bytes in every one
    /// of the ~16M buckets a whole-market day holds; boxed it is 8, and only the buckets inside
    /// the retention window pay for the key itself (2026-10-22, the server memory growth).
    last_key: Option<Box<OrderKey>>,
    final_emitted: bool,
}

impl Bucket {
    fn new(start: i64, end: i64, session: SessionId) -> Self {
        Bucket {
            start,
            end,
            session,
            ohlc: None,
            volume: 0,
            n: 0,
            last_key: None,
            final_emitted: false,
        }
    }

    fn fold(&mut self, key: &OrderKey, rec: &TradeRec) {
        if rec.ohlc {
            let p = rec.price;
            self.ohlc = Some(match self.ohlc {
                None => Ohlc {
                    o: p,
                    h: p,
                    l: p,
                    c: p,
                },
                Some(x) => Ohlc {
                    o: x.o,
                    h: x.h.max(p),
                    l: x.l.min(p),
                    c: p,
                },
            });
        }
        if rec.volume {
            self.volume += rec.size;
            self.n += 1;
        }
        // Reuses the box on every fold: no allocation per print once the bucket has one.
        match &mut self.last_key {
            Some(k) => **k = key.clone(),
            None => self.last_key = Some(Box::new(key.clone())),
        }
    }

    fn recompute(&mut self, trades: &BTreeMap<OrderKey, TradeRec>) {
        self.ohlc = None;
        self.volume = 0;
        self.n = 0;
        self.last_key = None;
        for (k, r) in trades.range(OrderKey::floor(self.start)..OrderKey::floor(self.end)) {
            if r.affects_candles() {
                self.fold(k, r);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.ohlc.is_none() && self.volume == 0
    }

    /// Folds a finer, later bucket of the same interval into this one (a derived timeframe's
    /// merge, in ascending order): exact for OHLC, volume and count. Keeps no trade key: a
    /// derived bucket is rebuilt from its source, never folded per print.
    fn merge(&mut self, b: &Bucket) {
        if let Some(x) = b.ohlc {
            self.ohlc = Some(match self.ohlc {
                None => x,
                Some(m) => Ohlc {
                    o: m.o,
                    h: m.h.max(x.h),
                    l: m.l.min(x.l),
                    c: x.c,
                },
            });
        }
        self.volume += b.volume;
        self.n += b.n;
    }

    fn candle(&self, wm: Option<i64>) -> Option<CandleWire> {
        let x = self.ohlc?;
        Some(CandleWire {
            t: ms(self.start),
            t_ns: self.start,
            o: x.o.to_f64(),
            h: x.h.to_f64(),
            l: x.l.to_f64(),
            c: x.c.to_f64(),
            v: self.volume,
            n: self.n,
            is_final: is_final(self.end, wm),
        })
    }

    fn volume_gap(&self, tf: Timeframe) -> GapWire {
        GapWire {
            t: ms(self.start),
            t_ns: self.start,
            end: ms(self.end),
            end_ns: self.end,
            reason: GapReason::VolumeOnlyTrades,
            v: self.volume,
            intervals: ((self.end - self.start) / tf.nanos()) as u64,
        }
    }
}

/// The schedule a snapshot carries ([`ChartSnapshot::sessions`]): every session of each trading
/// date in `dates` (the retained buckets' session dates, ascending) and of `current`'s date, then
/// of the next trading date after the latest of them. Bounded by the retention: a few dates.
pub fn session_schedule(
    dates: impl Iterator<Item = NaiveDate>,
    current: Option<SessionId>,
) -> Vec<SessionInfo> {
    let mut days: Vec<NaiveDate> = dates.chain(current.map(|s| s.date)).collect();
    days.sort_unstable();
    days.dedup();
    let Some(&last) = days.last() else {
        return Vec::new();
    };
    // The next trading date: no market closes for more than four days in a row.
    if let Some(next) = (1..=10)
        .map(|n| last + chrono::Duration::days(n))
        .find(|d| market_events::session::is_trading_day(*d))
    {
        days.push(next);
    }
    days.into_iter()
        .flat_map(market_events::session::sessions_for)
        .map(|(id, a, e)| SessionInfo {
            id: id.to_string(),
            start: a.millis(),
            start_ns: a.0,
            end: e.millis(),
            end_ns: e.0,
        })
        .collect()
}

fn ms(ns: i64) -> i64 {
    UnixNanos(ns).millis()
}

fn is_final(end: i64, wm: Option<i64>) -> bool {
    wm.is_some_and(|w| w >= end)
}

#[derive(Clone, Debug)]
struct Series {
    tf: Timeframe,
    buckets: VecDeque<Bucket>,
}

/// Per-call context shared by the series operations.
struct Ctx<'a> {
    symbol: &'a str,
    wm: Option<i64>,
    cap: usize,
    bin: Price,
    rows: &'a [ProfileRow],
    /// Whether candle, gap and removal increments are built at all
    /// ([`ChartEngine::apply_revising_with`]): the series' state changes the same either way.
    emit: bool,
}

impl Ctx<'_> {
    fn emit_bucket(&self, tf: Timeframe, b: &Bucket, out: &mut Vec<ChartUpdate>) {
        if !self.emit {
            return;
        }
        let session = b.session.to_string();
        match b.candle(self.wm) {
            Some(candle) => out.push(ChartUpdate::Candle(CandleUpdate {
                symbol: self.symbol.to_string(),
                timeframe: tf,
                session,
                candle,
                profile_bin: self.bin.to_f64(),
                profile: self.rows.to_vec(),
                derived: None,
            })),
            None => out.push(ChartUpdate::Gap(GapUpdate {
                symbol: self.symbol.to_string(),
                timeframe: tf,
                session,
                gap: b.volume_gap(tf),
                profile_bin: self.bin.to_f64(),
                profile: self.rows.to_vec(),
                derived: None,
            })),
        }
    }

    fn emit_remove(
        &self,
        tf: Timeframe,
        start: i64,
        session: SessionId,
        out: &mut Vec<ChartUpdate>,
    ) {
        if !self.emit {
            return;
        }
        out.push(ChartUpdate::Remove(CandleRemove {
            symbol: self.symbol.to_string(),
            timeframe: tf,
            session: session.to_string(),
            t: ms(start),
            t_ns: start,
            profile_bin: self.bin.to_f64(),
            profile: self.rows.to_vec(),
            derived: None,
        }));
    }
}

impl Series {
    /// Marks every ended interval final and emits the candle once with `final: true`.
    fn sweep(&mut self, ctx: &Ctx<'_>, out: &mut Vec<ChartUpdate>) {
        let Some(wm) = ctx.wm else { return };
        let mut idx = Vec::new();
        for (i, b) in self.buckets.iter().enumerate().rev() {
            if b.end > wm {
                continue;
            }
            if b.final_emitted {
                break;
            }
            idx.push(i);
        }
        // Finalization carries no profile change.
        let quiet = Ctx { rows: &[], ..*ctx };
        for i in idx.into_iter().rev() {
            self.buckets[i].final_emitted = true;
            if self.buckets[i].ohlc.is_some() {
                quiet.emit_bucket(self.tf, &self.buckets[i], out);
            }
        }
    }

    /// Inserts a bucket keeping order and the ring cap. Returns its index, or `None` if it is
    /// older than everything retained in a full ring.
    fn insert(&mut self, pos: usize, b: Bucket, cap: usize) -> Option<usize> {
        if self.buckets.len() >= cap && pos == 0 {
            return None;
        }
        self.buckets.insert(pos, b);
        if self.buckets.len() > cap {
            self.buckets.pop_front();
            return Some(pos - 1);
        }
        Some(pos)
    }

    /// Applies one new trade to its interval.
    fn apply(
        &mut self,
        key: &OrderKey,
        rec: &TradeRec,
        trades: &BTreeMap<OrderKey, TradeRec>,
        ctx: &Ctx<'_>,
        out: &mut Vec<ChartUpdate>,
    ) {
        let tf = self.tf;
        let start = tf.start_of(UnixNanos(key.ts)).0;
        let i = match self.buckets.binary_search_by_key(&start, |b| b.start) {
            Ok(i) => i,
            Err(pos) => {
                if pos == self.buckets.len()
                    && let Some(prev) = self.buckets.back()
                    && prev.session == rec.session
                    && prev.end < start
                {
                    out.push(ChartUpdate::Gap(GapUpdate {
                        symbol: ctx.symbol.to_string(),
                        timeframe: tf,
                        session: rec.session.to_string(),
                        gap: GapWire {
                            t: ms(prev.end),
                            t_ns: prev.end,
                            end: ms(start),
                            end_ns: start,
                            reason: GapReason::NoTrades,
                            v: 0,
                            intervals: ((start - prev.end) / tf.nanos()) as u64,
                        },
                        profile_bin: ctx.bin.to_f64(),
                        profile: Vec::new(),
                        derived: None,
                    }));
                }
                match self.insert(
                    pos,
                    Bucket::new(start, start + tf.nanos(), rec.session),
                    ring_cap(ctx.cap, tf),
                ) {
                    Some(i) => i,
                    None => return,
                }
            }
        };
        let b = &mut self.buckets[i];
        if b.last_key.as_deref().is_none_or(|lk| key > lk) {
            b.fold(key, rec);
        } else {
            b.recompute(trades);
        }
        b.final_emitted = is_final(b.end, ctx.wm);
        ctx.emit_bucket(tf, &self.buckets[i], out);
    }

    /// Recomputes the interval containing `ts` from retained trades (after a cancel/correction)
    /// and emits what changed.
    fn refresh(
        &mut self,
        ts: i64,
        session: SessionId,
        trades: &BTreeMap<OrderKey, TradeRec>,
        ctx: &Ctx<'_>,
        out: &mut Vec<ChartUpdate>,
    ) {
        let tf = self.tf;
        let start = tf.start_of(UnixNanos(ts)).0;
        match self.buckets.binary_search_by_key(&start, |b| b.start) {
            Ok(i) => {
                let had_candle = self.buckets[i].ohlc.is_some();
                let b = &mut self.buckets[i];
                b.recompute(trades);
                b.final_emitted = is_final(b.end, ctx.wm);
                if b.is_empty() {
                    let b = self.buckets.remove(i).expect("index from search");
                    ctx.emit_remove(tf, b.start, b.session, out);
                } else {
                    if had_candle && self.buckets[i].ohlc.is_none() {
                        ctx.emit_remove(tf, start, session, out);
                    }
                    ctx.emit_bucket(tf, &self.buckets[i], out);
                }
            }
            Err(pos) => {
                let mut b = Bucket::new(start, start + tf.nanos(), session);
                b.recompute(trades);
                if b.is_empty() {
                    return;
                }
                b.final_emitted = is_final(b.end, ctx.wm);
                if let Some(i) = self.insert(pos, b, ring_cap(ctx.cap, tf)) {
                    ctx.emit_bucket(tf, &self.buckets[i], out);
                }
            }
        }
    }
}

impl Series {
    /// Rebuilds this derived series' interval containing `ts` (of `session`) from `src`, the
    /// next finer series ([`Timeframe::derived`]), and emits what changed: the merged candle (or
    /// volume-only gap), its removal when `src` has nothing left there, and a `NoTrades` gap
    /// marker when a new interval opens after a hole, as [`Series::apply`] and
    /// [`Series::refresh`] do for a trade-built series. `src`'s intervals never straddle a
    /// session boundary, so each lies wholly inside one of these.
    fn derive(
        &mut self,
        src: &Series,
        ts: i64,
        session: SessionId,
        ctx: &Ctx<'_>,
        out: &mut Vec<ChartUpdate>,
    ) {
        let tf = self.tf;
        let start = tf.start_of(UnixNanos(ts)).0;
        let end = tf.end_of(UnixNanos(ts)).0;
        let from = src.buckets.partition_point(|b| b.start < start);
        let to = src.buckets.partition_point(|b| b.start < end);
        let mut merged = Bucket::new(start, end, session);
        for b in src.buckets.range(from..to) {
            merged.merge(b);
        }
        merged.final_emitted = is_final(end, ctx.wm);
        match self.buckets.binary_search_by_key(&start, |b| b.start) {
            Ok(i) => {
                let had_candle = self.buckets[i].ohlc.is_some();
                if merged.is_empty() {
                    let b = self.buckets.remove(i).expect("index from search");
                    ctx.emit_remove(tf, b.start, b.session, out);
                    return;
                }
                self.buckets[i] = merged;
                if had_candle && self.buckets[i].ohlc.is_none() {
                    ctx.emit_remove(tf, start, session, out);
                }
                ctx.emit_bucket(tf, &self.buckets[i], out);
            }
            Err(pos) => {
                if merged.is_empty() {
                    return;
                }
                if pos == self.buckets.len()
                    && let Some(prev) = self.buckets.back()
                    && prev.session == session
                    && prev.end < start
                {
                    out.push(ChartUpdate::Gap(GapUpdate {
                        symbol: ctx.symbol.to_string(),
                        timeframe: tf,
                        session: session.to_string(),
                        gap: GapWire {
                            t: ms(prev.end),
                            t_ns: prev.end,
                            end: ms(start),
                            end_ns: start,
                            reason: GapReason::NoTrades,
                            v: 0,
                            intervals: ((start - prev.end) / tf.nanos()) as u64,
                        },
                        profile_bin: ctx.bin.to_f64(),
                        profile: Vec::new(),
                        derived: None,
                    }));
                }
                if let Some(i) = self.insert(pos, merged, ring_cap(ctx.cap, tf)) {
                    ctx.emit_bucket(tf, &self.buckets[i], out);
                }
            }
        }
    }
}

/// Which series of a symbol is derived from which (indices into `SymbolState::series`, which
/// follows the sorted configured timeframes): `(source, derived)`.
type Derivation = Option<(usize, usize)>;

/// Whether series `i` is built from trades (not the derived one).
fn trade_built(d: Derivation, i: usize) -> bool {
    d.is_none_or(|(_, dst)| dst != i)
}

/// Runs [`Series::derive`] for the configured derivation, if any.
fn derive_series(
    series: &mut [Series],
    d: Derivation,
    ts: i64,
    session: SessionId,
    ctx: &Ctx<'_>,
    out: &mut Vec<ChartUpdate>,
) {
    let Some((src, dst)) = d else { return };
    let (lo, hi) = series.split_at_mut(dst);
    hi[0].derive(&lo[src], ts, session, ctx, out);
}

/// A trading halt, from a `Halt` status to its `Resume`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HaltRec {
    start: i64,
    end: Option<i64>,
    reason: String,
    code: String,
    /// An open LULD pause whose five minutes passed on the clock with no resume.
    extended: bool,
}

impl HaltRec {
    fn open_pause(&self) -> bool {
        self.end.is_none() && pause::is_luld_pause(&self.reason, self.start)
    }

    fn wire(&self) -> HaltWire {
        let open = self.open_pause();
        HaltWire {
            start: ms(self.start),
            start_ns: self.start,
            end: self.end.map(ms),
            end_ns: self.end,
            reason: self.reason.clone(),
            code: self.code.clone(),
            reopen_est: (open && !self.extended)
                .then(|| pause::reopen_est(&self.reason, self.start).map(ms))
                .flatten(),
            extended: open.then_some(self.extended),
        }
    }
}

fn luld_wire(p: &LuldPoint) -> LuldWire {
    LuldWire {
        t: ms(p.t),
        t_ns: p.t,
        reference: p.reference.map(Price::to_f64),
        up: p.up.map(Price::to_f64),
        down: p.down.map(Price::to_f64),
    }
}

fn luld_updates(symbol: &str, points: Vec<LuldPoint>, out: &mut Vec<ChartUpdate>) {
    out.extend(points.iter().map(|p| {
        ChartUpdate::Luld(LuldUpdate {
            symbol: symbol.to_string(),
            point: luld_wire(p),
        })
    }));
}

#[derive(Clone, Debug)]
struct SymbolState {
    symbol: String,
    /// Latest execution time among accepted trades.
    own_wm: Option<i64>,
    max_key: Option<OrderKey>,
    current_session: Option<SessionId>,
    trades: BTreeMap<OrderKey, TradeRec>,
    /// Provider reference → the retained prints carrying it. Usually one; on venue `D` several
    /// TRFs reuse ids, so a correction or cancel resolves among them ([`TradeRef::resolve`]).
    index: HashMap<IdKey, Times>,
    series: Vec<Series>,
    profiles: BTreeMap<SessionId, TickProfile>,
    /// Volume-counted prints the profile leaves out (volume-only for a condition other than an
    /// odd lot: the profile counts what moves the chart's OHLC plus odd lots), per session. Sparse:
    /// together with `profiles` it is every volume-counted share, the key-levels research's
    /// volume profile ([`ChartEngine::day_volume`]).
    vol_extra: BTreeMap<SessionId, TickProfile>,
    /// The first volume-counted print (size > 0) of the latest trading date's 04:00-20:00
    /// sessions by execution time, `(date, ns, price)`: it sets the research profile's bin width.
    vol_first: Option<(NaiveDate, i64, Price)>,
    quality: BTreeMap<Option<SessionId>, DataQuality>,
    /// The finalization deadline currently queued in the engine's heap.
    scheduled: Option<i64>,
    /// In the engine's queue of symbols whose earlier date is due to go (`drain_prior_drops`).
    drop_queued: bool,
    /// Retained halts, ascending by start; at most the last one is open.
    halts: Vec<HaltRec>,
    /// LULD bands of the latest regular session the symbol traded in.
    luld: Option<LuldState>,
    /// The first price-qualifying print of the latest trading date (any session), in arrival
    /// order like the quotes board's: the LULD model checks the previous close's share basis
    /// against it ([`crate::luld::other_share_basis`]).
    day_first: Option<(NaiveDate, Price)>,
    /// The regular open (epoch ns) of a trading date, cached for [`Self::drop_prior_dates`].
    open_of: Option<(SessionId, i64)>,
    /// The trade-retention cutoff up to which buckets' last keys have been released.
    released_through: i64,
}

impl SymbolState {
    fn q(&mut self, session: Option<SessionId>) -> &mut DataQuality {
        self.quality.entry(session).or_default()
    }

    /// The retained print a correction or cancel names (docs/architecture/trade-identity.md).
    fn resolve(&self, r: &TradeRef) -> Resolution<OrderKey> {
        let id = IdKey::of(&r.id);
        let times = self.index.get(&id).map_or(&[][..], Times::as_slice);
        // A print below the cutoff is released even while it waits to be popped (`prune`).
        let held = times
            .iter()
            .filter(|&&ts| ts >= self.released_through)
            .filter_map(|&ts| {
                let k = OrderKey::with_id(ts, &id);
                let rec = self.trades.get(&k)?;
                Some((k, rec.price, rec.size))
            });
        r.resolve(held)
    }

    /// Drops every interval of a trading date older than the symbol's latest one, once the latest
    /// date's regular session has opened (`wm` at or past 09:30 ET of it).
    ///
    /// Why (2026-10-22): the rings are sized in intervals (4,000 per timeframe), not dates, so
    /// they held one day of 15 s candles but two of 30 s, four of 1 m and twenty of 5 m. An
    /// engine that started before the open loads yesterday's whole session (`crate::history` in
    /// the server, so the dashboard has something to show pre-market) and then kept nearly all of
    /// it beside today's, all day: on a whole-market tape a day of candles is several GB, and it
    /// was a large part of the server growing to ~24 GB. After the open nothing needs it — a
    /// server restarted after 09:30 never loads the previous day at all, the day line and key
    /// levels read the latest date, and the previous close comes from the closes file — so this
    /// makes a long-running engine hold what a restarted one does. Before the open the previous
    /// session stays, exactly as before.
    /// Whether [`Self::drop_prior_dates`] would drop something now. Reads only the newest and
    /// the oldest bucket of each series, which every deadline reads anyway (warm memory).
    fn prior_dates_due(&mut self, wm: i64) -> bool {
        let Some(newest) = self
            .series
            .iter()
            .filter_map(|s| s.buckets.back().map(|b| b.session.date))
            .max()
        else {
            return false;
        };
        if !self
            .series
            .iter()
            .any(|s| s.buckets.front().is_some_and(|b| b.session.date < newest))
        {
            return false;
        }
        let open = match self.open_of {
            Some((s, t)) if s.date == newest => t,
            _ => {
                let regular = SessionId::new(newest, SessionKind::Regular);
                let Some((t, _)) = regular.bounds() else {
                    return false;
                };
                self.open_of = Some((regular, t.0));
                t.0
            }
        };
        wm >= open
    }

    fn drop_prior_dates(&mut self, wm: i64) {
        let newest = self
            .series
            .iter()
            .filter_map(|s| s.buckets.back().map(|b| b.session.date))
            .max();
        let Some(newest) = newest else { return };
        let stale = self
            .series
            .iter()
            .any(|s| s.buckets.front().is_some_and(|b| b.session.date < newest));
        if !stale {
            return;
        }
        // One time-zone conversion per symbol and date, not per print while it waits for 09:30.
        let open = match self.open_of {
            Some((s, t)) if s.date == newest => t,
            _ => {
                let regular = SessionId::new(newest, SessionKind::Regular);
                let Some((t, _)) = regular.bounds() else {
                    return;
                };
                self.open_of = Some((regular, t.0));
                t.0
            }
        };
        if wm < open {
            return;
        }
        // Detach, don't free: at 09:30 every symbol does this in the same clock advance, under
        // the server's core lock, and freeing a whole-market day of buckets in place stalled the
        // live ingest for seconds (crate::deferred_drop). `split_off` copies only today's buckets
        // (premarket, so far) into a right-sized ring, which also gives back the buffer the ring
        // had grown to for both days; the earlier date's buckets leave whole with the old buffer.
        let mut old_buckets = Vec::new();
        for s in &mut self.series {
            // A binary search, not a scan from the front: the earlier date's buckets are memory
            // nothing has read since they were built (a whole day, restored at a restart the
            // evening before), and reading each one's date to find the boundary was the open's
            // cost on the VPS: 27.6 s inside this clock advance on 2026-11-24, ~9M buckets
            // walked under the core lock while the same work took 0.16 s on a host whose memory
            // was warm. The rings are in time order, so this reads ~13 buckets per series; the
            // ones it skips are next touched by the background thread that frees them.
            let k = s.buckets.partition_point(|b| b.session.date < newest);
            if k == 0 {
                continue;
            }
            let today = s.buckets.split_off(k);
            old_buckets.push(std::mem::replace(&mut s.buckets, today));
        }
        // Keys order by date first, so this keeps exactly what `retain(date >= newest)` kept.
        let old_profiles = match self.profiles.keys().find(|k| k.date >= newest).copied() {
            Some(first) => {
                let keep = self.profiles.split_off(&first);
                std::mem::replace(&mut self.profiles, keep)
            }
            None => std::mem::take(&mut self.profiles),
        };
        crate::deferred_drop::later((old_buckets, old_profiles));
        self.prune_vol_extra();
    }

    /// `vol_extra` follows `profiles`: nothing older than the oldest retained profile (sparse, so
    /// freed in place).
    fn prune_vol_extra(&mut self) {
        match self.profiles.keys().next().copied() {
            Some(first) => {
                if self.vol_extra.keys().next().is_some_and(|k| *k < first) {
                    self.vol_extra = self.vol_extra.split_off(&first);
                }
            }
            None => self.vol_extra.clear(),
        }
    }

    /// A volume-counted print (size > 0) was applied: the research profile's extra prints and
    /// the date's first volume print (by execution time, 04:00-20:00 sessions only).
    fn note_volume(&mut self, session: SessionId, ts: i64, rec: &TradeRec) {
        if !rec.profile {
            self.vol_extra
                .entry(session)
                .or_default()
                .add(rec.price, rec.size);
        }
        if session.kind == SessionKind::Overnight {
            return;
        }
        let replace = match self.vol_first {
            None => true,
            Some((d, t, _)) => session.date > d || (session.date == d && ts < t),
        };
        if replace {
            self.vol_first = Some((session.date, ts, rec.price));
        }
    }

    /// Pops up to `n` of the oldest prints that are already released (below `released_through`).
    fn release(&mut self, n: usize) {
        for _ in 0..n {
            match self.trades.first_key_value() {
                Some((k, _)) if k.ts < self.released_through => {
                    let (k, _) = self.trades.pop_first().expect("non-empty");
                    self.index_remove(&k);
                }
                _ => break,
            }
        }
    }

    fn index_add(&mut self, key: &OrderKey) {
        match self.index.entry(key.id()) {
            std::collections::hash_map::Entry::Occupied(mut e) => e.get_mut().push(key.ts),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Times::One(key.ts));
            }
        }
    }

    fn index_remove(&mut self, key: &OrderKey) {
        let id = key.id();
        if let Some(times) = self.index.get_mut(&id)
            && times.remove(key.ts)
        {
            self.index.remove(&id);
        }
    }

    /// The newest OHLC-qualifying print of `session`'s trading date ([`Revision::last`]). Trades are
    /// keyed by execution time, so the walk from the newest stops at the first older date; it
    /// runs only for a correction or cancel, never per print.
    /// The date's highest OHLC-qualifying price from what is retained, and whether that
    /// retention reaches the date's first candle ([`Revision::day_high`]).
    fn high_of(&self, session: SessionId) -> Option<DayHigh> {
        let date = session.date;
        let mut high: Option<Price> = None;
        for (k, r) in self.trades.range(..) {
            // Released prints still waiting to be popped (`prune`) are not retained any more.
            if k.ts < self.released_through {
                continue;
            }
            if r.session.date == date && r.ohlc {
                high = Some(high.map_or(r.price, |h: Price| h.max(r.price)));
            }
        }
        // The base timeframe's candles of the date: they outlive the individual prints, so they
        // are what says whether the retention still covers the date's start.
        let base = self.base_series();
        let mut first_retained: Option<i64> = None;
        if let Some(base) = base {
            for b in base.buckets.iter().filter(|b| b.session.date == date) {
                first_retained = Some(first_retained.map_or(b.start, |x: i64| x.min(b.start)));
                if let Some(o) = b.ohlc {
                    high = Some(high.map_or(o.h, |h: Price| h.max(o.h)));
                }
            }
        }
        // The retention covers the date only if a candle of it starts at or before the date's
        // first session. Nothing of the date retained: no answer at all.
        let starts_at = market_events::session::sessions_for(date)
            .first()
            .map(|s| s.1.nanos());
        let complete = match (first_retained, starts_at) {
            (Some(f), Some(s)) => f <= s,
            _ => false,
        };
        high.map(|price| DayHigh { price, complete })
    }

    fn last_print_of(&self, session: SessionId) -> Option<(Price, UnixNanos)> {
        let date = session.date;
        for (k, r) in self.trades.iter().rev() {
            // From here back every print is released (`prune` pops the oldest first).
            if r.session.date < date || k.ts < self.released_through {
                break;
            }
            if r.session.date == date && r.ohlc {
                return Some((r.price, UnixNanos(k.ts)));
            }
        }
        // None retained: the base timeframe's latest candle of that date still holds its close.
        let base = self.base_series()?;
        base.buckets
            .iter()
            .rev()
            .filter(|b| b.session.date == date)
            .find_map(|b| b.ohlc.map(|x| (x.c, UnixNanos(b.start))))
    }

    /// The finest series that is not [`Timeframe::display_only`] (15 s by default), else the
    /// finest: the date's base candles for [`Self::high_of`] and [`Self::last_print_of`]. Kept off
    /// 10 s on purpose, so their answers (and `complete`) are exactly what they were before it.
    fn base_series(&self) -> Option<&Series> {
        self.series
            .iter()
            .filter(|s| !s.tf.display_only())
            .min_by_key(|s| s.tf.nanos())
            .or_else(|| self.series.iter().min_by_key(|s| s.tf.nanos()))
    }

    fn next_deadline(&self) -> Option<i64> {
        let candles = self
            .series
            .iter()
            .filter_map(|s| s.buckets.back().filter(|b| !b.final_emitted).map(|b| b.end))
            .min();
        let luld = self.luld.as_ref().and_then(LuldState::next_deadline);
        candles.into_iter().chain(luld).min()
    }

    fn halted(&self) -> bool {
        self.halts.last().is_some_and(|h| h.end.is_none())
    }

    /// LULD for one accepted trade: a regular-session print while not halted goes to the model
    /// (a price-qualifying one feeds the reference; the listing venue's opening print, eligible
    /// or not, can set it); any other print only moves LULD time forward (so a print after the
    /// close ends the bands even if the clock has not got there yet). A new regular session's
    /// state asks `inputs` for the previous close and listing venue once.
    fn luld_trade(
        &mut self,
        t: &Trade,
        rec: &TradeRec,
        inputs: Option<&dyn LuldInputs>,
    ) -> Vec<LuldPoint> {
        let mut pts = Vec::new();
        let ts = t.event_ts.0;
        if rec.ohlc && self.day_first.is_none_or(|(d, _)| rec.session.date > d) {
            self.day_first = Some((rec.session.date, rec.price));
        }
        let regular = rec.session.kind == SessionKind::Regular;
        if regular && !self.halted() {
            if self.luld.as_ref().is_none_or(|l| l.session < rec.session)
                && let Some((open, close)) = rec.session.bounds()
            {
                let params = inputs
                    .map(|i| i.params(&self.symbol, rec.session.date))
                    .unwrap_or_default();
                let first = self
                    .day_first
                    .filter(|(d, _)| *d == rec.session.date)
                    .map(|(_, p)| p);
                self.luld = Some(LuldState::new(rec.session, open.0, close.0, params, first));
            }
            if let Some(l) = self.luld.as_mut().filter(|l| l.session == rec.session) {
                let print = Print {
                    ts,
                    price: rec.price,
                    eligible: rec.ohlc,
                    exchange: &t.exchange,
                    conditions: &t.conditions,
                };
                l.on_print(print, &mut pts);
                return pts;
            }
        }
        if let Some(l) = self.luld.as_mut() {
            l.advance(ts, true, &mut pts);
        }
        pts
    }

    fn profile_rows(&self, session: SessionId, bin: Price, prices: &[Price]) -> Vec<ProfileRow> {
        let mut bins: Vec<Price> = prices.iter().map(|p| p.floor_to(bin)).collect();
        bins.sort();
        bins.dedup();
        let prof = self.profiles.get(&session);
        bins.into_iter()
            .map(|b| ProfileRow {
                p: b.to_f64(),
                v: prof.map_or(0, |pr| pr.bin_total(bin, b)),
            })
            .collect()
    }
}

/// The chart engine: incremental per-symbol candles for every configured timeframe, gap markers,
/// session volume profiles and data-quality counters. Single-threaded and event-driven: no task,
/// thread or timer per symbol. See the crate docs for every policy.
#[derive(Clone, Debug)]
pub struct ChartEngine {
    cfg: EngineConfig,
    /// The finest timeframe the policies are measured on (the settle window): the finest
    /// configured one that is not [`Timeframe::display_only`].
    base_tf: Timeframe,
    /// The largest trade-built timeframe: retention and pruning align to it. A derived one
    /// ([`Timeframe::derived`]) keeps no trades, so it does not count.
    max_tf: Timeframe,
    derivation: Derivation,
    retention: i64,
    clock: Option<i64>,
    symbols: HashMap<String, SymbolState>,
    /// Min-heap of (interval end, symbol) so `advance_clock` touches only symbols with an
    /// interval to finalize, never every symbol.
    pending: BinaryHeap<Reverse<(i64, String)>>,
    /// Symbols whose earlier trading date is due to go, oldest first; drained a few per clock
    /// advance (`drain_prior_drops`), after the open's flood.
    drop_queue: VecDeque<String>,
    /// The previous closes and listing venues the LULD model needs (`None`: the model falls back
    /// to the first reference and any venue's official open; see [`crate::luld`]).
    luld_inputs: Option<Arc<dyn LuldInputs>>,
    /// Open LULD pauses and when each counts as extended ([`crate::pause`]), checked on every
    /// clock advance. A handful at most; an entry whose pause has resumed is simply dropped.
    pauses: Vec<(i64, String)>,
}

impl Default for ChartEngine {
    fn default() -> Self {
        ChartEngine::new(EngineConfig::default()).expect("default config is valid")
    }
}

impl ChartEngine {
    pub fn new(mut cfg: EngineConfig) -> Result<Self, String> {
        cfg.validate()?;
        cfg.timeframes.sort();
        let tfs = &cfg.timeframes;
        let base_tf = tfs
            .iter()
            .copied()
            .find(|t| !t.display_only())
            .unwrap_or(tfs[0]);
        // A derived timeframe needs a finer one to derive from; alone it is built from trades.
        let derivation = tfs
            .iter()
            .position(|t| t.derived())
            .filter(|&i| i > 0)
            .map(|i| (i - 1, i));
        let max_tf = tfs
            .iter()
            .enumerate()
            .filter(|(i, _)| trade_built(derivation, *i))
            .map(|(_, t)| *t)
            .next_back()
            .expect("validated non-empty");
        let retention = cfg.retention_ns.max(max_tf.nanos() + cfg.settle_window_ns);
        Ok(ChartEngine {
            cfg,
            base_tf,
            max_tf,
            derivation,
            retention,
            clock: None,
            symbols: HashMap::new(),
            pending: BinaryHeap::new(),
            drop_queue: VecDeque::new(),
            luld_inputs: None,
            pauses: Vec::new(),
        })
    }

    /// Sets where the LULD model gets each symbol's previous close and listing venue. Read when a
    /// symbol's regular session first trades, so it applies from the next session a symbol
    /// starts; set it before feeding. An engine whose symbols are adopted into another
    /// ([`Self::adopt_symbol`]) needs the same inputs, or the adopted bands differ.
    pub fn set_luld_inputs(&mut self, inputs: Option<Arc<dyn LuldInputs>>) {
        self.luld_inputs = inputs;
    }

    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    /// The latest value passed to [`Self::advance_clock`].
    pub fn clock(&self) -> Option<UnixNanos> {
        self.clock.map(UnixNanos)
    }

    /// The symbol's watermark: the later of its newest accepted trade and the clock.
    pub fn watermark(&self, symbol: &str) -> Option<UnixNanos> {
        let st = self.symbols.get(symbol)?;
        st.own_wm.max(self.clock).map(UnixNanos)
    }

    pub fn symbols(&self) -> impl Iterator<Item = &str> {
        self.symbols.keys().map(String::as_str)
    }

    /// Applies one normalized event and returns the increments it caused, in order: the tape row,
    /// then per timeframe (ascending) any finalized candles, a gap marker if a new interval opened
    /// after a hole, the touched candle, and any LULD band change. A symbol's `Halt`/`Resume`
    /// status produces `chart.halt` (and a LULD null point at a halt); quotes and every other
    /// status produce nothing.
    pub fn apply(&mut self, event: &MarketEvent) -> Vec<ChartUpdate> {
        self.apply_revising(event).0
    }

    /// [`ChartEngine::apply`], plus the [`Revision`] when the event is a correction or cancel the
    /// engine applied. The updates are identical; the revision is the engine's own account of
    /// which print it removed or replaced, so a running tally can follow it exactly (a correction
    /// or cancel carries the original's price and size, but what the engine had counted the print
    /// for, and whether it still held it, is only known here).
    pub fn apply_revising(&mut self, event: &MarketEvent) -> (Vec<ChartUpdate>, Option<Revision>) {
        self.apply_revising_with(event, true)
    }

    /// [`ChartEngine::apply_revising`], building a print's candle, gap and removal increments
    /// only when `candles` (the tape row, halts and LULD points always): a caller that would drop
    /// a symbol's candle increments unread skips building them (low-latency program,
    /// 2026-12-01: building every timeframe's candle, its session name and a copy of its volume
    /// profile for every print of the whole market was 16 % of the live ingest at the
    /// 2026-11-25 close, and the server kept them only for symbols a chart shows). The engine's
    /// state, and so every later snapshot and increment, is the same either way. Corrections and
    /// cancels always build theirs (rare).
    pub fn apply_revising_with(
        &mut self,
        event: &MarketEvent,
        candles: bool,
    ) -> (Vec<ChartUpdate>, Option<Revision>) {
        match event {
            MarketEvent::Trade(t) => (self.apply_trade(t, candles), None),
            MarketEvent::Correction(c) => self.apply_correction(c),
            MarketEvent::Cancel(c) => self.apply_cancel(c),
            MarketEvent::Status(s) => (self.apply_status(s), None),
            MarketEvent::Quote(_) => (Vec::new(), None),
        }
    }

    /// Halts (docs/architecture/halts-luld-fills.md section 1). A `Halt` opens a halt at its
    /// `event_ts` and a `Resume` closes the open one; a second `Halt` while halted and a `Resume`
    /// with nothing open are ignored and counted (`haltsUnmatched`). Market-wide statuses and
    /// every other kind change nothing.
    fn apply_status(&mut self, s: &Status) -> Vec<ChartUpdate> {
        let Some(symbol) = s.symbol.as_deref() else {
            return Vec::new();
        };
        if !matches!(s.kind, StatusKind::Halt | StatusKind::Resume) {
            return Vec::new();
        }
        let st = Self::state(&mut self.symbols, &self.cfg, symbol);
        let ts = s.event_ts.0;
        let mut out = Vec::new();
        match (s.kind, st.halted()) {
            (StatusKind::Halt, false) => {
                let halt = HaltRec {
                    start: ts,
                    end: None,
                    reason: s.reason.clone(),
                    code: s.code.clone(),
                    extended: false,
                };
                if halt.open_pause() {
                    self.pauses
                        .push((pause::extended_at(ts), symbol.to_string()));
                }
                out.push(ChartUpdate::Halt(HaltUpdate {
                    symbol: symbol.to_string(),
                    halt: halt.wire(),
                }));
                st.halts.push(halt);
                let mut pts = Vec::new();
                if let Some(l) = st.luld.as_mut() {
                    l.on_halt(ts, &mut pts);
                }
                luld_updates(symbol, pts, &mut out);
            }
            (StatusKind::Resume, true) => {
                let h = st.halts.last_mut().expect("halted means an open halt");
                h.end = Some(ts.max(h.start));
                out.push(ChartUpdate::Halt(HaltUpdate {
                    symbol: symbol.to_string(),
                    halt: h.wire(),
                }));
            }
            _ => st.q(classify(s.event_ts)).halts_unmatched += 1,
        }
        Self::reschedule(&mut self.pending, st);
        out
    }

    /// Moves `symbol`'s whole state out of `other` into this engine (replacing any it had), then
    /// finalizes whatever this engine's clock has already passed. `other` must have this
    /// engine's configuration and should have been fed only that symbol's events, with the same
    /// marks the live ingest emitted before each (`floor_1s` of its delivery time): the engine
    /// keeps no state across symbols but the clock, and a symbol's late/out-of-order decisions
    /// depend only on the clock at its own events, so the adopted state is the one this engine
    /// would have built from the same events in the market-wide order (tested). This is how the
    /// live market loads one symbol's day from the archive while the rest of the market streams.
    /// Returns the finalization's updates; callers that re-snapshot the symbol can drop them.
    pub fn adopt_symbol(&mut self, other: &mut ChartEngine, symbol: &str) -> Vec<ChartUpdate> {
        let Some(mut st) = other.symbols.remove(symbol) else {
            return Vec::new();
        };
        st.scheduled = None;
        // Queued in `other`'s drop queue, if anywhere: this engine queues it at its next prune.
        st.drop_queued = false;
        Self::reschedule(&mut self.pending, &mut st);
        if let Some(h) = st.halts.last().filter(|h| h.open_pause() && !h.extended) {
            self.pauses
                .push((pause::extended_at(h.start), symbol.to_string()));
        }
        self.symbols.insert(symbol.to_string(), st);
        match self.clock {
            Some(c) => self.advance_clock(UnixNanos(c)),
            None => {
                self.clock = other.clock;
                Vec::new()
            }
        }
    }

    /// Drops a symbol's state (the live market reloading it from the archive).
    pub fn remove_symbol(&mut self, symbol: &str) -> bool {
        self.symbols.remove(symbol).is_some()
    }

    /// Moves the clock forward (never back) and finalizes every interval that has ended, so a
    /// symbol that stops trading still gets its last candle marked final. Cost is proportional to
    /// the number of symbols with an interval ending before `now`.
    pub fn advance_clock(&mut self, now: UnixNanos) -> Vec<ChartUpdate> {
        let now = now.0;
        self.clock = Some(self.clock.map_or(now, |c| c.max(now)));
        let mut out = Vec::new();
        self.extend_pauses(now, &mut out);
        while let Some(Reverse((end, _))) = self.pending.peek()
            && *end <= now
        {
            let Some(Reverse((end, sym))) = self.pending.pop() else {
                break;
            };
            let Some(st) = self.symbols.get_mut(&sym) else {
                continue;
            };
            // Only the entry the symbol is scheduled at does the work. `reschedule` pushes a new
            // entry whenever the next deadline moves (a print opening a new interval does) and
            // leaves the old one in the heap, so at a boundary where every timeframe closes the
            // heap held several entries per symbol and each ran the full pass: 83,068 at 11:00
            // against ~37,800 at a 5-minute boundary for ~13,700 symbols (2026-11-23 bench), which
            // made the hour cost twice a 5-minute boundary (1.8 s under the core lock in
            // production at 10:00 on 2026-11-24). A stale entry is safe to drop: while
            // `scheduled` is `Some(x)` an entry for `x` is in the heap (`reschedule` pushes it),
            // and once it is `None` the symbol has nothing due.
            if st.scheduled != Some(end) {
                continue;
            }
            st.scheduled = None;
            let wm = st.own_wm.max(self.clock);
            let ctx = Ctx {
                symbol: &st.symbol,
                wm,
                cap: self.cfg.max_intervals_per_timeframe,
                bin: self.cfg.profile_bin,
                rows: &[],
                emit: true,
            };
            for s in &mut st.series {
                s.sweep(&ctx, &mut out);
            }
            let mut pts = Vec::new();
            if let Some(l) = st.luld.as_mut() {
                l.advance(now, true, &mut pts);
            }
            luld_updates(&st.symbol, pts, &mut out);
            Self::reschedule(&mut self.pending, st);
            let due = Self::prune(
                st,
                wm,
                self.retention,
                self.max_tf,
                self.cfg.sessions_retained,
                self.cfg.drop_prior_dates_at_open,
            );
            if due && !st.drop_queued {
                st.drop_queued = true;
                self.drop_queue.push_back(st.symbol.clone());
            }
        }
        self.drain_prior_drops(now);
        out
    }

    /// The open LULD pauses whose five minutes ran out with no resume: marked extended, one
    /// `chart.halt` each. It is the clock that says so; the status feed sends nothing.
    fn extend_pauses(&mut self, now: i64, out: &mut Vec<ChartUpdate>) {
        if self.pauses.iter().all(|(due, _)| *due > now) {
            return;
        }
        let symbols = &mut self.symbols;
        self.pauses.retain(|(due, symbol)| {
            if *due > now {
                return true;
            }
            // The entry may be of an earlier pause: only an open one that is itself due counts.
            if let Some(h) = symbols.get_mut(symbol).and_then(|st| st.halts.last_mut())
                && h.open_pause()
                && !h.extended
                && pause::extended_at(h.start) <= now
            {
                h.extended = true;
                out.push(ChartUpdate::Halt(HaltUpdate {
                    symbol: symbol.clone(),
                    halt: h.wire(),
                }));
            }
            false
        });
    }

    /// Drops the earlier trading date of up to [`PRIOR_DROPS_PER_ADVANCE`] queued symbols, once
    /// `now` is [`PRIOR_DROPS_AFTER_OPEN`] past the open that made them due.
    ///
    /// At 09:30 every symbol's earlier date becomes due in the same clock advance. Dropping them
    /// all there held the server's core lock for 27.6 s on 2026-11-24 (production, after a
    /// restart the evening before restored the previous day): that day was memory nothing had
    /// read all night, and a whole market of it had to be read back in to find the date boundary
    /// and copy today's buckets out. Replayed with that memory pushed out to swap, the advance
    /// took 13.1 s (binary search alone: 7.6 s) against 0.16 s when warm. So they are queued, and
    /// drained a few per advance after the open's flood is over; until a symbol's turn its earlier
    /// date simply stays, as it does all pre-market, which every reader already handles (the 1h
    /// chart's earlier sessions start before the engine's first date: `prior_sessions::prepend`).
    fn drain_prior_drops(&mut self, now: i64) {
        for _ in 0..PRIOR_DROPS_PER_ADVANCE {
            let Some(sym) = self.drop_queue.front() else {
                break;
            };
            let st = self.symbols.get_mut(sym);
            // Queued in the order their opens passed, so one that must wait ends the pass.
            if st
                .as_ref()
                .and_then(|st| st.open_of)
                .is_some_and(|(_, open)| now < open + PRIOR_DROPS_AFTER_OPEN)
            {
                break;
            }
            if let Some(st) = st {
                st.drop_queued = false;
                if let Some(wm) = st.own_wm.max(self.clock) {
                    st.drop_prior_dates(wm);
                }
            }
            self.drop_queue.pop_front();
        }
    }

    fn reschedule(pending: &mut BinaryHeap<Reverse<(i64, String)>>, st: &mut SymbolState) {
        if let Some(next) = st.next_deadline()
            && st.scheduled != Some(next)
        {
            st.scheduled = Some(next);
            pending.push(Reverse((next, st.symbol.clone())));
        }
    }

    fn state<'a>(
        symbols: &'a mut HashMap<String, SymbolState>,
        cfg: &EngineConfig,
        symbol: &str,
    ) -> &'a mut SymbolState {
        symbols
            .entry(symbol.to_string())
            .or_insert_with(|| SymbolState {
                symbol: symbol.to_string(),
                own_wm: None,
                max_key: None,
                current_session: None,
                trades: BTreeMap::new(),
                index: HashMap::new(),
                series: cfg
                    .timeframes
                    .iter()
                    .map(|&tf| Series {
                        tf,
                        buckets: VecDeque::new(),
                    })
                    .collect(),
                profiles: BTreeMap::new(),
                vol_extra: BTreeMap::new(),
                vol_first: None,
                quality: BTreeMap::new(),
                scheduled: None,
                drop_queued: false,
                halts: Vec::new(),
                luld: None,
                day_first: None,
                open_of: None,
                released_through: i64::MIN,
            })
    }

    fn apply_trade(&mut self, t: &Trade, candles: bool) -> Vec<ChartUpdate> {
        let effect = t.effect();
        let (clock, base_tf, settle) = (self.clock, self.base_tf, self.cfg.settle_window_ns);
        let (cap, bin) = (self.cfg.max_intervals_per_timeframe, self.cfg.profile_bin);
        let (retention, max_tf, keep) = (self.retention, self.max_tf, self.cfg.sessions_retained);
        let drop_prior = self.cfg.drop_prior_dates_at_open;
        let derivation = self.derivation;
        let luld_inputs = self.luld_inputs.as_deref();
        let st = Self::state(&mut self.symbols, &self.cfg, &t.symbol);
        let mut out = Vec::new();
        let reason = effect.reason_code();
        let tape = |counted: String| {
            ChartUpdate::Tape(TapeTrade {
                symbol: t.symbol.clone(),
                t: t.event_ts.millis(),
                ts_ns: t.event_ts.0,
                p: t.price.to_f64(),
                s: t.size,
                exchange: t.exchange.clone(),
                seq: t.source_seq,
                conditions: t.conditions.clone(),
                counted,
                reason: reason.clone(),
                session: t.session.map(|s| s.to_string()),
            })
        };

        let ts = t.event_ts.0;
        // `Trade::id` would clone the exchange into a `TradeId` only to copy it again.
        let key = OrderKey {
            ts,
            seq: t.source_seq,
            exchange: Venue::new(&t.exchange),
            source: t.source,
        };
        // A released print waiting to be popped (`prune`) is not retained: not a duplicate.
        if key.ts >= st.released_through && st.trades.contains_key(&key) {
            st.q(t.session).duplicates += 1;
            out.push(tape("excluded:duplicate".into()));
            return out;
        }
        let Some(session) = t.session else {
            st.q(None).outside_session += 1;
            out.push(tape("excluded:outside_session".into()));
            return out;
        };
        let base_end = base_tf.end_of(t.event_ts).0;
        if let Some(w) = st.own_wm.max(clock) {
            if w >= base_end + settle {
                st.q(Some(session)).late_excluded += 1;
                out.push(tape("excluded:late".into()));
                return out;
            }
            if w >= base_end {
                st.q(Some(session)).late_applied += 1;
            }
        }
        if st.max_key.as_ref().is_some_and(|m| key < *m) {
            st.q(Some(session)).out_of_order_reordered += 1;
        }
        if !effect.unrecognized.is_empty() {
            st.q(Some(session)).unrecognized_conditions += 1;
        }
        let rec = TradeRec {
            price: t.price,
            size: t.size,
            ohlc: effect.updates_ohlc,
            volume: effect.updates_volume,
            profile: effect.updates_ohlc
                || (effect.updates_volume && effect.reason == EffectReason::OddLot),
            session,
        };
        let counted = if rec.ohlc {
            "ohlc_and_volume".to_string()
        } else if rec.volume {
            st.q(Some(session)).volume_only += 1;
            "volume_only".to_string()
        } else {
            st.q(Some(session)).condition_excluded += 1;
            format!(
                "excluded:{}",
                reason.clone().unwrap_or_else(|| "condition".into())
            )
        };
        out.push(tape(counted));

        st.trades.insert(key.clone(), rec.clone());
        // Pays down the released prints a few per arrival (`prune`): faster than they come in,
        // so a cutoff move's backlog is gone within about a minute of trading.
        st.release(RELEASE_PER_PRINT);
        st.index_add(&key);
        st.own_wm = Some(st.own_wm.map_or(ts, |w| w.max(ts)));
        if st.max_key.as_ref().is_none_or(|m| key > *m) {
            st.max_key = Some(key.clone());
        }
        if st.current_session.is_none_or(|s| session > s) {
            st.current_session = Some(session);
        }
        let mut rows = Vec::new();
        if rec.volume && rec.size > 0 {
            st.note_volume(session, ts, &rec);
        }
        if rec.profile && rec.size > 0 {
            st.profiles
                .entry(session)
                .or_default()
                .add(rec.price, rec.size);
            // Read only by the increments.
            if candles {
                rows = st.profile_rows(session, bin, &[rec.price]);
            }
        }
        let wm = st.own_wm.max(clock);
        let ctx = Ctx {
            symbol: &t.symbol,
            wm,
            cap,
            bin,
            rows: &rows,
            emit: candles,
        };
        for (i, s) in st.series.iter_mut().enumerate() {
            s.sweep(&ctx, &mut out);
            if rec.affects_candles() && trade_built(derivation, i) {
                s.apply(&key, &rec, &st.trades, &ctx, &mut out);
            }
        }
        if rec.affects_candles() {
            derive_series(&mut st.series, derivation, ts, session, &ctx, &mut out);
        }
        let pts = st.luld_trade(t, &rec, luld_inputs);
        luld_updates(&t.symbol, pts, &mut out);
        Self::reschedule(&mut self.pending, st);
        if Self::prune(st, wm, retention, max_tf, keep, drop_prior) && !st.drop_queued {
            st.drop_queued = true;
            self.drop_queue.push_back(st.symbol.clone());
        }
        out
    }

    fn apply_cancel(&mut self, c: &Cancel) -> (Vec<ChartUpdate>, Option<Revision>) {
        let (clock, cap, bin) = (
            self.clock,
            self.cfg.max_intervals_per_timeframe,
            self.cfg.profile_bin,
        );
        let derivation = self.derivation;
        let st = Self::state(&mut self.symbols, &self.cfg, &c.symbol);
        let mut out = Vec::new();
        let key = match st.resolve(&c.target()) {
            Resolution::Found(key) => key,
            Resolution::NotFound => {
                st.q(classify(c.event_ts)).cancels_unapplied += 1;
                return (out, None);
            }
            Resolution::Ambiguous => {
                st.q(classify(c.event_ts)).cancels_ambiguous += 1;
                return (out, None);
            }
        };
        let rec = st.trades.remove(&key).expect("index and trades agree");
        st.index_remove(&key);
        st.q(Some(rec.session)).cancels_applied += 1;
        let mut rows = Vec::new();
        if rec.volume
            && !rec.profile
            && let Some(p) = st.vol_extra.get_mut(&rec.session)
        {
            p.sub(rec.price, rec.size);
        }
        if rec.profile {
            if let Some(p) = st.profiles.get_mut(&rec.session) {
                p.sub(rec.price, rec.size);
            }
            rows = st.profile_rows(rec.session, bin, &[rec.price]);
        }
        if rec.affects_candles() {
            let wm = st.own_wm.max(clock);
            let ctx = Ctx {
                symbol: &c.symbol,
                wm,
                cap,
                bin,
                rows: &rows,
                emit: true,
            };
            for (i, s) in st.series.iter_mut().enumerate() {
                if trade_built(derivation, i) {
                    s.refresh(key.ts, rec.session, &st.trades, &ctx, &mut out);
                }
            }
            derive_series(
                &mut st.series,
                derivation,
                key.ts,
                rec.session,
                &ctx,
                &mut out,
            );
        }
        Self::reschedule(&mut self.pending, st);
        let rev = Revision {
            symbol: c.symbol.clone(),
            ts: UnixNanos(key.ts),
            session: rec.session,
            removed: RevisedPrint::from(&rec),
            added: None,
            last: st.last_print_of(rec.session),
            day_high: st.high_of(rec.session),
        };
        (out, Some(rev))
    }

    fn apply_correction(&mut self, c: &Correction) -> (Vec<ChartUpdate>, Option<Revision>) {
        let (clock, cap, bin) = (
            self.clock,
            self.cfg.max_intervals_per_timeframe,
            self.cfg.profile_bin,
        );
        let derivation = self.derivation;
        let st = Self::state(&mut self.symbols, &self.cfg, &c.symbol);
        let mut out = Vec::new();
        let key = match st.resolve(&c.target()) {
            Resolution::Found(key) => key,
            Resolution::NotFound => {
                st.q(classify(c.event_ts)).corrections_unapplied += 1;
                return (out, None);
            }
            Resolution::Ambiguous => {
                st.q(classify(c.event_ts)).corrections_ambiguous += 1;
                return (out, None);
            }
        };
        let old = st.trades.remove(&key).expect("index and trades agree");
        st.index_remove(&key);
        let effect = trade_effect(&c.corrected_conditions, c.tape);
        let new_key = OrderKey {
            ts: key.ts,
            seq: c.corrected_id,
            exchange: Venue::new(&c.exchange),
            source: c.source,
        };
        let new = TradeRec {
            price: c.corrected_price,
            size: c.corrected_size,
            ohlc: effect.updates_ohlc,
            volume: effect.updates_volume,
            profile: effect.updates_ohlc
                || (effect.updates_volume && effect.reason == EffectReason::OddLot),
            session: old.session,
        };
        st.q(Some(old.session)).corrections_applied += 1;
        let prof = st.profiles.entry(old.session).or_default();
        if old.profile {
            prof.sub(old.price, old.size);
        }
        if new.profile {
            prof.add(new.price, new.size);
        }
        let extra = st.vol_extra.entry(old.session).or_default();
        if old.volume && !old.profile {
            extra.sub(old.price, old.size);
        }
        if new.volume && !new.profile {
            extra.add(new.price, new.size);
        }
        let touched: Vec<Price> = [(old.profile, old.price), (new.profile, new.price)]
            .into_iter()
            .filter_map(|(f, p)| f.then_some(p))
            .collect();
        let rows = st.profile_rows(old.session, bin, &touched);
        let affects = old.affects_candles() || new.affects_candles();
        let (removed, added) = (RevisedPrint::from(&old), RevisedPrint::from(&new));
        st.index_add(&new_key);
        st.trades.insert(new_key, new);
        if affects {
            let wm = st.own_wm.max(clock);
            let ctx = Ctx {
                symbol: &c.symbol,
                wm,
                cap,
                bin,
                rows: &rows,
                emit: true,
            };
            for (i, s) in st.series.iter_mut().enumerate() {
                if trade_built(derivation, i) {
                    s.refresh(key.ts, old.session, &st.trades, &ctx, &mut out);
                }
            }
            derive_series(
                &mut st.series,
                derivation,
                key.ts,
                old.session,
                &ctx,
                &mut out,
            );
        }
        Self::reschedule(&mut self.pending, st);
        let rev = Revision {
            symbol: c.symbol.clone(),
            ts: UnixNanos(key.ts),
            session: old.session,
            removed,
            added: Some(added),
            last: st.last_print_of(old.session),
            day_high: st.high_of(old.session),
        };
        (out, Some(rev))
    }

    /// Drops trade records older than the retention window (aligned down to the largest
    /// timeframe, so every retained interval is retained whole and recomputes stay exact),
    /// sessions beyond `keep`, and (with [`EngineConfig::drop_prior_dates_at_open`]) the candles
    /// of earlier trading dates once the symbol's latest date has opened.
    fn prune(
        st: &mut SymbolState,
        wm: Option<i64>,
        retention: i64,
        max_tf: Timeframe,
        keep: usize,
        drop_prior_dates: bool,
    ) -> bool {
        let Some(wm) = wm else { return false };
        let cutoff = max_tf.start_of(UnixNanos(wm - retention)).0;
        // Buckets wholly before the cutoff can take no trade and no revision any more: release
        // their last keys (`Bucket::last_key`). The cutoff moves once per largest timeframe, so
        // this walks the series only then, and from the newest bucket back to the first one
        // already released.
        if cutoff > st.released_through {
            st.released_through = cutoff;
            for s in &mut st.series {
                for b in s.buckets.iter_mut().rev() {
                    if b.end > cutoff {
                        continue;
                    }
                    if b.last_key.is_none() {
                        break;
                    }
                    b.last_key = None;
                }
            }
        }
        // The prints themselves leave a few at a time (`SymbolState::release`), mostly as new
        // prints arrive, never all at once here. The cutoff moves once per largest timeframe
        // (5 m), and at that instant every symbol's deadline runs in the same clock advance:
        // popping five minutes of prints for the whole market there held the server's core lock
        // for 0.3 s pre-market and over a second with midday volume (2026-11-23; the 11:00:03
        // and 13:50:03 feed drops began exactly at a 5 m boundary plus the 2 s settle). Nothing
        // observable changes: `resolve`, the duplicate check, `high_of` and `last_print_of`
        // ignore prints below `released_through`, exactly as if they were already gone.
        st.release(RELEASE_PER_DEADLINE);
        // A `HashMap` never gives back what it grew to. The index follows the retention window,
        // which at a whole-market open holds several times what it does an hour later, so
        // without this every busy symbol kept its open-sized table all day (2026-10-22).
        if st.index.capacity() > 64 && st.index.len() * 4 < st.index.capacity() {
            st.index.shrink_to(st.index.len() * 2);
        }
        // The earlier date is not dropped here: the caller queues the symbol and the engine
        // drops a few per clock advance (`ChartEngine::drain_prior_drops`).
        let prior_due = drop_prior_dates && st.prior_dates_due(wm);
        // The oldest profile is usually the earlier date's, cold memory: freed off this thread.
        while st.profiles.len() > keep {
            crate::deferred_drop::later(st.profiles.pop_first());
        }
        st.prune_vol_extra();
        // Halts follow the candles: one that ended before every retained interval goes.
        if let Some(oldest) = st
            .series
            .iter()
            .filter_map(|s| s.buckets.front().map(|b| b.start))
            .min()
        {
            let gone = st
                .halts
                .iter()
                .take_while(|h| h.end.is_some_and(|e| e < oldest))
                .count();
            st.halts.drain(..gone);
        }
        while st.quality.keys().filter(|k| k.is_some()).count() > keep {
            let oldest = *st
                .quality
                .keys()
                .find(|k| k.is_some())
                .expect("counted above");
            st.quality.remove(&oldest);
        }
        prior_due
    }

    /// Full state for one symbol and timeframe: every retained candle, gap markers, the current
    /// session's profile at `bin` (default: the configured bin) and its data-quality counters.
    /// `None` if the symbol is unknown or the timeframe is not configured.
    pub fn snapshot(
        &self,
        symbol: &str,
        tf: Timeframe,
        bin: Option<Price>,
    ) -> Option<ChartSnapshot> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock);
        let mut candles = Vec::new();
        let mut gaps = Vec::new();
        let mut prev: Option<&Bucket> = None;
        for b in &series.buckets {
            if let Some(p) = prev
                && p.session == b.session
                && p.end < b.start
            {
                gaps.push(GapWire {
                    t: ms(p.end),
                    t_ns: p.end,
                    end: ms(b.start),
                    end_ns: b.start,
                    reason: GapReason::NoTrades,
                    v: 0,
                    intervals: ((b.start - p.end) / tf.nanos()) as u64,
                });
            }
            match b.candle(wm) {
                Some(c) => candles.push(c),
                None => gaps.push(b.volume_gap(tf)),
            }
            prev = Some(b);
        }
        let session = st.current_session;
        Some(ChartSnapshot {
            kind: "chart.snapshot".into(),
            symbol: symbol.to_string(),
            timeframe: tf,
            session: session.and_then(|s| {
                s.bounds().map(|(a, e)| SessionInfo {
                    id: s.to_string(),
                    start: a.millis(),
                    start_ns: a.0,
                    end: e.millis(),
                    end_ns: e.0,
                })
            }),
            candles,
            gaps,
            profile: session.and_then(|s| self.profile(symbol, s, bin)),
            quality: session
                .and_then(|s| st.quality.get(&Some(s)).copied())
                .unwrap_or_default(),
            clock: None,
            halts: st.halts.iter().map(HaltRec::wire).collect(),
            luld: st
                .luld
                .as_ref()
                .filter(|l| session.is_some_and(|s| s.date == l.session.date))
                .map(|l| l.points.iter().map(luld_wire).collect())
                .unwrap_or_default(),
            prev_close: None,
            sessions: session_schedule(series.buckets.iter().map(|b| b.session.date), session),
        })
    }

    /// One session's profile at any bin width (exact: computed from per-price volume).
    pub fn profile(
        &self,
        symbol: &str,
        session: SessionId,
        bin: Option<Price>,
    ) -> Option<ProfileWire> {
        let bin = bin
            .filter(|b| b.is_positive())
            .unwrap_or(self.cfg.profile_bin);
        let st = self.symbols.get(symbol)?;
        let prof = st.profiles.get(&session)?;
        let rows = prof.rows(bin);
        Some(ProfileWire {
            bin: bin.to_f64(),
            anchor: session.to_string(),
            rows: rows
                .iter()
                .map(|(p, v)| ProfileRow {
                    p: p.to_f64(),
                    v: *v,
                })
                .collect(),
            total: prof.total(),
            poc: poc(&rows).map(Price::to_f64),
            value_area: value_area(&rows, VALUE_AREA_PERCENT).map(|(l, h, v)| ValueArea {
                low: l.to_f64(),
                high: h.to_f64(),
                v,
            }),
        })
    }

    /// Exact `(bin start, volume)` rows of one session's profile.
    pub fn profile_rows(
        &self,
        symbol: &str,
        session: SessionId,
        bin: Price,
    ) -> Option<Vec<(Price, u64)>> {
        Some(self.symbols.get(symbol)?.profiles.get(&session)?.rows(bin))
    }

    /// Every volume-counted share of `symbol` on `date`'s 04:00-20:00 sessions (premarket,
    /// regular, after hours; the overnight session is not part of the day) per exact price,
    /// ascending, with the date's first volume-counted print. This is the key-levels research's
    /// session volume profile (docs/research/key-levels/DESIGN.md section 5, `poc` / `hvn`):
    /// unlike [`Self::profile`] it also counts volume-only prints other than odd lots.
    /// `None` when the symbol has no such print on `date`.
    pub fn day_volume(&self, symbol: &str, date: NaiveDate) -> Option<DayVolume> {
        let st = self.symbols.get(symbol)?;
        let (d, _, first) = st.vol_first?;
        if d != date {
            return None;
        }
        let mut m: BTreeMap<i64, u64> = BTreeMap::new();
        for map in [&st.profiles, &st.vol_extra] {
            for kind in [SessionKind::Pre, SessionKind::Regular, SessionKind::After] {
                if let Some(p) = map.get(&SessionId::new(date, kind)) {
                    for (px, v) in p.ticks() {
                        *m.entry(px).or_insert(0) += v;
                    }
                }
            }
        }
        Some(DayVolume {
            first,
            rows: m
                .into_iter()
                .filter(|(_, v)| *v > 0)
                .map(|(p, v)| (Price::from_micros(p), v))
                .collect(),
        })
    }

    /// Sessions with a retained profile, ascending.
    pub fn sessions(&self, symbol: &str) -> Vec<SessionId> {
        self.symbols
            .get(symbol)
            .map(|s| s.profiles.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Data-quality counters per session (`None` = outside every session), ascending.
    pub fn quality(&self, symbol: &str) -> Vec<(Option<SessionId>, DataQuality)> {
        self.symbols
            .get(symbol)
            .map(|s| s.quality.iter().map(|(k, v)| (*k, *v)).collect())
            .unwrap_or_default()
    }

    /// Number of trade records currently retained for a symbol (for memory-bound tests/metrics).
    pub fn retained_trades(&self, symbol: &str) -> usize {
        self.symbols.get(symbol).map_or(0, |s| s.trades.len())
    }

    /// The retained prints of `symbol` executed in `[from, to]` (epoch ns), summarised: the lowest
    /// OHLC-qualifying price and the volume-counted shares and dollars (for a VWAP), by the same
    /// condition policy as the candles. `covered` is false when part of the window is older than
    /// the trade retention (its prints may be gone), so a caller can tell "no print" from "not
    /// known". Read-only, proportional to the prints in the window (a range on the execution
    /// time). None for a symbol the engine does not hold.
    pub fn trade_window(
        &self,
        symbol: &str,
        from: UnixNanos,
        to: UnixNanos,
    ) -> Option<TradeWindow> {
        let st = self.symbols.get(symbol)?;
        let mut w = TradeWindow {
            low: None,
            shares: 0,
            dollars: 0.0,
            covered: from.0 >= st.released_through,
        };
        if to.0 < from.0 {
            return Some(w);
        }
        let lo = OrderKey::floor(from.0.max(st.released_through));
        for (k, r) in st.trades.range(lo..) {
            if k.ts > to.0 {
                break;
            }
            if r.ohlc {
                w.low = Some(w.low.map_or(r.price, |l: Price| l.min(r.price)));
            }
            if r.volume {
                w.shares += r.size;
                w.dollars += r.price.to_f64() * r.size as f64;
            }
        }
        Some(w)
    }

    /// What the engine holds across every symbol, by structure (the server's `memory` log line).
    /// Counts, not bytes: each is a structure that grows with the tape or the day.
    pub fn cost(&self) -> EngineCost {
        let mut c = EngineCost {
            pending: self.pending.len(),
            ..EngineCost::default()
        };
        for st in self.symbols.values() {
            c.trades += st.trades.len();
            c.index += st.index.len();
            c.index_capacity += st.index.capacity();
            c.buckets += st.series.iter().map(|s| s.buckets.len()).sum::<usize>();
            c.bucket_capacity += st
                .series
                .iter()
                .map(|s| s.buckets.capacity())
                .sum::<usize>();
            c.profiles += st.profiles.len();
            c.profile_ticks += st.profiles.values().map(TickProfile::len).sum::<usize>();
            c.vol_extra_ticks += st.vol_extra.values().map(TickProfile::len).sum::<usize>();
            c.halts += st.halts.len();
            for q in st.quality.values() {
                c.excluded_late += q.late_excluded;
                c.excluded_outside_session += q.outside_session;
                c.duplicates += q.duplicates;
            }
        }
        c
    }

    /// The symbol's **day line** at `tf`: one close per completed interval of its latest trading
    /// date's extended day (pre, regular and after: 04:00 ET onward; the overnight session is
    /// left out), for the Ross Panel's row chart (crates/server/src/day_line.rs).
    ///
    /// - The line starts at the first interval of that date with an OHLC-qualifying print (the
    ///   day's first price) and has exactly one point per interval from there, so a client can
    ///   index it by time: point `i` is the close of `[start + i·tf, start + (i+1)·tf)`.
    /// - An interval with no OHLC print (no trades, volume-only trades, a halt) repeats the
    ///   previous close: the price did not move, and a gap in an index-aligned line would
    ///   desynchronise every point after it.
    /// - It ends at the last interval completed by the symbol's watermark (the engine clock or its
    ///   own latest print, whichever is later), capped at the date's last session end. The
    ///   forming interval is never included: its close is not one yet.
    ///
    /// Read-only and proportional to the retained intervals (≤ the ring capacity): meant to be
    /// called for the few panel members at publish time, never per trade.
    pub fn day_line(&self, symbol: &str, tf: Timeframe) -> Option<DayLine> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock)?;
        let session = series
            .buckets
            .iter()
            .rev()
            .find(|b| b.session.kind != SessionKind::Overnight && b.ohlc.is_some())?
            .session;
        let date = session.date;
        let day = |b: &&Bucket| b.session.date == date && b.session.kind != SessionKind::Overnight;
        let step = tf.nanos();
        let mut start: Option<i64> = None;
        let mut next = 0i64;
        let mut last = Price::ZERO;
        let mut closes: Vec<Price> = Vec::new();
        for b in series.buckets.iter().filter(day) {
            if b.end > wm {
                break;
            }
            let Some(x) = b.ohlc else { continue };
            if start.is_none() {
                start = Some(b.start);
            } else {
                while next < b.start {
                    closes.push(last);
                    next += step;
                }
            }
            closes.push(x.c);
            last = x.c;
            next = b.start + step;
        }
        let start = start?;
        // Quiet intervals after the last print still completed: carry the close up to the clock,
        // but never past the date's last session (17:00 on an early-close day, else 20:00).
        let day_end = [SessionKind::After, SessionKind::Regular]
            .iter()
            .find_map(|k| SessionId::new(date, *k).bounds())
            .map_or(i64::MAX, |(_, e)| e.0);
        let upto = tf.start_of(UnixNanos(wm)).0.min(day_end);
        while next + step <= upto {
            closes.push(last);
            next += step;
        }
        Some(DayLine {
            session,
            start: UnixNanos(start),
            step: tf,
            closes,
        })
    }

    /// One session's line: the `tf` closes of the buckets of session `id` only (the dashboard's
    /// Top Gainers by session, crates/server/src/movers.rs), by [`ChartEngine::day_line`]'s rules:
    /// from the interval of the session's first price up to the last **completed** interval,
    /// quiet intervals repeating the previous close, carried up to the clock but never past the
    /// session's end. Unlike the day line it may be the overnight session (whose buckets the
    /// engine keeps under the trading date they precede). `None` before the session's first price.
    pub fn session_line(&self, symbol: &str, tf: Timeframe, id: SessionId) -> Option<DayLine> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock)?;
        let step = tf.nanos();
        let mut start: Option<i64> = None;
        let mut next = 0i64;
        let mut last = Price::ZERO;
        let mut closes: Vec<Price> = Vec::new();
        for b in series.buckets.iter().filter(|b| b.session == id) {
            if b.end > wm {
                break;
            }
            let Some(x) = b.ohlc else { continue };
            if start.is_none() {
                start = Some(b.start);
            } else {
                while next < b.start {
                    closes.push(last);
                    next += step;
                }
            }
            closes.push(x.c);
            last = x.c;
            next = b.start + step;
        }
        let start = start?;
        let end = id.bounds().map_or(i64::MAX, |(_, e)| e.0);
        let upto = tf.start_of(UnixNanos(wm)).0.min(end);
        while next + step <= upto {
            closes.push(last);
            next += step;
        }
        Some(DayLine {
            session: id,
            start: UnixNanos(start),
            step: tf,
            closes,
        })
    }

    /// The symbol's high and low over the same trading date as [`ChartEngine::day_line`] (pre,
    /// regular and after hours; overnight left out), and the premarket's, from the `tf` candles
    /// including the forming one, so the high is live. For the Favorites panel's rows
    /// (crates/server/src/favorites.rs): read at publish time for a few dozen symbols, never per
    /// trade. A candle evicted from the ring is not counted; the 30 s ring holds a whole
    /// 04:00–20:00 day.
    pub fn day_extremes(&self, symbol: &str, tf: Timeframe) -> Option<DayExtremes> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let date = series
            .buckets
            .iter()
            .rev()
            .find(|b| b.session.kind != SessionKind::Overnight && b.ohlc.is_some())?
            .session
            .date;
        let mut out: Option<DayExtremes> = None;
        for b in series
            .buckets
            .iter()
            .filter(|b| b.session.date == date && b.session.kind != SessionKind::Overnight)
        {
            let Some(x) = b.ohlc else { continue };
            let e = out.get_or_insert(DayExtremes {
                high: x.h,
                low: x.l,
                pm_high: None,
                pm_low: None,
            });
            e.high = e.high.max(x.h);
            e.low = e.low.min(x.l);
            if b.session.kind == SessionKind::Pre {
                e.pm_high = Some(e.pm_high.map_or(x.h, |h| h.max(x.h)));
                e.pm_low = Some(e.pm_low.map_or(x.l, |l| l.min(x.l)));
            }
        }
        out
    }
}

impl ChartEngine {
    /// Every retained `tf` candle of the symbol as the indicators read it (oldest first, the
    /// forming candle included), regular session only with `rth`. A bucket without a price
    /// (volume-only prints) is a gap to the indicators, as it is to the chart. Read when a chart
    /// first asks for a study (crates/server/src/indicators.rs), never per trade.
    pub fn indicator_bars(
        &self,
        symbol: &str,
        tf: Timeframe,
        rth: bool,
    ) -> Option<Vec<crate::indicators::Bar>> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock);
        Some(
            series
                .buckets
                .iter()
                .filter(|b| crate::indicators::Bar::keep(b.session, rth))
                .filter_map(|b| Some(crate::indicators::Bar::new(&b.candle(wm)?, b.session)))
                .collect(),
        )
    }

    /// The start (epoch ms) of the oldest retained `tf` interval of the symbol: an indicator
    /// series drops what lies before it, as the engine's ring did.
    pub fn first_interval_ms(&self, symbol: &str, tf: Timeframe) -> Option<i64> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        series.buckets.front().map(|b| ms(b.start))
    }

    /// The symbol's COMPLETED `tf` candles over the same trading date as
    /// [`ChartEngine::day_line`] (pre, regular and after hours; overnight left out), oldest
    /// first, as the chart receives them. The forming candle is left out, so the result changes
    /// only when an interval completes: the Runners rows' demand-zone mark
    /// (crates/server/src/auto_zones.rs) caches on it. Read at publish time for a few dozen
    /// symbols, never per trade.
    pub fn day_candles(&self, symbol: &str, tf: Timeframe) -> Option<Vec<CandleWire>> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock)?;
        let date = series
            .buckets
            .iter()
            .rev()
            .find(|b| b.session.kind != SessionKind::Overnight && b.ohlc.is_some())?
            .session
            .date;
        Some(
            series
                .buckets
                .iter()
                .filter(|b| b.session.date == date && b.session.kind != SessionKind::Overnight)
                .filter(|b| b.end <= wm)
                .filter_map(|b| b.candle(Some(wm)))
                .collect(),
        )
    }

    /// What [`ChartEngine::day_candles`] would return, summarised without collecting it: the
    /// candle count and the last candle's start and close. A cache keyed on this recomputes only
    /// when the day's completed candles change (the server's auto zones, once a minute per symbol),
    /// instead of copying the whole day under the core lock on every frame.
    pub fn day_candles_key(&self, symbol: &str, tf: Timeframe) -> Option<(usize, i64, u64)> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock)?;
        let date = series
            .buckets
            .iter()
            .rev()
            .find(|b| b.session.kind != SessionKind::Overnight && b.ohlc.is_some())?
            .session
            .date;
        let mut n = 0;
        let mut last = (0, 0);
        for c in series
            .buckets
            .iter()
            .filter(|b| b.session.date == date && b.session.kind != SessionKind::Overnight)
            .filter(|b| b.end <= wm)
            .filter_map(|b| b.candle(Some(wm)))
        {
            n += 1;
            last = (c.t, c.c.to_bits());
        }
        Some((n, last.0, last.1))
    }

    /// The symbol's key levels from its `tf` candles, the forming one included
    /// (crate::levels::key_levels: premarket and regular extremes of the latest trading date, the
    /// open, the fallback previous close). About one day of buckets per call; the server calls it
    /// for watched symbols only, when [`crate::levels::KeyLevels::may_change`] says to.
    pub fn key_levels(&self, symbol: &str, tf: Timeframe) -> Option<crate::levels::KeyLevels> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock);
        crate::levels::key_levels(
            series
                .buckets
                .iter()
                .rev()
                .filter_map(|b| Some((b.session, b.candle(wm)?))),
        )
    }

    /// One opening range per trading date of the symbol's retained `tf` candles
    /// (crate::levels::opening_ranges); empty when the symbol has none. Reads the whole series:
    /// the server calls it when [`crate::levels::ranges_may_change`] says to.
    pub fn opening_ranges(&self, symbol: &str, tf: Timeframe) -> Vec<crate::levels::OpeningRange> {
        let Some(st) = self.symbols.get(symbol) else {
            return Vec::new();
        };
        let Some(series) = st.series.iter().find(|s| s.tf == tf) else {
            return Vec::new();
        };
        let wm = st.own_wm.max(self.clock);
        crate::levels::opening_ranges(
            series
                .buckets
                .iter()
                .filter_map(|b| Some((b.session, b.candle(wm)?))),
        )
    }

    /// Every retained `tf` candle of the symbol as the chart holds it (oldest first, the forming
    /// one included), regular session only with `rth` (the engine's NYSE calendar, like
    /// [`ChartEngine::indicator_bars`]). The input of the server's automatic supply/demand zones
    /// (crates/server/src/chart_context.rs), read when a bar finalizes and at most once a second
    /// for the forming bar, never per trade.
    pub fn chart_candles(&self, symbol: &str, tf: Timeframe, rth: bool) -> Option<Vec<CandleWire>> {
        let st = self.symbols.get(symbol)?;
        let series = st.series.iter().find(|s| s.tf == tf)?;
        let wm = st.own_wm.max(self.clock);
        Some(
            series
                .buckets
                .iter()
                .filter(|b| crate::indicators::Bar::keep(b.session, rth))
                .filter_map(|b| b.candle(wm))
                .collect(),
        )
    }
}

/// A symbol's extremes over its latest trading date ([`ChartEngine::day_extremes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayExtremes {
    /// The date's high and low over pre, regular and after hours (the day line's span).
    pub high: Price,
    pub low: Price,
    /// The premarket session's (04:00–09:30 ET) high and low, when it traded.
    pub pm_high: Option<Price>,
    pub pm_low: Option<Price>,
}

/// A symbol's closes over its latest trading date ([`ChartEngine::day_line`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayLine {
    /// The session of the latest interval that traded; its `date` is the line's trading date.
    pub session: SessionId,
    /// Start of the first point's interval.
    pub start: UnixNanos,
    pub step: Timeframe,
    /// One close per interval from `start`, oldest first; never empty.
    pub closes: Vec<Price>,
}
