//! The JSON edge: client commands in, `paper.state` / `paper.fill` out. Field names follow
//! docs/architecture/chart-trading-sim.md exactly (mirrored by packages/chart-core/src/trading.ts).
//!
//! Dollars travel as JSON numbers and become exact [`Price`]s here, rounded to the micro-dollar.
//! Rounding first and checking the tick grid after is deliberate: `3.38` arriving as
//! `3.3799999999999999` is still $3.38, while `3.385` stays off the cent grid and is rejected as
//! `sub_penny` by the broker.

use crate::{
    Bracket, Broker, Fill, Modify, NewOrder, Order, OrderType, Position, RejectReason, Role, Side,
    Status,
};
use market_events::{PRICE_SCALE, Price};
use serde::{Deserialize, Serialize};

/// The `broker` of every frame from this crate.
pub const SIMULATOR: &str = "simulator";

/// `order.place` as sent by a client (the `type` tag is handled by the caller's enum).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceCommand {
    #[serde(default)]
    pub client_order_id: Option<String>,
    pub symbol: String,
    pub side: Side,
    pub order_type: OrderType,
    pub qty: f64,
    #[serde(default)]
    pub limit_price: Option<f64>,
    #[serde(default)]
    pub stop_price: Option<f64>,
    /// Places the order as a bracket entry (`null` is the same as absent).
    #[serde(default)]
    pub bracket: Option<BracketCommand>,
}

/// `order.place`'s `bracket`. A missing leg parses (and is rejected as `missing_price`, like a
/// limit order without its limit); a non-numeric one is `bad_order`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BracketCommand {
    #[serde(default)]
    pub take_profit: Option<f64>,
    #[serde(default)]
    pub stop_loss: Option<f64>,
}

/// `order.modify`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifyCommand {
    pub id: String,
    #[serde(default)]
    pub qty: Option<f64>,
    #[serde(default)]
    pub limit_price: Option<f64>,
    #[serde(default)]
    pub stop_price: Option<f64>,
}

/// `order.cancel`.
#[derive(Clone, Debug, Deserialize)]
pub struct CancelCommand {
    pub id: String,
}

/// A JSON share count as an `i64`. Anything that is not a whole number maps to 0, which the
/// broker rejects as `bad_qty`: a fractional size is a validation failure (shown in state), not a
/// malformed message.
pub fn qty_from_json(q: f64) -> i64 {
    if q.is_finite() && q.fract() == 0.0 && q.abs() < 1e15 {
        q as i64
    } else {
        0
    }
}

/// Dollars to an exact price. A value too large for micro-dollars becomes zero so the broker
/// rejects it as `bad_price` rather than the edge inventing a different error path.
pub fn price_from_json(p: f64) -> Price {
    Price::from_f64_rounded(p).unwrap_or(Price::ZERO)
}

impl PlaceCommand {
    /// `symbol` is normalized like `chart.subscribe` (trimmed, upper case).
    pub fn into_new_order(self) -> NewOrder {
        NewOrder {
            client_order_id: self.client_order_id,
            symbol: self.symbol.trim().to_ascii_uppercase(),
            side: self.side,
            order_type: self.order_type,
            qty: qty_from_json(self.qty),
            limit_price: self.limit_price.map(price_from_json),
            stop_price: self.stop_price.map(price_from_json),
            bracket: self.bracket.map(|b| Bracket {
                take_profit: b.take_profit.map(price_from_json),
                stop_loss: b.stop_loss.map(price_from_json),
            }),
        }
    }
}

impl ModifyCommand {
    pub fn into_modify(self) -> (String, Modify) {
        (
            self.id,
            Modify {
                qty: self.qty.map(qty_from_json),
                limit_price: self.limit_price.map(price_from_json),
                stop_price: self.stop_price.map(price_from_json),
            },
        )
    }
}

