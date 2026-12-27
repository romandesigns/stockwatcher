//! # paper-broker
//!
//! The simulated broker behind chart trading (docs/architecture/chart-trading-sim.md is the
//! contract). One paper account: orders, matching against the tape, signed positions, cash and
//! realized P&L. Nothing here is real money and nothing leaves the process.
//!
//! The crate is **pure and deterministic**: no I/O and no clock of its own. The server feeds it
//! every price-qualifying trade (`trade_effect(...).updates_ohlc`, the same filter as OHLC) with
//! that trade's time, and every command with the virtual clock's time. Given the same sequence of
//! calls it produces the same state, which is what lets a replay seek rebuild the market and
//! simply [`Broker::reset`] the account instead of trying to patch it.
//!
//! Units: prices are [`Price`] (micro-dollars, exact); money totals (cash, cost basis, P&L) are
//! `i128` micro-dollars so `qty × price` sums can never overflow; quantities are signed `i64`
//! shares (a negative position is a short); times are epoch milliseconds. Dollars as `f64` exist
//! only in [`wire`], the JSON edge.

//!
//! # Realism (owner, 2026-12-26)
//!
//! The account used to buy any size at the last print: a $100,000 account bought $3.56M of a small
//! cap at once. Three limits now apply, each on the pessimistic side of what the tape proves:
//!
//! - **Cash only** ([`Broker::available`]): a buy, or a short, may not cost more than the cash not
//!   already spent, shorted against or reserved by other working orders. No margin.
//! - **The spread** ([`Broker::set_spread`], [`Tape`]): a market order or a hit stop buys at the
//!   estimated ask and sells at the estimated bid, never better than the print.
//! - **Size**: one print fills at most the shares it traded, so a big order fills over many prints.
//!
//! A limit order that waits fills at its limit, only when traded through. One already at the market
//! when it arrives (a limit above the ask, or a stop-limit triggered inside its limit) pays the
//! market's price, not its limit: the limit is the worst price it accepts, not the price it asks for.

pub mod trades;
pub mod wire;

use market_events::Price;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;

/// The account's starting cash unless the owner set another ([`Broker::set_starting_cash`]): $100,000.
pub const STARTING_CASH_MICROS: i128 = 100_000 * 1_000_000;
/// Largest order size accepted, in shares.
pub const MAX_QTY: i64 = 1_000_000;
/// How many finished (filled, cancelled, rejected) orders stay in the state, newest kept.
pub const FINISHED_RETAINED: usize = 50;
/// How many of a symbol's latest prints estimate its bid and ask, and how old they may be. Chosen
/// against 28,822 recorded NBBO quotes (147 stock-days, 2026-12-22/23): with a quote's spread from
/// the same moment the estimate is off by 2 bp on average, where filling at the print was 90 bp too
/// cheap (`docs/architecture/chart-trading-sim.md`, "Realism").
const TAPE_PRINTS: usize = 5;
const TAPE_AGE_MS: i64 = 10_000;
/// How many fills `paper.state` carries (docs/architecture/halts-luld-fills.md section 3), newest
/// kept. Independent of [`FINISHED_RETAINED`]: a fill outlives its order's place in the list.
pub const FILLS_RETAINED: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    /// +1 for a buy, -1 for a sell: the sign of the position change.
    fn sign(self) -> i64 {
        match self {
            Side::Buy => 1,
            Side::Sell => -1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
    Stop,
    StopLimit,
}

impl OrderType {
    fn takes_limit(self) -> bool {
        matches!(self, OrderType::Limit | OrderType::StopLimit)
    }

    fn takes_stop(self) -> bool {
        matches!(self, OrderType::Stop | OrderType::StopLimit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// A bracket exit waiting for its entry to fill. It neither fills nor triggers, but it is
    /// working: it can be modified and cancelled, and it is never aged out of the state.
    Pending,
    Open,
    /// A stop-limit whose stop was crossed: now a working limit order.
    Triggered,
    Filled,
    Cancelled,
    Rejected,
}

impl Status {
    /// Not finished: able to fill (or, for `pending`, about to be able to) and to be modified or
    /// cancelled. Matches the client's `isWorking`, which shows a pending exit's line faintly.
    pub fn is_working(self) -> bool {
        matches!(self, Status::Pending | Status::Open | Status::Triggered)
    }
}

/// An order's part in a bracket. `None` on an order placed without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Entry,
    /// A limit on the opposite side, at the bracket's `takeProfit`.
    TakeProfit,
    /// A stop on the opposite side, at the bracket's `stopLoss`.
    StopLoss,
}

impl Role {
    fn is_exit(self) -> bool {
        matches!(self, Role::TakeProfit | Role::StopLoss)
    }
}

/// Why a well-formed order was created already `rejected`. Also used as the error code when a
/// modification carries an invalid value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// Not a whole number of shares in `1..=MAX_QTY`.
    BadQty,
    /// Not in the market's symbol list.
    UnknownSymbol,
    /// A limit/stop-limit without `limitPrice`, or a stop/stop-limit without `stopPrice`.
    MissingPrice,
    /// Zero or negative.
    BadPrice,
    /// Off the Reg NMS tick grid ($0.01 at or above $1.00, $0.0001 below).
    SubPenny,
    /// Bracket prices out of order: for a long, not `takeProfit > entry > stopLoss` (the entry
    /// only when it has a price); for a short, the mirror.
    BadBracket,
    /// Costs more than the account's available cash. Also the reason on an order whose remainder
    /// was cancelled because the price ran past what the cash covers.
    InsufficientBuyingPower,
    /// The day's losses reached the owner's limit ([`Broker::set_daily_loss_limit`]): nothing new
    /// is opened until the next trading day. Closing a position is always allowed.
    DailyLossLimit,
}

impl RejectReason {
    pub fn code(self) -> &'static str {
        match self {
            RejectReason::BadQty => "bad_qty",
            RejectReason::UnknownSymbol => "unknown_symbol",
            RejectReason::MissingPrice => "missing_price",
            RejectReason::BadPrice => "bad_price",
            RejectReason::SubPenny => "sub_penny",
            RejectReason::BadBracket => "bad_bracket",
            RejectReason::InsufficientBuyingPower => "insufficient_buying_power",
            RejectReason::DailyLossLimit => "daily_loss_limit",
        }
    }
}

/// A modify or cancel that was refused. The order is left exactly as it was and the state does
/// not change, so the server answers only the sender (an `error` frame) and broadcasts nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// The order is filled, cancelled, rejected, or not known (never existed, aged out of the
    /// retained list, or wiped by a reset). All mean the same to a client: nothing to change.
    NotOpen,
    /// The request does not make sense for this order (no fields, a price the order type does not
    /// have, or a stop change after the stop already triggered).
    BadOrder(&'static str),
    /// A new value fails the same validation as `order.place`.
    Invalid(RejectReason),
}

