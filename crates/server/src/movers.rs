//! The dashboard's movers (owner, 2026-10-30): **Top Gainers**, and **Hot stocks** split into
//! **Bull** and **Bear** ("make the hot stocks panel into two sections, bull and bear ... make
//! use of rust live and realtime sockets capabilities, we don't want to create any sort of
//! bottleneck"), ranked here once per tick for every client and pushed over `/ws`.
//!
//! The lists used to be ranked in the browser from the whole quote board, which kept a
//! `quotes` subscription carrying thousands of rows open on every dashboard. Now the server ranks
//! its own board once a tick ([`rank`]) and each dashboard receives at most 75 rows, and after the
//! snapshot only the rows that changed.
//!
//! # The lists (the definitions packages/shared/src/tickers/movers.ts had)
//!
//! Candidates: every quote-board row with a price inside [`BAND`] ($0.10–$25) and at least
//! [`MIN_PRINTS`] counted prints. Change % is against the previous close when the closes file has
//! one, else against the board's reference (the regular open, else the day's first price): the
//! search's and the chart header's rule (`quoteChangePct`). Dollar volume is last price × day
//! volume (the board keeps no turnover or VWAP; for a $0.10–$25 ranking the last price is close
//! enough).
//!
//! - `gainers`: candidates up on the day with at least [`GAINERS_MIN_DOLLAR_VOLUME`] traded, by
//!   change % (ties: dollar volume, then symbol). "Up on the day" is new: the browser ranking
//!   let a flat or falling name fill the bottom of a thin list (premarket), which read as a bug.
//! - `bull`: candidates up on the day (change > 0), by dollar volume (ties: symbol).
//! - `bear`: candidates down on the day (change < 0), by dollar volume (ties: symbol).
//!
//! The top [`LIMIT`] of each, so a client re-sorting a list (price, change, ticker) has a real set
//! to sort. A symbol can sit in `gainers` and `bull` at once; it has one row.
//!
//! # Wire (after `welcome`; additive, an older client never subscribes)
//!
//! - client `movers.subscribe` -> server `movers.snapshot {t, gainers, bull, bear, rows}` at once:
//!   the three lists as symbol arrays in rank order, and one row per symbol in any of them, each
//!   with its WHOLE day line. `t` is the market clock (epoch ms) of the frame.
//! - then `movers.update {t, rows, gainers?, bull?, bear?, gone?}` when anything changed, at most
//!   once per second of wall time: a list only when its order or membership changed (whole, it
//!   replaces the client's); `rows` only the rows whose fields changed, that entered, or whose day
//!   line gained points; `gone` the symbols no longer in any list (drop the row and its line).
//! - A row: `symbol`, `price` (micros, the board's last), `pc` (previous close, micros, when
//!   known), `ref` (the fallback reference, micros), `chg` (change %, 3 decimals), `dv` (dollar
//!   volume, whole dollars), `volume`, `trades`, `halted` (only when true), plus the day line
//!   fields exactly as `ross.*` rows carry them (`crate::day_line`: whole in a snapshot and for
//!   an entering row, a slice in an update; a client that cannot place a slice re-subscribes).
//!   With `rows.runner.v1` also `runner {kind, at, p, flame?}` or null, the symbol's Runners row
//!   (`crate::rocket::RunnerRef`; the clients joined the two panels themselves), and, on a row
//!   with a line of two points or more, `tail_1m_pct`: the last minute's move in percent, `price`
//!   against the close two points back, to the 0.1 the label shows (`crate::day_line::decorate_movers`). Session
//!   rows carry both too.
//! - client `movers.unsubscribe` stops the updates; a seek, a day switch or a lag sends a fresh
//!   snapshot, as for every channel.
//!
//! # Top Gainers by trading session (owner, 2026-12-02)
//!
//! "A trading day is made out of 24h and there are 4 different trading sessions. I need to be
//! able to filter the top gainers based on the trading session I filter by." Beside the day's
//! `gainers` above, the server ranks one Top Gainers list per session of the **current trading
//! date** ([`rank_session`], from the quote board's per-session tallies,
//! `crate::quotes::SessionTally`):
//!
//! - The trading date is `market_events::session::trading_date` of the market clock. **The
//!   overnight session belongs to the trading date it precedes, i.e. the calendar day it ends
//!   on**: 20:00 ET on day D-1 to 04:00 ET on D is `D/overnight` (Sunday 20:00 opens Monday's;
//!   Friday evening and the evening before a holiday are no session). So at 21:00 ET the date is
//!   already tomorrow's: its overnight is live and its pre, regular and after sessions have not
//!   opened yet. Over a weekend or a holiday the date stays the last trading day, every session
//!   closed. Bounds come from that module (DST and the 13:00 / 17:00 early closes included).
//! - Change % is from the session's **first** OHLC-qualifying print to its **last** (the live end
//!   while the session is open); dollar volume is the session's last price x the session's own
//!   volume; the filters are the day list's: [`BAND`] on the session's last price,
//!   [`MIN_PRINTS`] and [`GAINERS_MIN_DOLLAR_VOLUME`] counted within the session, up only, top
//!   [`LIMIT`]. A halted symbol stays in the list flagged `halted`, as in the day list.
//! - A session row is a [`Row`] with the session's figures: `ref` is the session's first price
//!   and there is no `pc` (the change is not against the previous close). Its line is the
//!   session's own 30 s closes (`crate::day_line::decorate_session`, the same `day_line*` fields)
//!   with `prev_close` = the session's first price as its baseline.
//!
//! Wire (additive: an older client never sends `movers.session`, never receives these frames,
//! and ignores the `sessions` field):
//!
//! - `movers.snapshot` carries `sessions {date, live, list: [{session, range, state}]}`: the
//!   trading date ("YYYY-MM-DD"), the live session kind or null, and each session's ET range
//!   ("04:00-09:30") and state (`upcoming`, `live`, `closed`), for the session switch's live dot
//!   and captions. A `movers.update` carries it again whenever it changed.
//! - client `movers.session {session}` (`overnight` / `pre` / `regular` / `after`, or null for
//!   none), after `movers.subscribe`, picks the one session this connection follows. The server
//!   answers `movers.session.snapshot {t, session, date, state, range, gainers, rows}` at once,
//!   then `movers.session.update {t, session, date, state, range, rows, gainers?, gone?}` by the
//!   day update's rules (a list whole when changed, changed rows, line slices, `gone`), also when
//!   only the header changed. A re-sent `movers.subscribe`, a seek or a lag re-sends both
//!   snapshots.
//!
//! # Cost and memory
//!
//! [`rank`] is one pass over the board's priced rows (no allocation per row, no symbol clone),
//! then a partial selection of the top [`LIMIT`] per list: measured on a 13,000-symbol board in
//! the test `tick_cost_on_a_13k_board` (`--nocapture` prints it). It runs on the quotes task
//! whether or not anyone listens, so the baseline a new subscriber's snapshot is cut from is
//! never stale; the day lines are read only while someone is subscribed, under the core lock at
//! serialization time, as `crate::day_line` explains.
//!
//! Everything kept is bounded by the lists, never by the market: [`Board::last`] holds at most
//! 3 × [`LIMIT`] rows and [`Board::lines`] at most one frame's rows (`decorate` replaces it with
//! the frame's members every time). A symbol that leaves keeps nothing here; if it comes back it
//! is entering again and gets its whole line.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{NaiveDate, Timelike};
use chrono_tz::America::New_York;
use market_events::session::{session_bounds, trading_date};
use market_events::{PriceBand, SessionId, SessionKind, UnixNanos};
use serde_json::{Map, Value, json};

use crate::quotes::{QuoteBoard, ScanRow, SessionScanRow};

/// `welcome.features` entry: this server ranks Top Gainers per trading session and takes
/// `movers.session` (module docs, "Top Gainers by trading session"). Clients send that frame only
/// to a server that lists it, so a newer phone against an older server never gets an error back.
pub const SESSION_FEATURE: &str = "movers.session.v1";
/// The price band every list keeps ($0.10–$25, the Ross Panel's band).
pub const BAND: PriceBand = PriceBand::DEFAULT;
/// Fewer prints than this is not a market yet: one stray print must not top a list.
pub const MIN_PRINTS: u64 = 100;
/// Top Gainers also needs real money behind the move.
pub const GAINERS_MIN_DOLLAR_VOLUME: f64 = 250_000.0;
/// Rows kept per list.
pub const LIMIT: usize = 25;
/// The shortest gap between two rankings ([`Throttle`]). The quotes task already ticks once per
/// wall-second boundary; this is the backstop that keeps a second caller (or a tick that lands
/// early after an overrun) from doubling the frame rate. Under a second so the phase-locked tick's
/// jitter never skips a second.
pub const MIN_GAP: Duration = Duration::from_millis(900);