fn dollars(micros: i128) -> f64 {
    micros as f64 / PRICE_SCALE as f64
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountWire {
    pub starting_cash: f64,
    pub cash: f64,
    pub realized_pnl: f64,
    /// What a new order may spend ([`Broker::available`]).
    pub buying_power: f64,
    /// Made or lost today by closed trades, the loss that stops new ones (`null`: no limit), and
    /// whether it did ([`Broker::set_daily_loss_limit`]).
    pub day_pnl: f64,
    pub daily_loss_limit: Option<f64>,
    pub stopped_today: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderWire {
    pub id: String,
    pub client_order_id: Option<String>,
    pub symbol: String,
    pub side: Side,
    pub order_type: OrderType,
    pub qty: i64,
    pub filled_qty: i64,
    pub avg_fill_price: Option<f64>,
    pub limit_price: Option<f64>,
    pub stop_price: Option<f64>,
    pub status: Status,
    pub reject_reason: Option<RejectReason>,
    pub created_at: i64,
    pub updated_at: i64,
    /// The entry's id, on a bracket exit.
    pub parent_id: Option<String>,
    pub role: Option<Role>,
    /// `b-<n>`, the same on a bracket's entry and both exits.
    pub oco_group: Option<String>,
}

impl From<&Order> for OrderWire {
    fn from(o: &Order) -> Self {
        OrderWire {
            id: o.id(),
            client_order_id: o.client_order_id.clone(),
            symbol: o.symbol.clone(),
            side: o.side,
            order_type: o.order_type,
            qty: o.qty,
            filled_qty: o.filled_qty,
            avg_fill_price: o.avg_fill_price.map(Price::to_f64),
            limit_price: o.limit_price.map(Price::to_f64),
            stop_price: o.stop_price.map(Price::to_f64),
            status: o.status,
            reject_reason: o.reject_reason,
            created_at: o.created_at,
            updated_at: o.updated_at,
            parent_id: o.parent_num.map(|n| format!("o-{n}")),
            role: o.role,
            oco_group: o.oco_group.map(|g| format!("b-{g}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionWire {
    pub symbol: String,
    pub qty: i64,
    pub avg_price: f64,
    pub realized_pnl: f64,
}

impl PositionWire {
    fn new(symbol: &str, p: &Position) -> Self {
        PositionWire {
            symbol: symbol.to_string(),
            qty: p.qty,
            avg_price: p.avg_price_micros() / PRICE_SCALE as f64,
            realized_pnl: dollars(p.realized),
        }
    }
}

/// The whole truth; clients replace their copy.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaperState {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub simulated: bool,
    /// `"simulator"`; the server's Alpaca paper route sends `"alpaca_paper"` with
    /// `simulated: false` (docs/architecture/alpaca-paper.md).
    pub broker: &'static str,
    pub seq: u64,
    pub account: AccountWire,
    pub orders: Vec<OrderWire>,
    pub positions: Vec<PositionWire>,
    /// The last [`crate::FILLS_RETAINED`] fills, oldest first, so a client that connects later or
    /// reloads can still draw fill markers and the trade list.
    pub fills: Vec<FillWire>,
    /// The latest refusal in words, for a one-time toast (the Alpaca route's field, same shape).
    /// The caller's: it carries a wall-clock time, and this crate has no clock.
    pub notice: Option<NoticeWire>,
    /// The newest finished round trip's id in this market's trade log (0 = none yet). It moves when
    /// a trade closes, so a client knows when to read `GET /api/paper/trades` again. The caller's,
    /// like `notice`: the log is kept outside this crate.
    #[serde(rename = "lastTradeId", skip_serializing_if = "Option::is_none")]
    pub last_trade_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeWire {
    pub at: i64,
    pub text: String,
    pub order_id: Option<String>,
    pub fresh: bool,
}

/// Simulator order snapshot shared by retained and event fills.
/// Exact micro-dollar values are strings so JSON/JavaScript cannot lose integer precision.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FillAuditWire {
    pub version: Option<u8>,
    pub price_micros: Option<String>,
    pub order_type: Option<OrderType>,
    pub stop_price_micros: Option<String>,
    pub limit_price_micros: Option<String>,
    pub created_at: Option<i64>,
    /// This process's simulator-account state sequence at order creation, if known.
    /// Does not order market admissions or events across streams.
    pub placed_seq: Option<String>,
    pub fill_seq: Option<String>,
}

impl FillAuditWire {
    fn new(f: &Fill, a: &crate::FillAudit) -> Self {
        Self {
            version: Some(1),
            price_micros: Some(f.price.micros().to_string()),
            order_type: Some(a.order_type),
            stop_price_micros: a.stop_price.map(|p| p.micros().to_string()),
            limit_price_micros: a.limit_price.map(|p| p.micros().to_string()),
            created_at: a.created_at,
            placed_seq: a.placed_seq.map(|s| s.to_string()),
            fill_seq: Some(a.fill_seq.to_string()),
        }
    }
}

/// One retained fill in `paper.state`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillWire {
    pub order_id: String,
    pub symbol: String,
    pub side: Side,
    pub qty: i64,
    pub price: f64,
    /// The filling trade's time, epoch ms.
    pub t: i64,
    /// The order's bracket role; `None` outside a bracket.
    pub role: Option<Role>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<FillAuditWire>,
}

impl FillWire {
    fn new(f: &Fill, role: Option<Role>) -> Self {
        FillWire {
            order_id: format!("o-{}", f.order_num),
            symbol: f.symbol.clone(),
            side: f.side,
            qty: f.qty,
            price: f.price.to_f64(),
            t: f.t,
            role,
            audit: f.audit.as_ref().map(|a| FillAuditWire::new(f, a)),
        }
    }
}

/// One execution, sent alongside the `paper.state` that contains it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperFill {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub simulated: bool,
    pub broker: &'static str,
    pub order_id: String,
    pub symbol: String,
    pub side: Side,
    pub qty: i64,
    pub price: f64,
    pub t: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<FillAuditWire>,
}

impl From<&Fill> for PaperFill {
    fn from(f: &Fill) -> Self {
        PaperFill {
            kind: "paper.fill",
            simulated: true,
            broker: SIMULATOR,
            order_id: format!("o-{}", f.order_num),
            symbol: f.symbol.clone(),
            side: f.side,
            qty: f.qty,
            price: f.price.to_f64(),
            t: f.t,
            audit: f.audit.as_ref().map(|a| FillAuditWire::new(f, a)),
        }
    }
}

impl Broker {
    pub fn state(&self) -> PaperState {
        PaperState {
            kind: "paper.state",
            simulated: true,
            broker: SIMULATOR,
            seq: self.seq(),
            account: AccountWire {
                starting_cash: dollars(self.starting_cash()),
                cash: dollars(self.cash()),
                realized_pnl: dollars(self.realized()),
                buying_power: dollars(self.available()),
                day_pnl: dollars(self.today().0),
                daily_loss_limit: self.today().1.map(dollars),
                stopped_today: self.stopped_today(),
            },
            orders: self.orders().into_iter().map(OrderWire::from).collect(),
            positions: self
                .positions()
                .map(|(s, p)| PositionWire::new(s, p))
                .collect(),
            fills: self.fills().map(|(f, r)| FillWire::new(f, r)).collect(),
            notice: None,
            last_trade_id: None,
        }
    }
}