impl CommandError {
    pub fn code(self) -> &'static str {
        match self {
            CommandError::NotOpen => "not_open",
            CommandError::BadOrder(_) => "bad_order",
            CommandError::Invalid(r) => r.code(),
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            CommandError::NotOpen => "order is not open",
            CommandError::BadOrder(m) => m,
            CommandError::Invalid(RejectReason::BadQty) => "qty must be a whole number 1..1000000",
            CommandError::Invalid(RejectReason::UnknownSymbol) => "unknown symbol",
            CommandError::Invalid(RejectReason::MissingPrice) => "missing price",
            CommandError::Invalid(RejectReason::BadPrice) => "price must be positive",
            CommandError::Invalid(RejectReason::SubPenny) => "price is off the tick grid",
            CommandError::Invalid(RejectReason::BadBracket) => {
                "take-profit, entry and stop-loss are out of order"
            }
            CommandError::Invalid(RejectReason::InsufficientBuyingPower) => {
                "not enough cash in the practice account"
            }
            CommandError::Invalid(RejectReason::DailyLossLimit) => {
                "daily loss limit reached, no new trades today"
            }
        }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for CommandError {}

/// True when `p` is on the Reg NMS grid: whole cents at or above $1.00, $0.0001 below. The chart
/// snaps drags to this grid, so an off-grid price is a client bug and is rejected, not rounded.
pub fn on_tick_grid(p: Price) -> bool {
    let tick = if p >= Price::from_cents(100) {
        10_000
    } else {
        100
    };
    p.micros() % tick == 0
}

fn check_qty(qty: i64) -> Result<(), RejectReason> {
    if (1..=MAX_QTY).contains(&qty) {
        Ok(())
    } else {
        Err(RejectReason::BadQty)
    }
}

fn check_price(p: Price) -> Result<(), RejectReason> {
    if !p.is_positive() {
        Err(RejectReason::BadPrice)
    } else if !on_tick_grid(p) {
        Err(RejectReason::SubPenny)
    } else {
        Ok(())
    }
}

/// True when `tp`, `entry` and `sl` are in bracket order: for a long `tp > entry > sl`, for a
/// short `tp < entry < sl`. Only the pairs where both prices are present are compared, so the
/// same rule serves a priceless (market) entry, an entry that already filled, and an exit whose
/// sibling the user cancelled. Strict: an exit at the entry price would close at zero P&L at
/// best, which no position tool draws on purpose.
fn bracket_ok(long: bool, tp: Option<Price>, entry: Option<Price>, sl: Option<Price>) -> bool {
    let beyond = |a: Option<Price>, b: Option<Price>| match (a, b) {
        (Some(a), Some(b)) => {
            if long {
                a > b
            } else {
                a < b
            }
        }
        _ => true,
    };
    beyond(tp, sl) && beyond(tp, entry) && beyond(entry, sl)
}

/// The exits of a bracket as they arrive. A leg is `None` when the client left it out: the entry
/// then gets the other one alone (owner, 2026-12-27: a stop or a target can be off). Neither is a
/// `missing_price` rejection, like a limit order without its limit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bracket {
    pub take_profit: Option<Price>,
    pub stop_loss: Option<Price>,
}

/// An `order.place` after the JSON edge: prices already exact.
#[derive(Clone, Debug, PartialEq)]
pub struct NewOrder {
    pub client_order_id: Option<String>,
    pub symbol: String,
    pub side: Side,
    pub order_type: OrderType,
    /// Shares. The edge passes 0 for a JSON number that is not whole, so it is rejected as
    /// `bad_qty` like any other bad size.
    pub qty: i64,
    pub limit_price: Option<Price>,
    pub stop_price: Option<Price>,
    /// Places this order as a bracket's entry with two linked exits.
    pub bracket: Option<Bracket>,
}

/// An `order.modify` after the JSON edge. `None` leaves the field alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modify {
    pub qty: Option<i64>,
    pub limit_price: Option<Price>,
    pub stop_price: Option<Price>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Order {
    /// Numeric part of the wire id `o-<n>`; also the creation order.
    pub num: u64,
    pub client_order_id: Option<String>,
    pub symbol: String,
    pub side: Side,
    pub order_type: OrderType,
    pub qty: i64,
    pub filled_qty: i64,
    pub avg_fill_price: Option<Price>,
    pub limit_price: Option<Price>,
    pub stop_price: Option<Price>,
    pub status: Status,
    pub reject_reason: Option<RejectReason>,
    pub created_at: i64,
    /// This process's simulator-account state sequence at order creation, if recorded.
    /// Orders account state changes only, not market admissions or cross-stream causality.
    pub placed_seq: Option<u64>,
    pub updated_at: i64,
    /// On a bracket exit, the entry's `num`.
    pub parent_num: Option<u64>,
    pub role: Option<Role>,
    /// Numeric part of the wire `b-<n>`, shared by a bracket's entry and exits. Like ids it is
    /// never reused, not even across a reset.
    pub oco_group: Option<u64>,
    /// On a bracket exit whose entry is still working: the entry's filled shares, all the exit may
    /// close. `None` once the entry is done (the exit's own `qty` is the limit then).
    pub(crate) cover: Option<i64>,
    /// What the filled shares cost (always positive): `avg_fill_price` is this over `filled_qty`.
    pub(crate) fill_cost: i128,
    /// Whether the limit waits in the book (fills at its limit) or was at the market when it
    /// arrived and has not met a worse price since (fills at the market's). Set when the limit goes
    /// live: placed, moved, triggered, or opened by the entry.
    pub(crate) resting: bool,
}

impl Order {
    /// The wire id, e.g. `o-7`.
    pub fn id(&self) -> String {
        format!("o-{}", self.num)
    }

    fn is_exit(&self) -> bool {
        self.role.is_some_and(Role::is_exit)
    }

    /// Shares not filled yet.
    fn left(&self) -> i64 {
        self.qty - self.filled_qty
    }

    /// Shares a print may fill now: what is left, inside what the entry has bought so far.
    fn fillable(&self) -> i64 {
        self.cover.map_or(self.left(), |c| self.left().min(c))
    }
}

/// What the tape says about one symbol's bid and ask: its latest prints, and the spread of its
/// last known quote. Prints alone show only about half the spread (in a fast tape they all land on
/// one side), so with a quote the prints' range is widened to it, evenly on both sides.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Tape {
    prints: VecDeque<(Price, i64)>,
    /// The market's last price when an order was placed, for its cost before this broker has seen
    /// a print of the symbol (after a restart, a reset or a replay seek). Never a fill price.
    last: Option<Price>,
    /// Spread over mid, as a fraction.
    spread: Option<f64>,
}

impl Tape {
    fn push(&mut self, price: Price, t: i64) {
        if self.prints.len() == TAPE_PRINTS {
            self.prints.pop_front();
        }
        self.prints.push_back((price, t));
    }