/// The three lists, in wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Gainers,
    Bull,
    Bear,
}

impl List {
    pub const ALL: [List; 3] = [List::Gainers, List::Bull, List::Bear];

    pub fn key(self) -> &'static str {
        match self {
            List::Gainers => "gainers",
            List::Bull => "bull",
            List::Bear => "bear",
        }
    }
}

/// One row as published (module docs, "Wire").
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub symbol: Arc<str>,
    /// Micros.
    pub price: i64,
    pub prev_close: Option<i64>,
    pub reference: i64,
    /// Percent, rounded to 3 decimals (so a sub-rounding wobble is not a change).
    pub change_pct: f64,
    /// Whole dollars.
    pub dollar_volume: u64,
    pub volume: u64,
    pub trades: u64,
    pub halted: bool,
    /// How `prev_close` was arrived at (split-adjusted, or withheld by the split guard).
    pub basis: crate::quotes::PcBasis,
    /// The symbol's Runners row today ([`Ranked::attach_runners`]). Part of the row, so a new flag
    /// or a flame going out sends it.
    pub runner: Option<crate::rocket::RunnerRef>,
}

impl Row {
    pub fn json(&self) -> Value {
        let mut m = Map::new();
        m.insert("symbol".into(), json!(&*self.symbol));
        m.insert("price".into(), json!(self.price));
        if let Some(pc) = self.prev_close {
            m.insert("pc".into(), json!(pc));
        }
        m.insert("ref".into(), json!(self.reference));
        m.insert("chg".into(), json!(self.change_pct));
        m.insert("dv".into(), json!(self.dollar_volume));
        m.insert("volume".into(), json!(self.volume));
        m.insert("trades".into(), json!(self.trades));
        if let Some(tag) = self.basis.tag() {
            m.insert("pcb".into(), json!(tag));
        }
        if self.halted {
            m.insert("halted".into(), json!(true));
        }
        m.insert(
            "runner".into(),
            self.runner.as_ref().map_or(Value::Null, |r| r.json()),
        );
        Value::Object(m)
    }
}

/// One tick's ranking: the lists (symbols in rank order) and a row per member.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranked {
    pub lists: [Vec<Arc<str>>; 3],
    pub rows: HashMap<Arc<str>, Row>,
}

impl Ranked {
    pub fn list(&self, l: List) -> &[Arc<str>] {
        &self.lists[l as usize]
    }

    /// Puts each member's Runners row on it (`crate::rocket::RocketBoard::runner_refs`, read at the
    /// same tick as the ranking).
    pub fn attach_runners(&mut self, runners: &HashMap<String, crate::rocket::RunnerRef>) {
        for (s, r) in &mut self.rows {
            r.runner = runners.get(&**s).cloned();
        }
    }

    /// The rows sorted by symbol (a stable frame order).
    fn sorted_rows(&self) -> Vec<&Row> {
        let mut rows: Vec<&Row> = self.rows.values().collect();
        rows.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        rows
    }
}

/// A candidate with what the lists sort by.
#[derive(Clone, Copy)]
struct Cand<'a> {
    row: ScanRow<'a>,
    chg: f64,
    dv: f64,
}

/// Change % by the search's rule (module docs), rounded to 3 decimals.
pub(crate) fn change_pct(r: &ScanRow<'_>) -> f64 {
    let base = r
        .prev_close
        .filter(|p| p.micros() > 0)
        .unwrap_or(r.reference)
        .micros();
    if base == 0 {
        return 0.0;
    }
    let pct = (r.last.micros() - base) as f64 / base as f64 * 100.0;
    (pct * 1000.0).round() / 1000.0
}

/// The indices of the best [`LIMIT`] candidates that `keep`, best first by `cmp`.
fn top(
    cands: &[Cand<'_>],
    keep: impl Fn(&Cand<'_>) -> bool,
    cmp: impl Fn(&Cand<'_>, &Cand<'_>) -> std::cmp::Ordering,
) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..cands.len()).filter(|&i| keep(&cands[i])).collect();
    let by = |a: &usize, b: &usize| cmp(&cands[*a], &cands[*b]);
    if idx.len() > LIMIT {
        idx.select_nth_unstable_by(LIMIT - 1, by);
        idx.truncate(LIMIT);
    }
    idx.sort_by(by);
    idx
}

/// Ranks the board (module docs). `halted` says whether a symbol is halted right now.
pub fn rank(quotes: &QuoteBoard, halted: impl Fn(&str) -> bool) -> Ranked {
    let cands: Vec<Cand<'_>> = quotes
        .scan()
        .filter(|r| BAND.contains(r.last) && r.trades >= MIN_PRINTS)
        .map(|row| Cand {
            row,
            chg: change_pct(&row),
            dv: row.last.to_f64() * row.volume as f64,
        })
        .collect();
    let by_symbol = |a: &Cand<'_>, b: &Cand<'_>| a.row.symbol.cmp(b.row.symbol);
    let by_dv = |a: &Cand<'_>, b: &Cand<'_>| b.dv.total_cmp(&a.dv).then_with(|| by_symbol(a, b));
    let gainers = top(
        &cands,
        |c| c.chg > 0.0 && c.dv >= GAINERS_MIN_DOLLAR_VOLUME,
        |a, b| b.chg.total_cmp(&a.chg).then_with(|| by_dv(a, b)),
    );
    let bull = top(&cands, |c| c.chg > 0.0, by_dv);
    let bear = top(&cands, |c| c.chg < 0.0, by_dv);
    let mut out = Ranked::default();
    for (slot, picked) in [gainers, bull, bear].into_iter().enumerate() {
        for i in picked {
            let c = &cands[i];
            let symbol = c.row.symbol.clone();
            out.lists[slot].push(symbol.clone());
            out.rows.entry(symbol.clone()).or_insert_with(|| Row {
                halted: halted(&symbol),
                symbol,
                price: c.row.last.micros(),
                prev_close: c.row.prev_close.map(|p| p.micros()),
                reference: c.row.reference.micros(),
                change_pct: c.chg,
                dollar_volume: c.dv.round() as u64,
                volume: c.row.volume,
                trades: c.row.trades,
                basis: c.row.basis,
                runner: None,
            });
        }
    }
    out
}

/// What an update says beyond the previous ranking.
#[derive(Debug, Default, PartialEq)]
pub struct Diff {
    /// The lists whose order or membership changed (whole).
    pub lists: [Option<Vec<Arc<str>>>; 3],
    /// Members whose row changed or that entered, by symbol.
    pub rows: Vec<Arc<str>>,
    /// Symbols that were members and are in no list now, by symbol.
    pub gone: Vec<Arc<str>>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.lists.iter().all(Option::is_none) && self.rows.is_empty() && self.gone.is_empty()
    }
}

pub fn diff(prev: &Ranked, next: &Ranked) -> Diff {
    let mut d = Diff::default();
    for l in List::ALL {
        if prev.list(l) != next.list(l) {
            d.lists[l as usize] = Some(next.list(l).to_vec());
        }
    }
    d.rows = next
        .rows
        .iter()
        .filter(|(s, r)| prev.rows.get(*s) != Some(*r))
        .map(|(s, _)| s.clone())
        .collect();
    d.rows.sort();
    d.gone = prev
        .rows
        .keys()
        .filter(|s| !next.rows.contains_key(*s))
        .cloned()
        .collect();
    d.gone.sort();
    d
}

/// At most one ranking per [`MIN_GAP`] of wall time.
#[derive(Debug, Default)]
pub struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    /// Whether a ranking may run at `now`; if so, `now` becomes the last one.
    pub fn ready(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|l| now.saturating_duration_since(l) < MIN_GAP)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// The market's side of the channel: the last ranking (what snapshots are cut from and what the
