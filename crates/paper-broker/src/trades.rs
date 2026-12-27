//! Round trips: one symbol's position from flat to flat, built from its fills.
//!
//! A trade opens with the first fill away from flat, may be added to and sold in parts, and closes
//! with the fill that makes the position flat again. A fill that crosses zero closes one trade and
//! opens the next, on the other side, with what is left of it. What is still open when the account
//! is reset never became a result and is not a trade.

use crate::{Fill, Side};
use market_events::Price;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One finished round trip. Money is exact, in micro-dollars.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundTrip {
    pub symbol: String,
    /// The opening side: `buy` = long, `sell` = short.
    pub side: Side,
    /// Shares opened (and closed), over all its entries.
    pub qty: i64,
    /// The first entry's and the last exit's time on the market's clock, epoch ms.
    pub opened_at: i64,
    pub closed_at: i64,
    /// What the shares cost to open, and what they were worth closing (both positive).
    pub entry_micros: i64,
    pub exit_micros: i64,
    /// What the trade cost ([`crate::Broker::set_fee`]); 0 in logs from before 2026-12-27.
    #[serde(default)]
    pub fee_micros: i64,
}

impl RoundTrip {
    /// After the fee.
    pub fn result_micros(&self) -> i64 {
        let made = match self.side {
            Side::Buy => self.exit_micros.saturating_sub(self.entry_micros),
            Side::Sell => self.entry_micros.saturating_sub(self.exit_micros),
        };
        made.saturating_sub(self.fee_micros)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Open {
    side: Side,
    opened_at: i64,
    qty: i64,
    /// Shares still held.
    left: i64,
    entry: i128,
    exit: i128,
    #[serde(default)]
    fee: i64,
}

/// The trades still open, by symbol.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct TradeBook(BTreeMap<String, Open>);

fn money(qty: i64, price: Price) -> i128 {
    i128::from(qty) * i128::from(price.micros())
}

fn micros(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

impl TradeBook {
    /// Applies one execution, in the order the broker made them: the trade it finished, if any, and
    /// whether it opened one (which then costs `fee`).
    pub(crate) fn fill(&mut self, f: &Fill, fee: i64) -> (Option<RoundTrip>, bool) {
        let mut qty = f.qty;
        let mut closed = None;
        if let Some(o) = self.0.get_mut(&f.symbol)
            && o.side != f.side
        {
            let out = qty.min(o.left);
            o.left -= out;
            o.exit += money(out, f.price);
            qty -= out;
            if o.left == 0 {
                closed = self.0.remove(&f.symbol).map(|o| RoundTrip {
                    symbol: f.symbol.clone(),
                    side: o.side,
                    qty: o.qty,
                    opened_at: o.opened_at,
                    closed_at: f.t,
                    entry_micros: micros(o.entry),
                    exit_micros: micros(o.exit),
                    fee_micros: o.fee,
                });
            }
        }
        let opened = qty > 0 && !self.0.contains_key(&f.symbol);
        if qty > 0 {
            let o = self.0.entry(f.symbol.clone()).or_insert(Open {
                side: f.side,
                opened_at: f.t,
                qty: 0,
                left: 0,
                entry: 0,
                exit: 0,
                fee,
            });
            o.qty += qty;
            o.left += qty;
            o.entry += money(qty, f.price);
        }
        (closed, opened)
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(symbol: &str, side: Side, qty: i64, cents: i64, t: i64) -> Fill {
        Fill {
            order_num: 1,
            symbol: symbol.into(),
            side,
            qty,
            price: Price::from_cents(cents),
            t,
            audit: None,
        }
    }

    #[test]
    fn a_trade_added_to_and_sold_in_parts_is_one_round_trip() {
        let mut b = TradeBook::default();
        assert_eq!(b.fill(&fill("A", Side::Buy, 100, 200, 1), 0).0, None);
        assert_eq!(b.fill(&fill("A", Side::Sell, 50, 300, 2), 0).0, None);
        assert_eq!(b.fill(&fill("A", Side::Buy, 100, 400, 3), 0).0, None);
        // Another symbol's fills never touch it.
        assert_eq!(b.fill(&fill("B", Side::Sell, 10, 100, 4), 0).0, None);
        let t = b.fill(&fill("A", Side::Sell, 150, 500, 5), 0).0.unwrap();
        assert_eq!(
            (t.side, t.qty, t.opened_at, t.closed_at),
            (Side::Buy, 200, 1, 5)
        );
        assert_eq!(t.entry_micros, 600_000_000);
        assert_eq!(t.exit_micros, 900_000_000);
        assert_eq!(t.result_micros(), 300_000_000);
    }

    #[test]
    fn crossing_zero_closes_one_trade_and_opens_the_other_side() {
        let mut b = TradeBook::default();
        b.fill(&fill("A", Side::Buy, 100, 200, 1), 0);
        let long = b.fill(&fill("A", Side::Sell, 150, 100, 2), 0).0.unwrap();
        assert_eq!((long.qty, long.result_micros()), (100, -100_000_000));
        let short = b.fill(&fill("A", Side::Buy, 50, 50, 3), 0).0.unwrap();
        assert_eq!(
            (short.side, short.qty, short.opened_at),
            (Side::Sell, 50, 2)
        );
        assert_eq!(short.result_micros(), 25_000_000);
    }

    #[test]
    fn each_trade_pays_its_fee_once() {
        let mut b = TradeBook::default();
        assert!(b.fill(&fill("A", Side::Buy, 100, 200, 1), 1_000_000).1);
        assert!(!b.fill(&fill("A", Side::Buy, 100, 200, 2), 1_000_000).1);
        assert!(!b.fill(&fill("A", Side::Sell, 50, 200, 3), 1_000_000).1);
        // Through zero: the long is done, and the short is a trade of its own.
        let (long, opened) = b.fill(&fill("A", Side::Sell, 200, 200, 4), 1_000_000);
        assert_eq!(long.unwrap().result_micros(), -1_000_000);
        assert!(opened);
    }

    #[test]
    fn a_reset_forgets_what_was_open() {
        let mut b = TradeBook::default();
        b.fill(&fill("A", Side::Buy, 100, 200, 1), 0);
        b.clear();
        // Without the reset this would have closed the long.
        assert_eq!(b.fill(&fill("A", Side::Sell, 100, 300, 2), 0).0, None);
    }
}