    /// The price a market order on `side` pays when `price` prints at `t`.
    fn cost(&self, side: Side, price: Price, t: i64) -> Price {
        let near = self
            .prints
            .iter()
            .filter(|(_, at)| (t - at).abs() <= TAPE_AGE_MS)
            .map(|(p, _)| p.micros());
        let (lo, hi) = near.fold((price.micros(), price.micros()), |(lo, hi), p| {
            (lo.min(p), hi.max(p))
        });
        let spread = self
            .spread
            .map_or(0, |f| (price.micros() as f64 * f).round() as i64);
        let pad = ((spread - (hi - lo)) / 2).max(0);
        let at = match side {
            Side::Buy => hi + pad,
            Side::Sell => lo - pad,
        };
        if at == price.micros() {
            return price;
        }
        // Quotes are on the tick grid; never better than the print itself.
        let tick = if at >= 1_000_000 { 10_000 } else { 100 };
        let snapped = Price::from_micros((at + tick / 2).div_euclid(tick) * tick);
        match side {
            Side::Buy => snapped.max(price),
            Side::Sell if snapped.is_positive() => snapped.min(price),
            Side::Sell => price,
        }
    }
}

/// Whether paying (or getting) `at` is allowed by a limit of `l`.
fn within(side: Side, at: Price, l: Price) -> bool {
    match side {
        Side::Buy => at <= l,
        Side::Sell => at >= l,
    }
}

/// The price a bracket's exits are checked against while the entry is unfilled: the limit (also
/// for a stop-limit, where it is the price the order fills at), the stop for a stop, and nothing
/// for a market order.
fn entry_price(t: OrderType, limit: Option<Price>, stop: Option<Price>) -> Option<Price> {
    match t {
        OrderType::Limit | OrderType::StopLimit => limit,
        OrderType::Stop => stop,
        OrderType::Market => None,
    }
}

/// The checks [`Broker::place`] runs on a new order, minus the symbol list (which only this
/// simulator has): `bad_qty`, `missing_price`, `bad_price` / `sub_penny`, then the bracket rule,
/// first failure wins. Public for a broker route that is not this simulator (the server's Alpaca
/// paper route), so a real-routed order meets exactly the same tick grid and bracket rules.
pub fn check_new_order(req: &NewOrder) -> Result<(), RejectReason> {
    let limit = req.limit_price.filter(|_| req.order_type.takes_limit());
    let stop = req.stop_price.filter(|_| req.order_type.takes_stop());
    Broker::validate(req, limit, stop, &|_: &str| true)?;
    if let Some(b) = req.bracket {
        // One exit alone is this simulator's; the route's bracket orders carry both.
        if b.take_profit.is_none() || b.stop_loss.is_none() {
            return Err(RejectReason::MissingPrice);
        }
        Broker::validate_bracket(req.side, entry_price(req.order_type, limit, stop), b)?;
    }
    Ok(())
}

/// The value checks of [`Broker::modify`] for a broker route that is not this simulator: each
/// present field must be a valid qty or an on-grid positive price.
pub fn check_modify(m: &Modify) -> Result<(), RejectReason> {
    if let Some(q) = m.qty {
        check_qty(q)?;
    }
    for p in [m.limit_price, m.stop_price].into_iter().flatten() {
        check_price(p)?;
    }
    Ok(())
}

/// Parses a wire id `o-<n>`.
fn parse_id(id: &str) -> Option<u64> {
    id.strip_prefix("o-")?.parse().ok()
}

/// The order's effective terms and broker state ordering at execution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FillAudit {
    pub order_type: OrderType,
    /// Effective prices at execution, which may have been modified since placement.
    pub stop_price: Option<Price>,
    pub limit_price: Option<Price>,
    /// Provider-clock placement time; not an eligibility cutoff for trade timestamps.
    pub created_at: Option<i64>,
    pub placed_seq: Option<u64>,
    /// Resulting broker state sequence, shared by fills on this matching call.
    /// This is not a market-ingest admission sequence or a trade identifier.
    pub fill_seq: u64,
}

/// An execution and its snapshot, retained independently of order history. One print fills part of an
/// order at most ([`TradeOutcome::fills`]); the retained record is the whole order's: its shares so
/// far, their average price and the last print's time, so a large order is one mark, not hundreds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub order_num: u64,
    pub symbol: String,
    pub side: Side,
    pub qty: i64,
    pub price: Price,
    /// The filling trade's time, epoch ms.
    pub t: i64,
    /// Absent for legacy/imported fills whose order snapshot was not recorded.
    pub audit: Option<FillAudit>,
}

/// One symbol's open position. `qty` is signed (negative = short); `basis` is the signed cost of
/// the open shares, so the average price is `basis / qty` and is always positive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub qty: i64,
    pub basis: i128,
    /// P&L realized on this position since it was last flat.
    pub realized: i128,
}

impl Position {
    /// Average entry price in micro-dollars (fractional: an average need not be on any grid).
    pub fn avg_price_micros(&self) -> f64 {
        if self.qty == 0 {
            0.0
        } else {
            self.basis as f64 / self.qty as f64
        }
    }

    /// Applies a signed fill of `delta` shares at `price` and returns the P&L it realized.
    ///
    /// Reducing a position realizes `(exit − avg) × closed` (sign-flipped for a short) and removes
    /// the closed shares' proportional share of the basis. Crossing through zero closes the whole
    /// old side first, then opens the remainder fresh at the fill price.
    fn apply(&mut self, delta: i64, price: Price) -> i128 {
        let p = price.micros() as i128;
        if self.qty == 0 || self.qty.signum() == delta.signum() {
            self.qty += delta;
            self.basis += delta as i128 * p;
            return 0;
        }
        let held = self.qty.unsigned_abs() as i128;
        let closing = held.min(delta.unsigned_abs() as i128);
        // When everything closes this is exactly `basis`, so no rounding residue is left behind.
        let removed = self.basis * closing / held;
        let pnl = self.qty.signum() as i128 * closing * p - removed;
        self.basis -= removed;
        self.qty += delta.signum() * closing as i64;
        let remaining = delta.unsigned_abs() as i128 - closing;
        if remaining > 0 {
            self.qty = delta.signum() * remaining as i64;
            self.basis = delta.signum() as i128 * remaining * p;
        }
        self.realized += pnl;
        pnl
    }
}

/// What one trade did. `changed` is true when anything in the state moved (a fill or a stop-limit
/// trigger), i.e. when a fresh `paper.state` must go out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TradeOutcome {
    /// What this print executed, one per order it filled (part of).
    pub fills: Vec<Fill>,
    /// The whole-order records of the orders this print finished.
    pub finished: Vec<Fill>,
    /// An order changed status, not just its filled shares: worth showing at once.
    pub settled: bool,
    /// An order whose remainder was cancelled because the cash ran out (the last of them).
    pub short: Option<String>,
    /// The round trips this print finished ([`trades`]).
    pub trades: Vec<trades::RoundTrip>,
    pub changed: bool,
}