/// next update is a diff against), the day lines the last update carried, and the frames'
/// sequence.
#[derive(Debug, Default)]
pub struct Board {
    pub(crate) last: Ranked,
    pub(crate) lines: crate::day_line::Published,
    /// Bumped whenever the ranking changes and read by every snapshot: an update with a
    /// generation at or below a connection's snapshot is already in it. Not the engine seq,
    /// which stands still while a replay is paused.
    pub(crate) generation: u64,
    pub(crate) throttle: Throttle,
    /// The `sessions` field as the last tick computed it ([`sessions_json`]).
    pub(crate) sessions: Value,
    /// Top Gainers by session, by [`SessionKind`] index (module docs).
    pub(crate) by_session: [SessionBoard; 4],
}

/// One session's side of the channel: [`Board`]'s twin for its single `gainers` list.
#[derive(Debug, Default)]
pub struct SessionBoard {
    /// The session the last ranking was of (`None` without a market clock).
    pub(crate) info: Option<SessionInfo>,
    pub(crate) last: Ranked,
    pub(crate) lines: crate::day_line::Published,
    /// As [`Board::generation`], per session.
    pub(crate) generation: u64,
}

/// Where a session of the current trading date stands at the market clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Upcoming,
    Live,
    Closed,
}

impl SessionState {
    pub fn key(self) -> &'static str {
        match self {
            SessionState::Upcoming => "upcoming",
            SessionState::Live => "live",
            SessionState::Closed => "closed",
        }
    }
}

/// A session of the current trading date (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: SessionId,
    pub start: UnixNanos,
    pub end: UnixNanos,
    pub state: SessionState,
}

impl SessionInfo {
    /// The ET wall-clock range: "20:00–04:00" (an en dash).
    pub fn range(&self) -> String {
        let hm = |t: UnixNanos| {
            let l = t.to_utc().with_timezone(&New_York);
            format!("{:02}:{:02}", l.hour(), l.minute())
        };
        format!("{}\u{2013}{}", hm(self.start), hm(self.end))
    }
}

/// The trading date of `now` and its sessions, in order (module docs: overnight is the date it
/// precedes). `trading_date` always returns a trading day, so all four are there.
pub fn sessions_at(now: UnixNanos) -> (NaiveDate, Vec<SessionInfo>) {
    let date = trading_date(now);
    let list = SessionKind::ALL
        .iter()
        .filter_map(|&k| {
            let id = SessionId::new(date, k);
            let (start, end) = session_bounds(id)?;
            let state = if now < start {
                SessionState::Upcoming
            } else if now < end {
                SessionState::Live
            } else {
                SessionState::Closed
            };
            Some(SessionInfo {
                id,
                start,
                end,
                state,
            })
        })
        .collect();
    (date, list)
}

/// The `sessions` field of the day frames (module docs, "Wire"); null without a clock.
pub fn sessions_json(now: Option<UnixNanos>) -> Value {
    let Some(now) = now else {
        return Value::Null;
    };
    let (date, list) = sessions_at(now);
    let live = list
        .iter()
        .find(|s| s.state == SessionState::Live)
        .map(|s| s.id.kind.as_str());
    json!({
        "date": date.format("%Y-%m-%d").to_string(),
        "live": live,
        "list": list.iter().map(|s| json!({
            "session": s.id.kind.as_str(),
            "range": s.range(),
            "state": s.state.key(),
        })).collect::<Vec<_>>(),
    })
}

/// A session candidate with what its list sorts by.
struct SessionCand<'a> {
    row: SessionScanRow<'a>,
    chg: f64,
    dv: f64,
}

/// Ranks one session's Top Gainers from the board's tallies for session `id` (module docs): one
/// pass over the board, then the same partial selection as [`rank`].
pub fn rank_session(quotes: &QuoteBoard, id: SessionId, halted: impl Fn(&str) -> bool) -> Ranked {
    let mut cands: Vec<SessionCand<'_>> = quotes
        .scan_session(id)
        .filter(|r| BAND.contains(r.last) && r.trades >= MIN_PRINTS && r.first.micros() > 0)
        .filter_map(|row| {
            let first = row.first.micros() as f64;
            let pct = (row.last.micros() as f64 - first) / first * 100.0;
            let chg = (pct * 1000.0).round() / 1000.0;
            let dv = row.last.to_f64() * row.volume as f64;
            (chg > 0.0 && dv >= GAINERS_MIN_DOLLAR_VOLUME).then_some(SessionCand { row, chg, dv })
        })
        .collect();
    let by = |a: &SessionCand<'_>, b: &SessionCand<'_>| {
        b.chg
            .total_cmp(&a.chg)
            .then_with(|| b.dv.total_cmp(&a.dv))
            .then_with(|| a.row.symbol.cmp(b.row.symbol))
    };
    if cands.len() > LIMIT {
        cands.select_nth_unstable_by(LIMIT - 1, by);
        cands.truncate(LIMIT);
    }
    cands.sort_by(by);
    let mut out = Ranked::default();
    for c in cands {
        let symbol = c.row.symbol.clone();
        out.lists[List::Gainers as usize].push(symbol.clone());
        out.rows.insert(
            symbol.clone(),
            Row {
                halted: halted(&symbol),
                symbol,
                price: c.row.last.micros(),
                prev_close: None,
                reference: c.row.first.micros(),
                change_pct: c.chg,
                dollar_volume: c.dv.round() as u64,
                volume: c.row.volume,
                trades: c.row.trades,
                basis: crate::quotes::PcBasis::Raw,
                runner: None,
            },
        );
    }
    out
}

/// A session frame's header fields (module docs, "Wire").
fn session_header(m: &mut Map<String, Value>, kind: SessionKind, info: Option<&SessionInfo>) {
    m.insert("session".into(), json!(kind.as_str()));
    m.insert(
        "date".into(),
        json!(info.map(|i| i.id.date.format("%Y-%m-%d").to_string())),
    );
    m.insert("state".into(), json!(info.map(|i| i.state.key())));
    m.insert("range".into(), json!(info.map(SessionInfo::range)));
}

/// A whole `movers.session.snapshot` body (lines are added by the caller).
pub fn session_snapshot_frame(
    t: Option<i64>,
    kind: SessionKind,
    info: Option<&SessionInfo>,
    r: &Ranked,
) -> Value {
    let mut v = json!({"type": "movers.session.snapshot", "t": t});
    let m = v.as_object_mut().expect("object");
    session_header(m, kind, info);
    m.insert("gainers".into(), strs(r.list(List::Gainers)));
    m.insert(
        "rows".into(),
        Value::Array(r.sorted_rows().into_iter().map(Row::json).collect()),
    );
    v
}

/// The `movers.session.update` for `d` (as [`update_frame`]), also sent when only the header
/// changed (`header_changed`: the session opened or closed, or the trading date moved on).
pub fn session_update_frame(
    t: Option<i64>,
    kind: SessionKind,
    info: Option<&SessionInfo>,
    d: &Diff,
    decorated: Value,
    header_changed: bool,
) -> Option<Value> {
    let mut v = update_frame(t, d, decorated, None)
        .or_else(|| header_changed.then(|| json!({"t": t, "rows": []})))?;
    let m = v.as_object_mut().expect("object");
    m.insert("type".into(), json!("movers.session.update"));
    m.remove("bull");
    m.remove("bear");
    session_header(m, kind, info);
    Some(v)
}

/// Symbols as a JSON array.
fn strs(l: &[Arc<str>]) -> Value {
    Value::Array(l.iter().map(|s| Value::String(s.to_string())).collect())
}

/// A whole `movers.snapshot` body from `r` (day lines are added by the caller).
pub fn snapshot_frame(t: Option<i64>, r: &Ranked, sessions: &Value) -> Value {
    let mut v = json!({"type": "movers.snapshot", "t": t});
    let m = v.as_object_mut().expect("object");
    if !sessions.is_null() {
        m.insert("sessions".into(), sessions.clone());
    }
    for l in List::ALL {
        m.insert(l.key().into(), strs(r.list(l)));
    }
    m.insert(
        "rows".into(),
        Value::Array(r.sorted_rows().into_iter().map(Row::json).collect()),
    );
    v
}

/// A row's last-minute move (percent) for its line's tail: `price` (micros) against the close two
/// 30 s points back, so about a minute ago; `None` for a line shorter than that. Rounded to the
/// 0.1 % the label shows, halves up as the clients round, so nothing downstream rounds twice.
pub fn tail_1m_pct(price: i64, closes: &[i64]) -> Option<f64> {
    let back = *closes.get(closes.len().checked_sub(2)?)?;
    if back <= 0 {
        return None;
    }
    let pct = (price as f64 / back as f64 - 1.0) * 100.0;
    Some((pct * 10.0 + 0.5).floor() / 10.0)
}

/// Every member's row of `r`, for [`crate::day_line::decorate`] to put the lines on before
/// [`update_frame`] keeps the ones to send.
pub fn member_rows(r: &Ranked) -> Value {
    json!({"rows": r.sorted_rows().into_iter().map(Row::json).collect::<Vec<_>>()})
}

/// The `movers.update` for `d`, from the members' decorated rows: a row goes out when the diff
/// names it or its day-line slice has points; `sessions` when the session field changed (module
/// docs, "Top Gainers by trading session"). `None` when there is nothing to say.
pub fn update_frame(
    t: Option<i64>,
    d: &Diff,
    decorated: Value,
    sessions: Option<&Value>,
) -> Option<Value> {
    let named: HashSet<&str> = d.rows.iter().map(|s| &**s).collect();
    let rows: Vec<Value> = match decorated {
        Value::Object(mut m) => match m.remove("rows") {
            Some(Value::Array(rows)) => rows
                .into_iter()
                .filter(|r| {
                    r["symbol"].as_str().is_some_and(|s| named.contains(s))
                        || r["day_line"].as_array().is_some_and(|l| !l.is_empty())
                })
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    if d.is_empty() && rows.is_empty() && sessions.is_none() {
        return None;
    }
    let mut v = json!({"type": "movers.update", "t": t, "rows": rows});
    let m = v.as_object_mut().expect("object");
    if let Some(s) = sessions {
        m.insert("sessions".into(), s.clone());
    }
    for l in List::ALL {
        if let Some(list) = &d.lists[l as usize] {
            m.insert(l.key().into(), strs(list));
        }
    }
    if !d.gone.is_empty() {
        m.insert("gone".into(), strs(&d.gone));
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_line::{Published, Source};
    use crate::quotes::Counted;
    use chart_engine::ChartEngine;
    use chrono::NaiveDate;
    use market_archive::PrevCloses;
    use market_events::session::et;
    use market_events::{MarketEvent, Price, Source as Feed, Tape, Trade, UnixNanos};

    fn at(h: u32, m: u32, s: u32) -> UnixNanos {
        et(NaiveDate::from_ymd_opt(2026, 10, 15).unwrap(), h, m, s, 0).unwrap()
    }

    const BOTH: Counted = Counted {
        ohlc: true,
        volume: true,
    };

    /// A board row: opens at `open_cents` (premarket first print) and trades `prints` prints of
    /// `size` shares, the last at `last_cents`.
    fn put(
        b: &mut QuoteBoard,
        sym: &str,
        open_cents: i64,
        last_cents: i64,
        prints: u64,
        size: u64,
    ) {
        b.apply_trade(
            &Trade::new(sym, at(8, 0, 0), Price::from_cents(open_cents), size, 1),
            BOTH,
        );
        for i in 1..prints {
            b.apply_trade(
                &Trade::new(
                    sym,
                    at(8, 0, 1 + (i % 50) as u32),
                    Price::from_cents(last_cents),
                    size,
                    1 + i,
                ),
                BOTH,
            );
        }
    }

    fn syms(l: &[Arc<str>]) -> Vec<&str> {
        l.iter().map(|s| &**s).collect()
    }

    #[test]
    fn lists_keep_the_band_the_print_floor_and_rank_by_their_key() {
        let mut b = QuoteBoard::new();
        // Gainers: change %, $250K floor. UP50 +50% on $300K, UP10 +10% on $1M, THIN +90% on $20K.
        put(&mut b, "UP50", 200, 300, 100, 1_000); // 100 × 1,000 × $3 = $300K
        put(&mut b, "UP10", 1_000, 1_100, 100, 1_000); // $1.1M
        put(&mut b, "THIN", 100, 190, 100, 100); // $19K: up, but not a gainer
        put(&mut b, "FEW", 100, 500, 99, 100_000); // 99 prints: nowhere
        put(&mut b, "PRICY", 2_400, 2_600, 200, 10_000); // $26: outside the band
        put(&mut b, "DOWN", 1_000, 800, 100, 10_000); // −20% on $8M
        put(&mut b, "DIP", 500, 490, 100, 1_000); // −2% on $490K
        put(&mut b, "FLAT", 500, 500, 100, 1_000_000); // 0%: neither bull nor bear
        let r = rank(&b, |_| false);
        assert_eq!(syms(r.list(List::Gainers)), ["UP50", "UP10", "FLAT"][..2]);
        assert_eq!(syms(r.list(List::Bull)), ["UP10", "UP50", "THIN"]);
        assert_eq!(syms(r.list(List::Bear)), ["DOWN", "DIP"]);
        let up = &r.rows[&Arc::from("UP50")];
        assert_eq!(up.price, 3_000_000);
        assert_eq!(up.change_pct, 50.0);
        assert_eq!(up.dollar_volume, 300_000 - 2 * 1_000 + 2_000);
        assert_eq!(up.trades, 100);
        assert!(!r.rows.contains_key("FEW") && !r.rows.contains_key("PRICY"));
        assert!(!r.rows.contains_key("FLAT"), "FLAT is in no list: no row");
    }

    #[test]
    fn the_previous_close_is_the_reference_when_known_and_ties_break_stably() {
        let mut closes = market_archive::DailyCloses::new();
        closes
            .entry(NaiveDate::from_ymd_opt(2026, 10, 14).unwrap())
            .or_default()
            .insert("PCUP".into(), 2.0);
        let mut b = QuoteBoard::with_closes(Arc::new(PrevCloses::new(&closes).0));
        // Opened at $5 and fell to $4, but closed yesterday at $2: +100%, a bull.
        put(&mut b, "PCUP", 500, 400, 100, 1_000);
        // Two equal rows rank by symbol.
        put(&mut b, "BBB", 100, 200, 100, 2_000);
        put(&mut b, "AAA", 100, 200, 100, 2_000);
        let r = rank(&b, |s| s == "AAA");
        assert_eq!(r.rows[&Arc::from("PCUP")].change_pct, 100.0);
        assert_eq!(r.rows[&Arc::from("PCUP")].prev_close, Some(2_000_000));
        assert_eq!(
            syms(r.list(List::Bull)),
            ["AAA", "BBB", "PCUP"],
            "equal dollar volume: by symbol"
        );
        assert!(r.rows[&Arc::from("AAA")].halted);
        assert_eq!(r.rows[&Arc::from("AAA")].json()["halted"], true);
        assert!(r.rows[&Arc::from("BBB")].json().get("halted").is_none());
    }

    #[test]
    fn each_list_keeps_its_top_twenty_five() {
        let mut b = QuoteBoard::new();
        for i in 0..60i64 {
            put(
                &mut b,
                &format!("U{i:02}"),
                100,
                101 + i,
                100,
                10_000 + i as u64,
            );
            put(
                &mut b,
                &format!("D{i:02}"),
                2_000,
                1_000 - i,
                100,
                10_000 + i as u64,
            );
        }
        let r = rank(&b, |_| false);
        for l in List::ALL {
            assert_eq!(r.list(l).len(), LIMIT, "{l:?}");
        }
        // Top change and top dollar volume both go to the last ones added.
        assert_eq!(&*r.list(List::Gainers)[0], "U59");
        assert_eq!(&*r.list(List::Gainers)[LIMIT - 1], "U35");
        assert_eq!(&*r.list(List::Bull)[0], "U59");
        assert_eq!(
            &*r.list(List::Bear)[0],
            "D00",
            "$10 × volume beats $9.41 × a bit more"
        );
        assert!(r.rows.len() <= 3 * LIMIT);
    }

    #[test]
    fn the_diff_names_changed_and_entering_rows_changed_lists_and_gone_symbols() {
        let mut b = QuoteBoard::new();
        put(&mut b, "AAA", 100, 200, 100, 10_000);
        put(&mut b, "BBB", 100, 150, 100, 10_000);
        let first = rank(&b, |_| false);
        let d = diff(&Ranked::default(), &first);
        assert_eq!(syms(&d.rows), ["AAA", "BBB"], "everything enters");
        assert!(d.lists[List::Bull as usize].is_some() && d.lists[List::Bear as usize].is_none());

        assert!(
            diff(&first, &rank(&b, |_| false)).is_empty(),
            "nothing changed"
        );

        // BBB trades higher (its row changes and it overtakes AAA on dollar volume); CCC enters.
        b.apply_trade(
            &Trade::new("BBB", at(9, 0, 0), Price::from_cents(160), 500_000, 999),
            BOTH,
        );
        put(&mut b, "CCC", 1_000, 900, 100, 1_000);
        let second = rank(&b, |_| false);
        let d = diff(&first, &second);
        assert_eq!(syms(&d.rows), ["BBB", "CCC"]);
        assert_eq!(
            syms(d.lists[List::Bull as usize].as_ref().unwrap()),
            ["BBB", "AAA"]
        );
        assert_eq!(
            syms(d.lists[List::Bear as usize].as_ref().unwrap()),
            ["CCC"]
        );
        assert!(d.gone.is_empty());

        // CCC climbs back to flat: in no list, so gone.
        b.apply_trade(
            &Trade::new("CCC", at(9, 1, 0), Price::from_cents(1_000), 100, 1_000),
            BOTH,
        );
        let third = rank(&b, |_| false);
        let d = diff(&second, &third);
        assert_eq!(syms(&d.gone), ["CCC"]);
        assert_eq!(d.lists[List::Bear as usize], Some(vec![]));
        assert!(
            !third.rows.contains_key("CCC"),
            "nothing kept for a symbol that left"
        );
    }

    #[test]
    fn a_row_carries_its_runner_and_is_sent_again_when_that_changes() {
        let mut b = QuoteBoard::new();
        put(&mut b, "AAA", 100, 200, 100, 10_000);
        put(&mut b, "BBB", 100, 150, 100, 10_000);
        let burst = |lit: bool| crate::rocket::RunnerRef {
            kind: "burst",
            at_ms: 7,
            price: 1.5,
            flame: Some(lit),
        };
        let ranked = |r: Option<crate::rocket::RunnerRef>| {
            let mut x = rank(&b, |_| false);
            x.attach_runners(&r.map(|r| ("AAA".to_string(), r)).into_iter().collect());
            x
        };
        let (none, lit, out) = (
            ranked(None),
            ranked(Some(burst(true))),
            ranked(Some(burst(false))),
        );
        assert_eq!(none.rows["AAA"].json()["runner"], Value::Null);
        assert_eq!(
            lit.rows["AAA"].json()["runner"],
            json!({"kind": "burst", "at": 7, "p": 1.5, "flame": {"lit": true}})
        );
        for (from, to) in [(&none, &lit), (&lit, &out), (&out, &none)] {
            let d = diff(from, to);
            assert_eq!(syms(&d.rows), ["AAA"], "only the row that changed");
            assert!(d.lists.iter().all(Option::is_none));
        }
        assert!(diff(&lit, &lit.clone()).is_empty());
    }

    #[test]
    fn the_last_minute_reads_two_points_back_at_the_labels_tenth() {
        assert_eq!(
            tail_1m_pct(680_000, &[550_000, 600_000, 650_000]),
            Some(13.3)
        );
        assert_eq!(tail_1m_pct(540_000, &[600_000, 650_000]), Some(-10.0));
        assert_eq!(tail_1m_pct(680_000, &[600_000]), None);
        assert_eq!(tail_1m_pct(680_000, &[]), None);
        assert_eq!(tail_1m_pct(680_000, &[0, 650_000]), None);
    }

    #[test]
    fn the_throttle_lets_one_ranking_through_per_gap() {
        let mut t = Throttle::default();
        let t0 = Instant::now();
        assert!(t.ready(t0));
        assert!(!t.ready(t0));
        assert!(!t.ready(t0 + Duration::from_millis(500)));
        assert!(!t.ready(t0 + MIN_GAP - Duration::from_millis(1)));
        assert!(t.ready(t0 + MIN_GAP));
        // Phase-locked ticks a second apart (with jitter either way) always pass.
        let mut t = Throttle::default();
        for (i, jitter) in [0i64, 40, -40, 25, -60, 0].into_iter().enumerate() {
            let at = t0 + Duration::from_millis((1_000 * i as i64 + 100 + jitter) as u64);
            assert!(t.ready(at), "tick {i}");
        }
        // A clock that steps back does not wedge it (saturating), it just waits the gap.
        let mut t = Throttle::default();
        assert!(t.ready(t0 + Duration::from_secs(5)));
        assert!(!t.ready(t0));
    }

    fn engine_trade(e: &mut ChartEngine, sym: &str, t: UnixNanos, cents: i64, seq: u64) {
        e.apply(&MarketEvent::Trade(
            Trade::new(sym, t, Price::from_cents(cents), 100, seq)
                .with_exchange("V")
                .with_tape(Tape::C)
                .with_source(Feed::Fixture),
        ));
    }

    /// The update keeps a member's line continuous across frames (each slice starts where the
    /// last frame's line ended), sends a member whose fields did not change only when its line
    /// gained points, and gives a symbol that left and came back its whole line again.
    #[test]
    fn day_line_slices_stay_continuous_and_a_returning_symbol_gets_its_whole_line() {
        let mut e = ChartEngine::default();
        let closes = PrevCloses::default();
        let mut b = QuoteBoard::new();
        put(&mut b, "AAA", 100, 200, 100, 10_000);
        put(&mut b, "BBB", 100, 150, 100, 10_000);
        engine_trade(&mut e, "AAA", at(4, 0, 5), 100, 1);
        engine_trade(&mut e, "BBB", at(4, 0, 5), 100, 2);
        e.advance_clock(at(4, 1, 1));
        let mut lines = Published::default();
        let mut client: HashMap<String, Vec<i64>> = HashMap::new();
        let step = |client: &mut HashMap<String, Vec<i64>>,
                    e: &ChartEngine,
                    prev: &Ranked,
                    next: &Ranked,
                    lines: &mut Published| {
            let d = diff(prev, next);
            let mut all = member_rows(next);
            crate::day_line::decorate(
                &mut all,
                Source {
                    engine: e,
                    closes: &closes,
                },
                Some(lines),
            );
            let frame = update_frame(Some(0), &d, all, None);
            if let Some(f) = &frame {
                for g in f["gone"].as_array().into_iter().flatten() {
                    client.remove(g.as_str().unwrap());
                }
                for r in f["rows"].as_array().unwrap() {
                    let s = r["symbol"].as_str().unwrap().to_owned();
                    let from = r["day_line_from"].as_u64().unwrap() as usize;
                    let held = client.entry(s).or_default();
                    assert!(held.len() >= from, "a slice the client can place");
                    held.truncate(from);
                    held.extend(
                        r["day_line"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_i64().unwrap()),
                    );
                }
            }
            frame
        };
        let r1 = rank(&b, |_| false);
        let f = step(&mut client, &e, &Ranked::default(), &r1, &mut lines).unwrap();
        assert_eq!(f["rows"].as_array().unwrap().len(), 2);
        assert_eq!(f["rows"][0]["day_line_from"], 0);
        assert_eq!(client["AAA"], vec![1_000_000, 1_000_000]);

        // Nothing changed at all: no frame.
        assert!(step(&mut client, &e, &r1, &r1, &mut lines).is_none());

        // A new completed interval: both rows go out with one point each, fields unchanged.
        engine_trade(&mut e, "AAA", at(4, 1, 10), 120, 3);
        e.advance_clock(at(4, 1, 31));
        let f = step(&mut client, &e, &r1, &r1, &mut lines).unwrap();
        let rows = f["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["day_line_from"], 2);
        assert_eq!(rows[0]["day_line"], json!([1_200_000]));
        assert!(
            f.get("bull").is_none() && f.get("gone").is_none(),
            "no list changed"
        );
        assert_eq!(client["AAA"], vec![1_000_000, 1_000_000, 1_200_000]);

        // BBB leaves (flat on the day), then comes back: whole line again.
        b.apply_trade(
            &Trade::new("BBB", at(9, 0, 0), Price::from_cents(100), 100, 50),
            BOTH,
        );
        let r2 = rank(&b, |_| false);
        let f = step(&mut client, &e, &r1, &r2, &mut lines).unwrap();
        assert_eq!(f["gone"], json!(["BBB"]));
        assert_eq!(lines.len(), 1, "only the members' lines are kept");
        b.apply_trade(
            &Trade::new("BBB", at(9, 0, 1), Price::from_cents(130), 100, 51),
            BOTH,
        );
        let r3 = rank(&b, |_| false);
        let f = step(&mut client, &e, &r2, &r3, &mut lines).unwrap();
        let bbb = f["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["symbol"] == "BBB")
            .unwrap()
            .clone();
        assert_eq!(bbb["day_line_from"], 0);
        assert_eq!(client["BBB"].len(), 3);
        assert_eq!(client["AAA"].len(), 3);
    }

    /// The load check the owner asked for ("we don't want to create any sort of bottleneck"):
    /// one tick on a 13,000-symbol board, every row priced and most of them candidates, and the
    /// day lines of 75 members over a full 04:00–20:00 day. Run with `--nocapture` to print.
    #[test]
    fn tick_cost_on_a_13k_board() {
        let mut b = QuoteBoard::new();
        for i in 0..13_000u64 {
            let sym = format!("S{i:05}");
            let open = 50 + (i % 2_000) as i64;
            let last = open + (i as i64 * 7919 % 400) - 200;
            b.apply_trade(
                &Trade::new(&sym, at(8, 0, 0), Price::from_cents(open), 100, 1),
                BOTH,
            );
            let t = Trade::new(
                &sym,
                at(8, 0, 1),
                Price::from_cents(last.max(1)),
                1_000 + i * 37 % 50_000,
                2,
            );
            b.apply_trade(&t, BOTH);
            // The print floor: only the trade count matters, so add it without 100 calls.
            for k in 0..(if i % 5 == 0 { 10 } else { 120 }) {
                b.apply_trade(
                    &Trade::new(&sym, at(8, 0, 2), Price::from_cents(last.max(1)), 1, 3 + k),
                    Counted {
                        ohlc: false,
                        volume: true,
                    },
                );
            }
        }
        // Warm, then time ranking + diff.
        let mut prev = rank(&b, |_| false);
        let n = 20;
        let t0 = Instant::now();
        for _ in 0..n {
            let next = rank(&b, |_| false);
            let _ = diff(&prev, &next);
            prev = next;
        }
        let per_rank = t0.elapsed() / n;

        // Top Gainers by session: the four sessions of the date, every tick. The fixture's prints
        // are all premarket, so `pre` ranks 13,000 candidates and the other three are the bare
        // scan (the per-tick floor of a session nobody traded yet).
        let ids: Vec<SessionId> = sessions_at(at(9, 0, 0)).1.iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 4);
        let mut prev_s: Vec<Ranked> = ids
            .iter()
            .map(|&id| rank_session(&b, id, |_| false))
            .collect();
        assert_eq!(
            prev_s[SessionKind::Pre as usize].list(List::Gainers).len(),
            LIMIT
        );
        let t2 = Instant::now();
        for _ in 0..n {
            for (k, &id) in ids.iter().enumerate() {
                let next = rank_session(&b, id, |_| false);
                let _ = diff(&prev_s[k], &next);
                prev_s[k] = next;
            }
        }
        let per_sessions = t2.elapsed() / n;

        // The serialization side: 75 members' full-day lines (1,920 points each).
        let mut e = ChartEngine::default();
        let members: Vec<Arc<str>> = prev.rows.keys().cloned().collect();
        let mut seq = 0;
        let mut ts = at(4, 0, 0).0;
        while ts < at(19, 59, 30).0 {
            for (k, s) in members.iter().enumerate() {
                seq += 1;
                engine_trade(
                    &mut e,
                    s,
                    UnixNanos(ts),
                    100 + ((ts / 1_000_000_000 + k as i64) % 97),
                    seq,
                );
            }
            ts += 30_000_000_000;
        }
        e.advance_clock(at(20, 0, 0));
        let closes = PrevCloses::default();
        let src = Source {
            engine: &e,
            closes: &closes,
        };
        let mut lines = Published::default();
        let mut all = member_rows(&prev);
        crate::day_line::decorate(&mut all, src, Some(&mut lines));
        let t1 = Instant::now();
        for _ in 0..n {
            let mut all = member_rows(&prev);
            crate::day_line::decorate(&mut all, src, Some(&mut lines));
            let _ = update_frame(Some(0), &Diff::default(), all, None);
        }
        let per_lines = t1.elapsed() / n;
        eprintln!(
            "movers tick on 13,000 symbols: rank + diff {per_rank:?}; 4 sessions' rank + diff {per_sessions:?}; {} members' day lines + update {per_lines:?}",
            prev.rows.len()
        );
        assert!(
            per_sessions < Duration::from_millis(100),
            "{per_sessions:?}"
        );
        assert!(prev.rows.len() > 25 && prev.rows.len() <= 75);
        // Generous bounds (debug builds, a busy CI box): the point is milliseconds, not seconds.
        assert!(per_rank < Duration::from_millis(100), "{per_rank:?}");
        assert!(per_lines < Duration::from_millis(250), "{per_lines:?}");
    }

    // ---- Top Gainers by trading session (module docs) ----

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn et_at(date: NaiveDate, h: u32, m: u32) -> UnixNanos {
        et(date, h, m, 0, 0).unwrap()
    }

    fn states(now: UnixNanos) -> (NaiveDate, Vec<(SessionKind, SessionState, String)>) {
        let (date, list) = sessions_at(now);
        (
            date,
            list.iter()
                .map(|i| (i.id.kind, i.state, i.range()))
                .collect(),
        )
    }

    use SessionKind::{After, Overnight, Pre, Regular};
    use SessionState::{Closed, Live, Upcoming};

    #[test]
    fn the_sessions_are_the_trading_dates_and_overnight_belongs_to_the_day_it_ends_on() {
        let thu = d(2026, 10, 15);
        // 10:00 Thursday: overnight (Wed 20:00 to Thu 04:00) and pre closed, regular live.
        let (date, s) = states(et_at(thu, 10, 0));
        assert_eq!(date, thu);
        assert_eq!(
            s,
            vec![
                (Overnight, Closed, "20:00\u{2013}04:00".to_string()),
                (Pre, Closed, "04:00\u{2013}09:30".to_string()),
                (Regular, Live, "09:30\u{2013}16:00".to_string()),
                (After, Upcoming, "16:00\u{2013}20:00".to_string()),
            ]
        );
        // 19:59 Thursday: still Thursday, after-hours live.
        assert_eq!(states(et_at(thu, 19, 59)).1[3].1, Live);
        // 20:00 Thursday is Friday's overnight: the date is Friday, the rest of Friday upcoming.
        let (date, s) = states(et_at(thu, 20, 0));
        assert_eq!(date, d(2026, 10, 16));
        assert_eq!(
            s.iter().map(|x| x.1).collect::<Vec<_>>(),
            [Live, Upcoming, Upcoming, Upcoming]
        );
        // Across midnight it is the same session (01:30 Friday).
        let (date, s) = states(et_at(d(2026, 10, 16), 1, 30));
        assert_eq!((date, s[0].1), (d(2026, 10, 16), Live));
        // Friday 21:00 and Saturday: no session, the date stays Friday, all closed.
        for now in [et_at(d(2026, 10, 16), 21, 0), et_at(d(2026, 10, 17), 12, 0)] {
            let (date, s) = states(now);
            assert_eq!(date, d(2026, 10, 16));
            assert!(s.iter().all(|x| x.1 == Closed), "{s:?}");
        }
        // Sunday 20:00 opens Monday's overnight.
        let (date, s) = states(et_at(d(2026, 10, 18), 20, 0));
        assert_eq!((date, s[0].1), (d(2026, 10, 19), Live));
    }

    #[test]
    fn session_bounds_follow_dst_and_early_closes() {
        // Spring forward (Sun 2026-03-08): Monday's overnight starts Sunday 20:00 EDT = 00:00Z,
        // the wall-clock range stays 20:00 to 04:00.
        let (date, list) = sessions_at(et_at(d(2026, 3, 9), 3, 0));
        assert_eq!(date, d(2026, 3, 9));
        assert_eq!(list[0].state, SessionState::Live);
        assert_eq!(
            list[0].start,
            UnixNanos::utc(d(2026, 3, 9), 0, 0, 0, 0).unwrap()
        );
        assert_eq!(list[0].range(), "20:00\u{2013}04:00");
        // The Friday before is EST: its regular session opens at 14:30Z.
        let (_, fri) = sessions_at(et_at(d(2026, 3, 6), 10, 0));
        assert_eq!(
            fri[2].start,
            UnixNanos::utc(d(2026, 3, 6), 14, 30, 0, 0).unwrap()
        );
        // Fall back (Sun 2026-11-01): Monday's overnight starts at 01:00Z and lasts 8 h.
        let (_, mon) = sessions_at(et_at(d(2026, 11, 2), 2, 0));
        assert_eq!(
            mon[0].start,
            UnixNanos::utc(d(2026, 11, 2), 1, 0, 0, 0).unwrap()
        );
        assert_eq!(mon[0].end.0 - mon[0].start.0, 8 * 3600 * 1_000_000_000);
        // Early close (day after Thanksgiving): regular 09:30 to 13:00, after 13:00 to 17:00.
        let (_, s) = states(et_at(d(2026, 11, 27), 14, 0));
        assert_eq!(s[2], (Regular, Closed, "09:30\u{2013}13:00".to_string()));
        assert_eq!(s[3], (After, Live, "13:00\u{2013}17:00".to_string()));
        // 18:00 that day is no session: all closed (Saturday is next).
        assert!(
            states(et_at(d(2026, 11, 27), 18, 0))
                .1
                .iter()
                .all(|x| x.1 == Closed)
        );
        // Thanksgiving itself: the date is the Wednesday before, all closed.
        let (date, s) = states(et_at(d(2026, 11, 26), 12, 0));
        assert_eq!(date, d(2026, 11, 25));
        assert!(s.iter().all(|x| x.1 == Closed));
    }

    /// `prints` prints of `size` shares a second apart from `ts`, the first at `first_cents`, the
    /// rest at `last_cents`.
    fn session_prints(
        b: &mut QuoteBoard,
        sym: &str,
        ts: UnixNanos,
        first_cents: i64,
        last_cents: i64,
        prints: u64,
        size: u64,
    ) {
        for i in 0..prints {
            let c = if i == 0 { first_cents } else { last_cents };
            let t = Trade::new(
                sym,
                ts.add_nanos(i as i64 * 1_000_000_000),
                Price::from_cents(c),
                size,
                i + 1,
            );
            b.apply_trade(&t, BOTH);
        }
    }

    fn sid(date: NaiveDate, kind: SessionKind) -> SessionId {
        SessionId::new(date, kind)
    }

    #[test]
    fn a_session_ranks_from_its_first_trade_with_its_own_volume_and_prints() {
        let thu = d(2026, 10, 15);
        let mut b = QuoteBoard::new();
        // RUN: overnight $1.00 to $1.20 (+20 %), pre opens $2.00 and ends $3.00 (+50 %), regular
        // $3.00 to $3.30 (+10 %).
        session_prints(
            &mut b,
            "RUN",
            et_at(d(2026, 10, 14), 21, 0),
            100,
            120,
            300,
            10_000,
        );
        session_prints(&mut b, "RUN", et_at(thu, 5, 0), 200, 300, 150, 1_000);
        session_prints(&mut b, "RUN", et_at(thu, 10, 0), 300, 330, 120, 1_000);
        // THIN: +80 % in pre but only $19.8K traded in it (its regular volume is large).
        session_prints(&mut b, "THIN", et_at(thu, 5, 0), 100, 180, 110, 100);
        session_prints(&mut b, "THIN", et_at(thu, 10, 0), 180, 180, 200, 100_000);
        // FEW: 99 prints in pre (the floor is counted within the session), 300 in regular.
        session_prints(&mut b, "FEW", et_at(thu, 5, 0), 100, 300, 99, 10_000);
        session_prints(&mut b, "FEW", et_at(thu, 10, 0), 300, 301, 300, 10_000);
        // DOWN in pre: never a gainer.
        session_prints(&mut b, "DOWN", et_at(thu, 5, 0), 500, 400, 200, 10_000);
        // PRICY: last above $25 in regular.
        session_prints(
            &mut b,
            "PRICY",
            et_at(thu, 10, 0),
            2_000,
            2_600,
            200,
            10_000,
        );

        let pre = rank_session(&b, sid(thu, Pre), |s| s == "RUN");
        assert_eq!(syms(pre.list(List::Gainers)), ["RUN"]);
        let r = &pre.rows[&Arc::from("RUN")];
        assert_eq!(r.reference, 2_000_000, "the session's first trade");
        assert_eq!(r.change_pct, 50.0);
        assert_eq!(r.trades, 150);
        assert_eq!(r.volume, 150_000);
        assert_eq!(r.dollar_volume, 450_000);
        assert_eq!(r.prev_close, None);
        assert!(r.halted, "flagged, as in the day list");
        let j = r.json();
        assert!(j.get("pc").is_none() && j["ref"] == 2_000_000 && j["halted"] == true);
        assert!(pre.list(List::Bull).is_empty() && pre.list(List::Bear).is_empty());

        // Regular: RUN +10 %, FEW +0.333 %; THIN flat in it; PRICY out of the band.
        let reg = rank_session(&b, sid(thu, Regular), |_| false);
        assert_eq!(syms(reg.list(List::Gainers)), ["RUN", "FEW"]);
        assert_eq!(reg.rows[&Arc::from("RUN")].change_pct, 10.0);
        assert_eq!(reg.rows[&Arc::from("FEW")].change_pct, 0.333);
        assert_eq!(reg.rows[&Arc::from("FEW")].trades, 300);

        // The overnight that ended at 04:00 Thursday is Thursday's.
        let night = rank_session(&b, sid(thu, Overnight), |_| false);
        assert_eq!(syms(night.list(List::Gainers)), ["RUN"]);
        assert_eq!(night.rows[&Arc::from("RUN")].change_pct, 20.0);
        // Nothing traded after-hours, and Wednesday's overnight is another session.
        assert!(rank_session(&b, sid(thu, After), |_| false).rows.is_empty());
        assert!(
            rank_session(&b, sid(d(2026, 10, 14), Overnight), |_| false)
                .rows
                .is_empty()
        );
        // The day list is unchanged by the tallies: with no closes file its reference is the
        // regular open ($3.00), the board's own rule, and the day volume is every session's.
        let day = &rank(&b, |_| false).rows[&Arc::from("RUN")];
        assert_eq!((day.change_pct, day.trades), (10.0, 570));
    }

    #[test]
    fn a_session_list_keeps_its_top_twenty_five_by_change_then_dollar_volume() {
        let thu = d(2026, 10, 15);
        let mut b = QuoteBoard::new();
        for i in 0..40i64 {
            session_prints(
                &mut b,
                &format!("U{i:02}"),
                et_at(thu, 16, 1),
                100,
                110 + i,
                100,
                10_000,
            );
        }
        // Two equal moves: the bigger dollar volume first.
        session_prints(&mut b, "EQA", et_at(thu, 16, 1), 100, 200, 100, 10_000);
        session_prints(&mut b, "EQB", et_at(thu, 16, 1), 100, 200, 100, 20_000);
        let r = rank_session(&b, sid(thu, After), |_| false);
        let l = r.list(List::Gainers);
        assert_eq!(l.len(), LIMIT);
        assert_eq!(syms(&l[..3]), ["EQB", "EQA", "U39"]);
        assert_eq!(&*l[LIMIT - 1], "U17");
        assert_eq!(r.rows.len(), LIMIT);
    }

    #[test]
    fn a_new_instance_of_a_session_starts_its_tally_over_and_a_late_old_print_is_ignored() {
        let thu = d(2026, 10, 15);
        let fri = d(2026, 10, 16);
        let mut b = QuoteBoard::new();
        session_prints(&mut b, "AAA", et_at(thu, 16, 30), 100, 200, 200, 10_000);
        assert_eq!(
            syms(rank_session(&b, sid(thu, After), |_| false).list(List::Gainers)),
            ["AAA"]
        );
        // Friday's overnight (Thursday 20:00 on) does not touch Thursday's after-hours tally.
        session_prints(&mut b, "AAA", et_at(thu, 21, 0), 200, 150, 200, 10_000);
        assert_eq!(
            b.session_tally("AAA", After).unwrap().id,
            Some(sid(thu, After))
        );
        let night = b.session_tally("AAA", Overnight).unwrap();
        assert_eq!(
            (night.id, night.first),
            (Some(sid(fri, Overnight)), Some(Price::from_cents(200)))
        );
        // Friday after-hours replaces Thursday's; a late Thursday after-hours print is ignored.
        session_prints(&mut b, "AAA", et_at(fri, 16, 5), 150, 160, 1, 10);
        let late = Trade::new("AAA", et_at(thu, 19, 0), Price::from_cents(900), 10, 999);
        b.apply_trade(&late, BOTH);
        let t = b.session_tally("AAA", After).unwrap();
        assert_eq!(
            (t.id, t.trades, t.last),
            (Some(sid(fri, After)), 1, Some(Price::from_cents(150)))
        );
        // An out-of-order earlier print of the same session becomes its first.
        let early = Trade::new("AAA", et_at(fri, 16, 1), Price::from_cents(140), 10, 1_000);
        b.apply_trade(&early, BOTH);
        let t = b.session_tally("AAA", After).unwrap();
        assert_eq!(
            (t.first, t.last, t.trades),
            (
                Some(Price::from_cents(140)),
                Some(Price::from_cents(150)),
                2
            )
        );
    }

    #[test]
    fn session_tallies_survive_a_restart_and_an_old_summary_keeps_its_rows_out() {
        let thu = d(2026, 10, 15);
        let mut b = QuoteBoard::new();
        session_prints(&mut b, "AAA", et_at(thu, 5, 0), 100, 200, 200, 10_000);
        let saved = b.export();
        assert_eq!(saved[0].sessions.len(), 1);
        let text = serde_json::to_string(&saved).unwrap();
        let mut again = QuoteBoard::new();
        again.restore(&serde_json::from_str::<Vec<market_archive::LiveQuote>>(&text).unwrap());
        assert_eq!(
            rank_session(&again, sid(thu, Pre), |_| false),
            rank_session(&b, sid(thu, Pre), |_| false)
        );

        // A summary from an older server has no tallies: a print after the restart must not
        // become the session's "first", so the row stays out until its history loads.
        let mut old = saved.clone();
        old[0].sessions.clear();
        let old_text = serde_json::to_string(&old).unwrap();
        assert!(
            !old_text.contains("sessions"),
            "empty tallies are not written"
        );
        let mut restored = QuoteBoard::new();
        restored.restore(&old);
        session_prints(
            &mut restored,
            "AAA",
            et_at(thu, 6, 0),
            150,
            300,
            150,
            10_000,
        );
        assert!(
            rank_session(&restored, sid(thu, Pre), |_| false)
                .rows
                .is_empty()
        );
        restored.replace_from("AAA", &b);
        assert_eq!(
            syms(rank_session(&restored, sid(thu, Pre), |_| false).list(List::Gainers)),
            ["AAA"]
        );
        // ...or until its trading date moves on (Friday's sessions are tallied from their start).
        let mut rolled = QuoteBoard::new();
        rolled.restore(&old);
        session_prints(&mut rolled, "AAA", et_at(thu, 21, 0), 100, 150, 150, 10_000);
        let fri_night = rank_session(&rolled, sid(d(2026, 10, 16), Overnight), |_| false);
        assert_eq!(syms(fri_night.list(List::Gainers)), ["AAA"]);
    }

    #[test]
    fn session_frames_carry_the_header_and_the_day_frames_carry_sessions() {
        let thu = d(2026, 10, 15);
        let mut b = QuoteBoard::new();
        session_prints(&mut b, "AAA", et_at(thu, 5, 0), 100, 200, 200, 10_000);
        let now = et_at(thu, 6, 0);
        let (_, infos) = sessions_at(now);
        let pre = infos[Pre as usize];
        let r = rank_session(&b, pre.id, |_| false);
        let snap = session_snapshot_frame(Some(1), Pre, Some(&pre), &r);
        assert_eq!(snap["type"], "movers.session.snapshot");
        assert_eq!(snap["session"], "pre");
        assert_eq!(snap["date"], "2026-10-15");
        assert_eq!(snap["state"], "live");
        assert_eq!(snap["range"], "04:00\u{2013}09:30");
        assert_eq!(snap["gainers"], json!(["AAA"]));
        assert_eq!(snap["rows"][0]["ref"], 1_000_000);
        assert!(snap.get("bull").is_none() && snap.get("bear").is_none());

        // Nothing changed: no update, unless the header did (the session closed).
        let same = diff(&r, &r);
        assert!(
            session_update_frame(Some(2), Pre, Some(&pre), &same, member_rows(&r), false).is_none()
        );
        let closed = SessionInfo {
            state: SessionState::Closed,
            ..pre
        };
        let u = session_update_frame(Some(2), Pre, Some(&closed), &same, member_rows(&r), true)
            .unwrap();
        assert_eq!(u["type"], "movers.session.update");
        assert_eq!(u["state"], "closed");
        assert_eq!(u["rows"], json!([]));
        assert!(u.get("gainers").is_none());
        // A change: the list whole and the row, `gone` as in the day update.
        let entered = diff(&Ranked::default(), &r);
        let u = session_update_frame(Some(3), Pre, Some(&pre), &entered, member_rows(&r), false)
            .unwrap();
        assert_eq!(u["gainers"], json!(["AAA"]));
        assert_eq!(u["rows"][0]["symbol"], "AAA");
        assert!(u.get("bull").is_none() && u.get("bear").is_none());
        let left = diff(&r, &Ranked::default());
        let u = session_update_frame(Some(4), Pre, Some(&pre), &left, json!({"rows": []}), false)
            .unwrap();
        assert_eq!(u["gone"], json!(["AAA"]));
        // Without a clock the header is null.
        let s = session_snapshot_frame(None, After, None, &Ranked::default());
        assert!(s["date"].is_null() && s["state"].is_null() && s["range"].is_null());

        // The day frames: `sessions` in the snapshot, and in an update only when it changed.
        let sj = sessions_json(Some(now));
        assert_eq!(sj["date"], "2026-10-15");
        assert_eq!(sj["live"], "pre");
        assert_eq!(
            sj["list"][0],
            json!({"session": "overnight", "range": "20:00\u{2013}04:00", "state": "closed"})
        );
        assert_eq!(sj["list"][3]["state"], "upcoming");
        let day = rank(&b, |_| false);
        assert_eq!(snapshot_frame(Some(1), &day, &sj)["sessions"], sj);
        assert!(
            snapshot_frame(Some(1), &day, &Value::Null)
                .get("sessions")
                .is_none()
        );
        let none = diff(&day, &day);
        assert!(update_frame(Some(1), &none, member_rows(&day), None).is_none());
        let u = update_frame(Some(1), &none, member_rows(&day), Some(&sj)).unwrap();
        assert_eq!(u["sessions"]["live"], "pre");
        assert!(sessions_json(None).is_null());
        // Between sessions nothing is live.
        assert!(sessions_json(Some(et_at(d(2026, 10, 17), 12, 0)))["live"].is_null());
    }

    /// The session line: the session's own 30 s closes, the baseline its first price.
    #[test]
    fn session_rows_carry_the_sessions_own_line() {
        let thu = d(2026, 10, 15);
        let mut e = ChartEngine::default();
        engine_trade(&mut e, "AAA", et_at(thu, 3, 59), 100, 1);
        engine_trade(&mut e, "AAA", et(thu, 4, 0, 5, 0).unwrap(), 200, 2);
        engine_trade(&mut e, "AAA", et(thu, 4, 0, 40, 0).unwrap(), 250, 3);
        e.advance_clock(et(thu, 4, 1, 1, 0).unwrap());
        let mut b = QuoteBoard::new();
        session_prints(
            &mut b,
            "AAA",
            et(thu, 4, 0, 5, 0).unwrap(),
            200,
            250,
            200,
            10_000,
        );
        let r = rank_session(&b, sid(thu, Pre), |_| false);
        let mut snap = session_snapshot_frame(Some(0), Pre, None, &r);
        crate::day_line::decorate_session(&mut snap, &e, sid(thu, Pre), None);
        let row = &snap["rows"][0];
        assert_eq!(row["day_line_start"], et_at(thu, 4, 0).0);
        assert_eq!(row["day_line"], json!([2_000_000, 2_500_000]));
        assert_eq!(
            row["prev_close"], 2_000_000,
            "the baseline is the session's first trade"
        );
        let mut night = session_snapshot_frame(Some(0), Overnight, None, &r);
        crate::day_line::decorate_session(&mut night, &e, sid(thu, Overnight), None);
        assert_eq!(night["rows"][0]["day_line"], json!([1_000_000, 1_000_000]));
    }
}