/// The paper account. See the crate docs. It serializes whole, so a server can put it back after
/// a restart ([`Broker::to_save`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Broker {
    /// Bumped on every state change and never reset, so a client can drop a stale `paper.state`.
    seq: u64,
    /// Next order number. Never reset either, so an id seen before a reset is never reused for a
    /// different order after it.
    next_num: u64,
    /// Next bracket (`ocoGroup`) number; never reset, for the same reason as `next_num`.
    next_group: u64,
    /// What a reset puts in `cash` ([`Broker::set_starting_cash`]).
    starting: i128,
    cash: i128,
    realized: i128,
    /// Percent of the day's opening balance the account may lose before it stops opening trades;
    /// 0 = no limit.
    #[serde(default)]
    daily_loss_pct: f64,
    /// What one trade costs, flat to flat, charged when it opens ([`Broker::set_fee`]).
    #[serde(default)]
    fee: i128,
    /// The trading day of the last order or trade, and `realized` when it began.
    #[serde(default)]
    day: (i64, i128),
    /// Working (pending, open or triggered) orders in creation order; that order decides who
    /// fills first within one trade. Pending exits live here, not in `finished`, so retention can
    /// never age one out.
    working: Vec<Order>,
    /// Finished orders, oldest first, at most [`FINISHED_RETAINED`].
    finished: VecDeque<Order>,
    positions: BTreeMap<String, Position>,
    /// The latest fills with their order's bracket role, oldest first, at most
    /// [`FILLS_RETAINED`].
    fills: VecDeque<(Fill, Option<Role>)>,
    tape: HashMap<String, Tape>,
    open_trades: trades::TradeBook,
}

impl Default for Broker {
    fn default() -> Self {
        Broker::new()
    }
}

impl Broker {
    pub fn new() -> Self {
        Broker {
            seq: 0,
            next_num: 1,
            next_group: 1,
            starting: STARTING_CASH_MICROS,
            cash: STARTING_CASH_MICROS,
            realized: 0,
            daily_loss_pct: 0.0,
            fee: 0,
            day: (0, 0),
            working: Vec::new(),
            finished: VecDeque::new(),
            positions: BTreeMap::new(),
            fills: VecDeque::new(),
            tape: HashMap::new(),
            open_trades: trades::TradeBook::default(),
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// What the account starts with after a reset, in micro-dollars ([`STARTING_CASH_MICROS`]
    /// unless [`Broker::set_starting_cash`] changed it).
    pub fn starting_cash(&self) -> i128 {
        self.starting
    }

    /// No order, trade or result since the last reset.
    pub fn untouched(&self) -> bool {
        self.working.is_empty()
            && self.finished.is_empty()
            && self.positions.is_empty()
            && self.fills.is_empty()
            && self.realized == 0
    }

    /// A copy to keep across a restart: the whole account, and the tape only of stocks it still
    /// has something in (the others' prints cost nothing to forget, and there are thousands).
    pub fn to_save(&self) -> Broker {
        let live = |s: &String| {
            self.positions.contains_key(s) || self.working.iter().any(|o| o.symbol == *s)
        };
        Broker {
            seq: self.seq,
            next_num: self.next_num,
            next_group: self.next_group,
            starting: self.starting,
            cash: self.cash,
            realized: self.realized,
            daily_loss_pct: self.daily_loss_pct,
            fee: self.fee,
            day: self.day,
            working: self.working.clone(),
            finished: self.finished.clone(),
            positions: self.positions.clone(),
            fills: self.fills.clone(),
            tape: self
                .tape
                .iter()
                .filter(|(s, _)| live(s))
                .map(|(s, t)| (s.clone(), t.clone()))
                .collect(),
            open_trades: self.open_trades.clone(),
        }
    }

    /// The latest market time anything in the account happened at, epoch ms: a clock put back
    /// earlier than this would let prints it has already used fill it again.
    pub fn last_event(&self) -> Option<i64> {
        let orders = self.working.iter().chain(&self.finished);
        let fills = self.fills.iter().map(|(f, _)| f.t);
        orders.map(|o| o.updated_at).chain(fills).max()
    }

    /// Sets what the account starts with (the owner's account size). An untouched account takes it
    /// at once; one with any order or trade keeps its money and takes it at the next reset, so a
    /// settings change can never rewrite a trade in progress. True when the cash changed now.
    pub fn set_starting_cash(&mut self, micros: i128) -> bool {
        self.starting = micros;
        if !self.untouched() || self.cash == micros {
            return false;
        }
        self.cash = micros;
        self.seq += 1;
        true
    }

    /// Percent of the day's opening balance that may be lost before nothing new is opened (0: no
    /// limit). Applies from the next order; true when it changed.
    pub fn set_daily_loss_limit(&mut self, pct: f64) -> bool {
        let pct = if pct.is_finite() {
            pct.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let changed = pct != self.daily_loss_pct;
        self.daily_loss_pct = pct;
        self.seq += u64::from(changed);
        changed
    }

    /// What each trade costs, in micro-dollars (owner, 2026-12-27: practise with a broker's fee).
    /// Paid once per round trip, when it opens, so adding to a position or selling it in parts is
    /// free. Applies from the next trade; it survives a reset, like the starting cash.
    pub fn set_fee(&mut self, micros: i128) {
        self.fee = micros.max(0);
    }

    /// The fee a fill opening `opening` shares on `side` pays: none when it only closes, or adds to
    /// a trade already paid for.
    fn fee_due(&self, symbol: &str, side: Side, opening: i64) -> i128 {
        let held = self.positions.get(symbol).map_or(0, |p| p.qty);
        if opening > 0 && held.signum() != side.sign() {
            self.fee
        } else {
            0
        }
    }

    /// Starts a new trading day when `t` (epoch ms) is in one.
    fn roll_day(&mut self, t: i64) {
        let day = trading_day(t);
        if day != self.day.0 {
            self.day = (day, self.realized);
        }
    }

    /// What the account made today and the loss that stops it, in micro-dollars (`None`: no
    /// limit). Closed trades only: an open loss is not a result yet.
    pub fn today(&self) -> (i128, Option<i128>) {
        let opening = self.starting + self.day.1;
        let limit = (self.daily_loss_pct > 0.0 && opening > 0)
            .then(|| (opening as f64 * self.daily_loss_pct / 100.0) as i128);
        (self.realized - self.day.1, limit)
    }

    /// The day's losses reached the limit.
    pub fn stopped_today(&self) -> bool {
        let (made, limit) = self.today();
        limit.is_some_and(|l| -made >= l)
    }

    /// Cash in micro-dollars. Includes what shorts were sold for, which is not spendable
    /// ([`Broker::available`]).
    pub fn cash(&self) -> i128 {
        self.cash
    }

    /// Buying power in micro-dollars, without margin: cash, less each short's proceeds and the same
    /// again to buy it back (at cost: an open loss is not marked), less what the other working
    /// orders may spend. Never negative.
    pub fn available(&self) -> i128 {
        self.available_except(None).max(0)
    }

    fn available_except(&self, num: Option<u64>) -> i128 {
        let shorts: i128 = self.positions.values().map(|p| p.basis.min(0)).sum();
        let reserved: i128 = self
            .working
            .iter()
            .filter(|o| Some(o.num) != num && !o.is_exit())
            .map(|o| self.need(o))
            .sum();
        self.cash + 2 * shorts - reserved
    }

    /// Of `qty` shares on `side`, how many would open or add to a position instead of closing one.
    fn opening(&self, symbol: &str, side: Side, qty: i64) -> i64 {
        let held = self.positions.get(symbol).map_or(0, |p| p.qty);
        if held.signum() == -side.sign() {
            (qty - held.abs()).max(0)
        } else {
            qty
        }
    }

    /// What `o`'s unfilled shares may cost: at its limit, its stop, or the last print for a market
    /// order. Zero for shares that only close a position, or with no price known yet (then the
    /// fill itself is held to the cash).
    fn need(&self, o: &Order) -> i128 {
        let price = entry_price(o.order_type, o.limit_price, o.stop_price).or_else(|| {
            let tape = self.tape.get(&o.symbol)?;
            tape.prints.back().map(|p| p.0).or(tape.last)
        });
        let opening = self.opening(&o.symbol, o.side, o.left());
        let fee = self.fee_due(&o.symbol, o.side, opening);
        price.map_or(0, |p| opening as i128 * p.micros() as i128 + fee)
    }

    /// Whether `o`'s limit would wait in the book at `t` rather than trade at once, by the latest
    /// print. With no print known it waits, which is the worse fill.
    fn rests(&self, o: &Order, t: i64) -> bool {
        let Some((l, tape)) = o.limit_price.zip(self.tape.get(&o.symbol)) else {
            return true;
        };
        let last = tape.prints.back().map(|p| p.0).or(tape.last);
        last.is_none_or(|p| !within(o.side, tape.cost(o.side, p, t), l))
    }

    /// The spread of `symbol`'s current quote, as a fraction of its mid (`None` = no market quote).
    /// The caller has the quotes; this crate only sees trades.
    pub fn set_spread(&mut self, symbol: &str, spread: Option<f64>) {
        let ok = spread.filter(|s| s.is_finite() && (0.0..1.0).contains(s));
        self.tape.entry(symbol.to_owned()).or_default().spread = ok;
    }

    /// The market's last price of `symbol`: what a market order is costed at until this broker has
    /// seen a print of its own.
    pub fn set_last(&mut self, symbol: &str, price: Price) {
        self.tape.entry(symbol.to_owned()).or_default().last = Some(price);
    }

    /// Account-wide realized P&L in micro-dollars, including positions that went flat.
    pub fn realized(&self) -> i128 {
        self.realized
    }

    pub fn position(&self, symbol: &str) -> Option<&Position> {
        self.positions.get(symbol)
    }

    pub fn positions(&self) -> impl Iterator<Item = (&str, &Position)> {
        self.positions.iter().map(|(s, p)| (s.as_str(), p))
    }

    /// The retained fills, oldest first, each with its order's bracket role (`None` outside a
    /// bracket).
    pub fn fills(&self) -> impl Iterator<Item = (&Fill, Option<Role>)> {
        self.fills.iter().map(|(f, r)| (f, *r))
    }

    /// Every working order plus the retained finished ones, in creation order.
    pub fn orders(&self) -> Vec<&Order> {
        let mut v: Vec<&Order> = self.working.iter().chain(self.finished.iter()).collect();
        v.sort_by_key(|o| o.num);
        v
    }

    pub fn order(&self, id: &str) -> Option<&Order> {
        let num = parse_id(id)?;
        self.working
            .iter()
            .chain(self.finished.iter())
            .find(|o| o.num == num)
    }

    fn finish(&mut self, order: Order) {
        if self.finished.len() == FINISHED_RETAINED {
            self.finished.pop_front();
        }
        self.finished.push_back(order);
    }

    /// Creates an order. Always changes the state: a well-formed order that fails validation is
    /// still created, as `rejected` with a reason, so the rejection shows up for every client.
    /// `known` answers whether a symbol is in the market's full symbol list. Returns the wire id
    /// (of the entry, for a bracket).
    ///
    /// A bracket is created in this one step, so no client ever sees an entry without its exits:
    /// the entry, then the take-profit, then the stop-loss (or the one of them it has), with
    /// consecutive ids, the exits `pending`. A rejected bracket is only the rejected entry; it still carries its role and
    /// group, so a client can tell which ticket it came from.
    pub fn place(&mut self, req: NewOrder, now: i64, known: impl Fn(&str) -> bool) -> String {
        let num = self.next_num;
        self.next_num += 1;
        let limit_price = req.limit_price.filter(|_| req.order_type.takes_limit());
        let stop_price = req.stop_price.filter(|_| req.order_type.takes_stop());
        let group = req.bracket.map(|_| {
            self.next_group += 1;
            self.next_group - 1
        });
        let mut reject = Self::validate(&req, limit_price, stop_price, &known)
            .and_then(|()| match req.bracket {
                Some(b) => Self::validate_bracket(
                    req.side,
                    entry_price(req.order_type, limit_price, stop_price),
                    b,
                ),
                None => Ok(()),
            })
            .err();
        let mut order = Order {
            num,
            client_order_id: req.client_order_id,
            symbol: req.symbol,
            side: req.side,
            order_type: req.order_type,
            qty: req.qty,
            filled_qty: 0,
            avg_fill_price: None,
            limit_price,
            stop_price,
            status: if reject.is_some() {
                Status::Rejected
            } else {
                Status::Open
            },
            reject_reason: reject,
            created_at: now,
            placed_seq: Some(self.seq + 1),
            updated_at: now,
            parent_num: None,
            role: group.map(|_| Role::Entry),
            oco_group: group,
            cover: None,
            fill_cost: 0,
            resting: true,
        };
        order.resting = self.rests(&order, now);
        self.roll_day(now);
        let need = self.need(&order);
        if reject.is_none()
            && self.stopped_today()
            && self.opening(&order.symbol, order.side, order.qty) > 0
        {
            reject = Some(RejectReason::DailyLossLimit);
            order.status = Status::Rejected;
            order.reject_reason = reject;
        }
        if reject.is_none() && need > 0 && need > self.available_except(None) {
            reject = Some(RejectReason::InsufficientBuyingPower);
            order.status = Status::Rejected;
            order.reject_reason = reject;
        }
        let id = order.id();
        match (reject, req.bracket) {
            (Some(_), _) => self.finish(order),
            (None, Some(b)) => {
                let exit = |n, role, order_type, limit_price, stop_price| Order {
                    num: n,
                    // The exits are the server's, not the ticket's: a client that keys its
                    // tickets by clientOrderId must not find three orders under one key.
                    client_order_id: None,
                    symbol: order.symbol.clone(),
                    side: match order.side {
                        Side::Buy => Side::Sell,
                        Side::Sell => Side::Buy,
                    },
                    order_type,
                    qty: order.qty,
                    filled_qty: 0,
                    avg_fill_price: None,
                    limit_price,
                    stop_price,
                    status: Status::Pending,
                    reject_reason: None,
                    created_at: now,
                    placed_seq: Some(self.seq + 1),
                    updated_at: now,
                    parent_num: Some(num),
                    role: Some(role),
                    oco_group: group,
                    cover: Some(0),
                    fill_cost: 0,
                    resting: true,
                };
                let mut exits = Vec::with_capacity(2);
                if b.take_profit.is_some() {
                    let (n, role) = (num + 1, Role::TakeProfit);
                    exits.push(exit(n, role, OrderType::Limit, b.take_profit, None));
                }
                if b.stop_loss.is_some() {
                    let (n, role) = (num + 1 + exits.len() as u64, Role::StopLoss);
                    exits.push(exit(n, role, OrderType::Stop, None, b.stop_loss));
                }
                self.next_num += exits.len() as u64;
                self.working.push(order);
                self.working.extend(exits);
            }
            (None, None) => self.working.push(order),
        }
        self.seq += 1;
        id
    }

    /// A bracket's own checks, after the entry passed its: a leg present (`missing_price`), each
    /// positive and on the grid (`bad_price`, `sub_penny`, per leg in the same order as an
    /// entry's prices, take-profit first), then the three prices in bracket order
    /// (`bad_bracket`).
    fn validate_bracket(side: Side, entry: Option<Price>, b: Bracket) -> Result<(), RejectReason> {
        if b.take_profit.is_none() && b.stop_loss.is_none() {
            return Err(RejectReason::MissingPrice);
        }
        for p in [b.take_profit, b.stop_loss].into_iter().flatten() {
            check_price(p)?;
        }
        if bracket_ok(side == Side::Buy, b.take_profit, entry, b.stop_loss) {
            Ok(())
        } else {
            Err(RejectReason::BadBracket)
        }
    }

    /// First failing check wins: size, symbol, presence of prices, then each price's value.
    fn validate(
        req: &NewOrder,
        limit: Option<Price>,
        stop: Option<Price>,
        known: &impl Fn(&str) -> bool,
    ) -> Result<(), RejectReason> {
        check_qty(req.qty)?;
        if !known(&req.symbol) {
            return Err(RejectReason::UnknownSymbol);
        }
        if (req.order_type.takes_limit() && limit.is_none())
            || (req.order_type.takes_stop() && stop.is_none())
        {
            return Err(RejectReason::MissingPrice);
        }
        for p in [limit, stop].into_iter().flatten() {
            check_price(p)?;
        }
        Ok(())
    }

    /// Changes a working order in place (same id, same place in the fill queue). A pending exit
    /// can be modified like an open one. A price change inside a bracket must keep the bracket
    /// in order against the members still working (see [`bracket_ok`]), else `bad_bracket`.
    pub fn modify(&mut self, id: &str, m: Modify, now: i64) -> Result<(), CommandError> {
        let num = parse_id(id).ok_or(CommandError::NotOpen)?;
        let idx = self
            .working
            .iter()
            .position(|o| o.num == num)
            .ok_or(CommandError::NotOpen)?;
        let order = &self.working[idx];
        if m.qty.is_none() && m.limit_price.is_none() && m.stop_price.is_none() {
            return Err(CommandError::BadOrder("nothing to modify"));
        }
        if m.limit_price.is_some() && !order.order_type.takes_limit() {
            return Err(CommandError::BadOrder("this order type has no limit price"));
        }
        if m.stop_price.is_some() && !order.order_type.takes_stop() {
            return Err(CommandError::BadOrder("this order type has no stop price"));
        }
        // A triggered stop-limit is already a plain limit; moving its stop would change nothing
        // and silently accepting it would mislead the client about what is working.
        if m.stop_price.is_some() && order.status == Status::Triggered {
            return Err(CommandError::BadOrder("stop already triggered"));
        }
        if let Some(q) = m.qty {
            check_qty(q).map_err(CommandError::Invalid)?;
        }
        for p in [m.limit_price, m.stop_price].into_iter().flatten() {
            check_price(p).map_err(CommandError::Invalid)?;
        }
        if let Some(g) = order.oco_group
            && (m.limit_price.is_some() || m.stop_price.is_some())
            && !self.bracket_ok_after(g, num, &m)
        {
            return Err(CommandError::Invalid(RejectReason::BadBracket));
        }
        let old = &self.working[idx];
        // Shares already filled cannot be taken back; to stop there, cancel the rest.
        if m.qty.is_some_and(|q| q <= old.filled_qty) {
            return Err(CommandError::Invalid(RejectReason::BadQty));
        }
        if !old.is_exit() {
            let mut new = old.clone();
            new.qty = m.qty.unwrap_or(new.qty);
            new.limit_price = m.limit_price.or(new.limit_price);
            new.stop_price = m.stop_price.or(new.stop_price);
            let need = self.need(&new);
            if need > self.need(old) && need > self.available_except(Some(num)) {
                return Err(CommandError::Invalid(RejectReason::InsufficientBuyingPower));
            }
        }
        let resting = m.limit_price.map(|l| {
            let mut new = self.working[idx].clone();
            new.limit_price = Some(l);
            self.rests(&new, now)
        });
        let order = &mut self.working[idx];
        if let Some(r) = resting {
            order.resting = r;
        }
        if let Some(q) = m.qty {
            order.qty = q;
        }
        if let Some(p) = m.limit_price {
            order.limit_price = Some(p);
        }
        if let Some(p) = m.stop_price {
            order.stop_price = Some(p);
        }
        order.updated_at = now;
        self.seq += 1;
        Ok(())
    }

    /// Whether bracket `group` would still be in order with `m` applied to order `num`. Only
    /// working members count: a filled entry no longer bounds its exits, and an exit whose
    /// sibling was cancelled is bounded by the entry alone (if that is still unfilled).
    fn bracket_ok_after(&self, group: u64, num: u64, m: &Modify) -> bool {
        let (mut tp, mut entry, mut sl, mut long) = (None, None, None, true);
        for o in self.working.iter().filter(|o| o.oco_group == Some(group)) {
            let (limit, stop) = if o.num == num {
                (
                    m.limit_price.or(o.limit_price),
                    m.stop_price.or(o.stop_price),
                )
            } else {
                (o.limit_price, o.stop_price)
            };
            match o.role {
                Some(Role::Entry) => {
                    entry = entry_price(o.order_type, limit, stop);
                    long = o.side == Side::Buy;
                }
                Some(Role::TakeProfit) => {
                    tp = limit;
                    long = o.side == Side::Sell;
                }
                Some(Role::StopLoss) => {
                    sl = stop;
                    long = o.side == Side::Sell;
                }
                None => {}
            }
        }
        bracket_ok(long, tp, entry, sl)
    }

    /// Cancels a working order. Cancelling a bracket's entry cancels its exits too (they are
    /// still pending, since the entry has not filled): exits without a position to close would
    /// open one. An entry that filled in part keeps its exits, cut to the shares it bought.
    /// Cancelling one exit leaves the other working, and no longer linked.
    pub fn cancel(&mut self, id: &str, now: i64) -> Result<(), CommandError> {
        let num = parse_id(id).ok_or(CommandError::NotOpen)?;
        let idx = self
            .working
            .iter()
            .position(|o| o.num == num)
            .ok_or(CommandError::NotOpen)?;
        let mut order = self.working.remove(idx);
        order.status = Status::Cancelled;
        order.updated_at = now;
        let entry = order.role == Some(Role::Entry);
        let filled = order.filled_qty;
        self.finish(order);
        if entry {
            self.end_entry(num, filled, now);
            self.retire_finished();
        }
        self.seq += 1;
        Ok(())
    }

    /// Bracket entry `num` is done with only `filled` shares: its exits cover exactly those, or
    /// are cancelled when there are none.
    fn end_entry(&mut self, num: u64, filled: i64, now: i64) {
        for o in self
            .working
            .iter_mut()
            .filter(|o| o.parent_num == Some(num) && o.status.is_working())
        {
            o.cover = None;
            o.qty = o.qty.min(filled);
            if o.qty == 0 {
                o.status = Status::Cancelled;
                o.updated_at = now;
            }
        }
    }

    /// Moves every order that is no longer working to the finished list, in creation order.
    fn retire_finished(&mut self) {
        let (done, working): (Vec<Order>, Vec<Order>) = std::mem::take(&mut self.working)
            .into_iter()
            .partition(|o| !o.status.is_working());
        self.working = working;
        for o in done {
            self.finish(o);
        }
    }

    /// The next state is a new one although the account is the same (something the caller adds to
    /// it changed): clients drop a state whose `seq` they have already seen.
    pub fn touch(&mut self) {
        self.seq += 1;
    }

    /// Flat account, no orders. Used by `paper.reset` and by every replay rebuild (seek): orders
    /// cannot survive the tape being rewritten under them.
    pub fn reset(&mut self) {
        self.cash = self.starting;
        self.realized = 0;
        self.day = (0, 0);
        self.working.clear();
        self.finished.clear();
        self.positions.clear();
        self.fills.clear();
        self.tape.clear();
        self.open_trades.clear();
        self.seq += 1;
    }

    /// Feeds one price-qualifying trade of `size` shares (the caller applies the OHLC filter).
    /// Matching follows the contract's table; within one trade working orders are visited in
    /// creation order and share its `size`, so an order bigger than the print keeps working.
    ///
    /// Causality: a trade executed before an order's last change (placed, modified, opened by its
    /// entry, or triggered) cannot touch it. Prints arrive late and out of order, and one that
    /// happened before the order existed used to fill it at a price the market had already left.
    /// `updated_at` is on the same clock as `t` (epoch ms, live or virtual); an order placed with
    /// no clock has 0 and matches as before.
    ///
    /// Brackets: an entry's first fill opens its pending exits, but only after this trade's
    /// matching is done, so they are checked from the next trade (as a triggered stop-limit is).
    /// While the entry still works they cover the shares it has bought. The first exit to act ends
    /// the entry (the plan is closing, not opening), and takes its own fills off its sibling; a
    /// hit stop, or an exit that fills completely, cancels the sibling (OCO) on the same trade.
    pub fn on_trade(&mut self, symbol: &str, price: Price, size: u64, t: i64) -> TradeOutcome {
        let mut out = TradeOutcome::default();
        // Every print, not only while an order works: the first fill needs the prints before it.
        if let Some(tape) = self.tape.get_mut(symbol) {
            tape.push(price, t);
        } else {
            self.tape
                .entry(symbol.to_owned())
                .or_default()
                .push(price, t);
        }
        // A new day frees an account its losses had stopped, whether or not it trades yet.
        let made = self.today().0;
        self.roll_day(t);
        if made != self.today().0 {
            self.seq += 1;
            out.changed = true;
        }
        if !self.working.iter().any(|o| o.symbol == symbol) {
            return out;
        }
        let before: Vec<Status> = self.working.iter().map(|o| o.status).collect();
        let mut size = i64::try_from(size).unwrap_or(i64::MAX);
        // Entries this trade filled (num, shares), exits that acted (num, group, shares).
        let mut entries: Vec<(u64, i64)> = Vec::new();
        let mut exits: Vec<(u64, u64, i64)> = Vec::new();
        for i in 0..self.working.len() {
            let o = &self.working[i];
            // An exit whose sibling acted on this print waits: prices keep the two apart (a
            // take-profit is beyond its stop-loss), so this is a guard, not a usual path.
            let sibling_acted =
                o.is_exit() && exits.iter().any(|(_, g, _)| o.oco_group == Some(*g));
            if o.symbol != symbol || sibling_acted || t < o.updated_at {
                continue;
            }
            // The status is read before this trade touches the order, so a stop-limit triggered
            // by this very trade is not also limit-checked against it ("from the next trade").
            // A pending exit matches nothing.
            let (side, was) = (o.side, o.status);
            let at_market = || self.tape[symbol].cost(side, price, t);
            let fill_at = match (o.order_type, was) {
                (OrderType::Market, Status::Open) | (OrderType::Stop, Status::Triggered) => {
                    Some(at_market())
                }
                (OrderType::Limit, Status::Open) | (OrderType::StopLimit, Status::Triggered) => {
                    let l = o.limit_price.expect("validated limit");
                    // Traded through, not touched: a print at the limit does not prove our
                    // order (behind an unknown queue) would have been reached.
                    let through = match side {
                        Side::Buy => price < l,
                        Side::Sell => price > l,
                    };
                    let at = at_market();
                    if !o.resting && within(side, at, l) {
                        Some(at)
                    } else {
                        self.working[i].resting = true;
                        through.then_some(l)
                    }
                }
                (OrderType::Stop | OrderType::StopLimit, Status::Open) => {
                    if !stop_hit(side, price, o.stop_price.expect("validated stop")) {
                        continue;
                    }
                    // A stop becomes a market order when hit and starts filling on this print.
                    let at = (o.order_type == OrderType::Stop).then(at_market);
                    let resting = self.rests(o, t);
                    let o = &mut self.working[i];
                    o.status = Status::Triggered;
                    o.resting = resting;
                    o.updated_at = t;
                    out.changed = true;
                    at
                }
                _ => None,
            };
            let Some(at) = fill_at else { continue };
            let o = &self.working[i];
            let (num, role, group) = (o.num, o.role, o.oco_group);
            // An exit only ever closes: never more than is held, however the rest was sold.
            let closes = if o.is_exit() {
                self.held_against(symbol, side)
            } else {
                i64::MAX
            };
            let want = o.fillable().min(size).min(closes);
            // Closing shares always may; opening ones only as far as the cash goes.
            let opening = self.opening(symbol, side, want);
            let fee = self.fee_due(symbol, side, opening);
            let cash = (self.available_except(Some(num)) - fee).max(0);
            let afford = i64::try_from(cash / at.micros() as i128).unwrap_or(i64::MAX);
            let qty = want - (opening - afford).max(0);
            if qty > 0 {
                size -= qty;
                let fill = self.execute(i, qty, at, t);
                let (closed, opened) = self.open_trades.fill(&fill, micros_i64(self.fee));
                out.trades.extend(closed);
                if opened {
                    self.cash -= self.fee;
                    self.realized -= self.fee;
                }
                out.fills.push(fill);
            }
            let o = &mut self.working[i];
            if qty < want {
                o.status = Status::Cancelled;
                o.reject_reason = Some(RejectReason::InsufficientBuyingPower);
                o.updated_at = t;
                out.short = Some(o.id());
                out.changed = true;
            }
            match (role, group) {
                (Some(Role::Entry), _) => entries.push((num, qty)),
                (Some(_), Some(g)) if qty > 0 || o.status == Status::Triggered => {
                    exits.push((num, g, qty));
                }
                _ => {}
            }
        }
        self.settle_brackets(&entries, &exits, t);
        self.drop_idle_exits(symbol, t);
        let after = self.working.iter().map(|o| o.status);
        out.settled = before.iter().copied().ne(after);
        for f in &out.fills {
            let done = |o: &&Order| o.num == f.order_num && !o.status.is_working();
            if self.working.iter().any(|o| done(&o))
                && let Some((whole, _)) = self.record(f.order_num)
            {
                out.finished.push(whole.clone());
            }
        }
        self.retire_finished();
        if !out.fills.is_empty() {
            out.changed = true;
        }
        if out.changed {
            self.seq += 1;
        }
        out
    }

    /// Shares held that an order on `side` would close.
    fn held_against(&self, symbol: &str, side: Side) -> i64 {
        let held = self.positions.get(symbol).map_or(0, |p| p.qty);
        (-held * side.sign()).max(0)
    }

    /// Cancels the exits with nothing left to close: the position was sold some other way. Left
    /// working they would open the opposite one when the price got there. Exits of an entry still
    /// buying stay.
    fn drop_idle_exits(&mut self, symbol: &str, t: i64) {
        for i in 0..self.working.len() {
            let o = &self.working[i];
            let idle = o.symbol == symbol
                && o.is_exit()
                && o.cover.is_none()
                && o.status.is_working()
                && self.held_against(symbol, o.side) == 0;
            if idle {
                let o = &mut self.working[i];
                o.status = Status::Cancelled;
                o.updated_at = t;
            }
        }
    }

    /// The bracket consequences of one trade ([`Broker::on_trade`], "Brackets").
    fn settle_brackets(&mut self, entries: &[(u64, i64)], exits: &[(u64, u64, i64)], t: i64) {
        for &(num, qty) in entries {
            let Some(e) = self.working.iter().find(|o| o.num == num) else {
                continue;
            };
            let (status, filled) = (e.status, e.filled_qty);
            for i in 0..self.working.len() {
                let o = &self.working[i];
                if o.parent_num != Some(num) || !o.status.is_working() {
                    continue;
                }
                let resting = self.rests(o, t);
                let o = &mut self.working[i];
                if qty > 0 && o.status == Status::Pending {
                    o.status = Status::Open;
                    o.resting = resting;
                    o.updated_at = t;
                }
                o.cover = o.cover.map(|c| c + qty).filter(|_| status.is_working());
            }
            if status == Status::Cancelled {
                self.end_entry(num, filled, t);
            }
        }
        for &(num, group, qty) in exits {
            let entry = self.working.iter_mut().find(|o| {
                o.oco_group == Some(group) && o.role == Some(Role::Entry) && o.status.is_working()
            });
            if let Some(e) = entry {
                e.status = Status::Cancelled;
                e.updated_at = t;
                let (entry_num, filled) = (e.num, e.filled_qty);
                self.end_entry(entry_num, filled, t);
            }
            let Some(x) = self.working.iter_mut().find(|o| o.num == num) else {
                continue;
            };
            if x.left() <= 0 {
                x.status = Status::Filled;
            }
            // Done, or a stop on its way out at any price: the sibling has nothing left to do.
            let over = x.status != Status::Open;
            for o in self
                .working
                .iter_mut()
                .filter(|o| o.is_exit() && o.oco_group == Some(group) && o.num != num)
                .filter(|o| o.status.is_working())
            {
                o.qty -= qty;
                if over || o.left() <= 0 {
                    // rejectReason stays null, and qty is what it was before this trade.
                    o.qty += qty;
                    o.status = Status::Cancelled;
                    o.updated_at = t;
                }
            }
        }
    }

    /// Executes `qty` shares of `working[i]`: the order, the account and the retained record.
    fn execute(&mut self, i: usize, qty: i64, price: Price, t: i64) -> Fill {
        let o = &mut self.working[i];
        o.filled_qty += qty;
        o.fill_cost += qty as i128 * price.micros() as i128;
        let avg = Price::from_micros((o.fill_cost / o.filled_qty as i128) as i64);
        o.avg_fill_price = Some(avg);
        o.updated_at = t;
        if o.left() == 0 {
            o.status = Status::Filled;
        }
        let fill = Fill {
            order_num: o.num,
            symbol: o.symbol.clone(),
            side: o.side,
            qty,
            price,
            t,
            audit: Some(FillAudit {
                order_type: o.order_type,
                stop_price: o.stop_price,
                limit_price: o.limit_price,
                // paper_now uses zero as its no-clock sentinel. Do not turn it into
                // an observed placement timestamp in the audit snapshot.
                created_at: (o.created_at != 0).then_some(o.created_at),
                placed_seq: o.placed_seq,
                fill_seq: self.seq + 1,
            }),
        };
        let whole = Fill {
            qty: o.filled_qty,
            price: avg,
            ..fill.clone()
        };
        let role = o.role;
        self.apply_fill(&fill);
        if let Some(r) = self
            .fills
            .iter_mut()
            .rfind(|(f, _)| f.order_num == whole.order_num)
        {
            r.0 = whole;
        } else {
            if self.fills.len() == FILLS_RETAINED {
                self.fills.pop_front();
            }
            self.fills.push_back((whole, role));
        }
        fill
    }

    /// The retained whole-order record of order `num`.
    fn record(&self, num: u64) -> Option<&(Fill, Option<Role>)> {
        self.fills.iter().rfind(|(f, _)| f.order_num == num)
    }

    fn apply_fill(&mut self, f: &Fill) {
        self.roll_day(f.t);
        let delta = f.side.sign() * f.qty;
        self.cash -= delta as i128 * f.price.micros() as i128;
        let pos = self.positions.entry(f.symbol.clone()).or_default();
        self.realized += pos.apply(delta, f.price);
        if pos.qty == 0 {
            // Flat: dropped from the list; its realized P&L already lives in the account total.
            self.positions.remove(&f.symbol);
        }
    }
}

/// The trading day `t` (epoch ms) is in, as a number. The shift puts 04:00-20:00 ET on one date in
/// both halves of the year.
pub fn trading_day(t: i64) -> i64 {
    (t - 5 * 3_600_000).div_euclid(86_400_000)
}

fn micros_i64(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn stop_hit(side: Side, price: Price, stop: Price) -> bool {
    match side {
        Side::Buy => price >= stop,
        Side::Sell => price <= stop,
    }
}

#[cfg(test)]
mod tests;
