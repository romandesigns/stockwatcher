use super::*;
use crate::wire::{ModifyCommand, PlaceCommand};
use serde_json::json;

const T0: i64 = 1_760_540_400_000;
/// A print big enough for any order here: size is its own section ("realism").
const ANY: u64 = u64::MAX;

fn c(cents: i64) -> Price {
    Price::from_cents(cents)
}

fn known(s: &str) -> bool {
    matches!(s, "SMPL" | "FXLO")
}

fn order(side: Side, order_type: OrderType, qty: i64) -> NewOrder {
    NewOrder {
        client_order_id: None,
        symbol: "SMPL".into(),
        side,
        order_type,
        qty,
        limit_price: None,
        stop_price: None,
        bracket: None,
    }
}

fn limit(side: Side, qty: i64, l: Price) -> NewOrder {
    NewOrder {
        limit_price: Some(l),
        ..order(side, OrderType::Limit, qty)
    }
}

fn stop(side: Side, qty: i64, s: Price) -> NewOrder {
    NewOrder {
        stop_price: Some(s),
        ..order(side, OrderType::Stop, qty)
    }
}

fn stop_limit(side: Side, qty: i64, s: Price, l: Price) -> NewOrder {
    NewOrder {
        stop_price: Some(s),
        limit_price: Some(l),
        ..order(side, OrderType::StopLimit, qty)
    }
}

fn place(b: &mut Broker, o: NewOrder) -> String {
    b.place(o, T0, known)
}

fn status(b: &Broker, id: &str) -> Status {
    b.order(id).unwrap().status
}

fn reject(b: &mut Broker, o: NewOrder) -> Option<RejectReason> {
    let id = place(b, o);
    assert_eq!(status(b, &id), Status::Rejected);
    b.order(&id).unwrap().reject_reason
}

fn dollars(micros: i128) -> f64 {
    micros as f64 / 1e6
}

// --- matching table ------------------------------------------------------------------------

#[test]
fn market_fills_on_the_first_trade_after_placement_at_that_price() {
    let mut b = Broker::new();
    let id = place(&mut b, order(Side::Buy, OrderType::Market, 100));
    assert_eq!(status(&b, &id), Status::Open);
    // Another symbol's trade does nothing.
    assert!(!b.on_trade("FXLO", c(50), ANY, T0 + 1).changed);
    let out = b.on_trade("SMPL", c(338), ANY, T0 + 2);
    assert_eq!(
        out.fills,
        vec![Fill {
            order_num: 1,
            symbol: "SMPL".into(),
            side: Side::Buy,
            qty: 100,
            price: c(338),
            t: T0 + 2,
            audit: Some(FillAudit {
                order_type: OrderType::Market,
                stop_price: None,
                limit_price: None,
                created_at: Some(T0),
                placed_seq: Some(1),
                fill_seq: 2,
            }),
        }]
    );
    let o = b.order(&id).unwrap();
    assert_eq!(
        (o.status, o.filled_qty, o.avg_fill_price, o.updated_at),
        (Status::Filled, 100, Some(c(338)), T0 + 2)
    );
}

/// A print executed before the order's last change is not evidence about the changed order: not
/// after a modify, not for a stop-limit's limit leg after its trigger, not for a bracket exit
/// opened by its entry.
#[test]
fn a_late_print_from_before_the_orders_last_change_does_not_fill_it() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Buy, 100, c(300)));
    b.modify(
        &id,
        Modify {
            limit_price: Some(c(338)),
            ..Modify::default()
        },
        T0 + 100,
    )
    .unwrap();
    assert!(!b.on_trade("SMPL", c(320), ANY, T0 + 99).changed);
    assert_eq!(status(&b, &id), Status::Open);
    assert_eq!(b.on_trade("SMPL", c(320), ANY, T0 + 100).fills.len(), 1);
}

#[test]
fn buy_limit_fills_only_when_traded_through_at_the_limit() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Buy, 100, c(338)));
    assert!(b.on_trade("SMPL", c(340), ANY, T0).fills.is_empty());
    // A touch at the limit does not fill.
    assert!(b.on_trade("SMPL", c(338), ANY, T0).fills.is_empty());
    assert_eq!(status(&b, &id), Status::Open);
    let out = b.on_trade("SMPL", c(337), ANY, T0 + 5);
    assert_eq!(out.fills.len(), 1);
    assert_eq!(
        out.fills[0].price,
        c(338),
        "fills at the limit, not the print"
    );
    assert_eq!(status(&b, &id), Status::Filled);
}

#[test]
fn sell_limit_fills_only_above_the_limit() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Sell, 10, c(400)));
    assert!(
        b.on_trade("SMPL", c(400), ANY, T0).fills.is_empty(),
        "touch"
    );
    assert!(b.on_trade("SMPL", c(390), ANY, T0).fills.is_empty());
    let out = b.on_trade("SMPL", c(401), ANY, T0);
    assert_eq!(out.fills[0].price, c(400));
    assert_eq!(status(&b, &id), Status::Filled);
}

#[test]
fn buy_stop_triggers_at_or_above_and_fills_on_that_trade_at_the_print() {
    let mut b = Broker::new();
    let id = place(&mut b, stop(Side::Buy, 100, c(350)));
    assert!(!b.on_trade("SMPL", c(349), ANY, T0).changed);
    let out = b.on_trade("SMPL", c(350), ANY, T0 + 1);
    assert_eq!(out.fills.len(), 1, "a print at the stop triggers it");
    assert_eq!(out.fills[0].price, c(350));
    assert_eq!(status(&b, &id), Status::Filled);

    let id = place(&mut b, stop(Side::Buy, 100, c(350)));
    let out = b.on_trade("SMPL", c(362), ANY, T0 + 2);
    assert_eq!(
        out.fills[0].price,
        c(362),
        "gap through: fills at the print"
    );
    assert_eq!(status(&b, &id), Status::Filled);
}

#[test]
fn sell_stop_triggers_at_or_below() {
    let mut b = Broker::new();
    let id = place(&mut b, stop(Side::Sell, 100, c(300)));
    assert!(!b.on_trade("SMPL", c(301), ANY, T0).changed);
    let out = b.on_trade("SMPL", c(295), ANY, T0);
    assert_eq!(out.fills[0].price, c(295));
    assert_eq!(status(&b, &id), Status::Filled);
    let id = place(&mut b, stop(Side::Sell, 1, c(300)));
    assert_eq!(b.on_trade("SMPL", c(300), ANY, T0).fills.len(), 1);
    assert_eq!(status(&b, &id), Status::Filled);
}

#[test]
fn stop_limit_triggers_then_is_a_limit_checked_from_the_next_trade() {
    let mut b = Broker::new();
    let id = place(&mut b, stop_limit(Side::Buy, 100, c(350), c(360)));
    assert!(!b.on_trade("SMPL", c(340), ANY, T0).changed);
    // Crosses the stop. 3.52 < 3.60 would fill a limit, but not on the triggering trade.
    let out = b.on_trade("SMPL", c(352), ANY, T0 + 1);
    assert!(out.changed && out.fills.is_empty());
    let o = b.order(&id).unwrap();
    assert_eq!((o.status, o.updated_at), (Status::Triggered, T0 + 1));
    // The market is outside the limit by the next trade, so it waits like any buy limit: a touch
    // does not fill, through does, at the limit.
    assert!(b.on_trade("SMPL", c(361), ANY, T0 + 2).fills.is_empty());
    assert!(b.on_trade("SMPL", c(360), ANY, T0 + 3).fills.is_empty());
    let out = b.on_trade("SMPL", c(355), ANY, T0 + 4);
    assert_eq!(out.fills[0].price, c(360));
    assert_eq!(status(&b, &id), Status::Filled);
}

#[test]
fn sell_stop_limit_triggers_downward() {
    let mut b = Broker::new();
    let id = place(&mut b, stop_limit(Side::Sell, 100, c(300), c(295)));
    assert!(!b.on_trade("SMPL", c(301), ANY, T0).changed);
    assert!(b.on_trade("SMPL", c(299), ANY, T0).fills.is_empty());
    assert_eq!(status(&b, &id), Status::Triggered);
    assert!(b.on_trade("SMPL", c(294), ANY, T0).fills.is_empty());
    assert!(
        b.on_trade("SMPL", c(295), ANY, T0).fills.is_empty(),
        "touch"
    );
    assert_eq!(b.on_trade("SMPL", c(296), ANY, T0).fills[0].price, c(295));
}

/// Owner's replay of 2026-12-07: NTHI was bought at $3.07, the most the order allowed, while it
/// traded cheaper. Four breakout entries in that session paid their limit the same way.
#[test]
fn a_limit_already_at_the_market_pays_the_market_price_not_its_limit() {
    // A buy limit above the market, and its mirror.
    let mut b = Broker::new();
    b.on_trade("SMPL", c(300), ANY, T0 - 1);
    let id = place(&mut b, limit(Side::Buy, 100, c(307)));
    let out = b.on_trade("SMPL", c(301), ANY, T0);
    assert_eq!(out.fills[0].price, c(301));
    assert_eq!(status(&b, &id), Status::Filled);
    place(&mut b, limit(Side::Sell, 100, c(290)));
    // The estimated bid is the lowest of the last prints.
    assert_eq!(b.on_trade("SMPL", c(301), ANY, T0).fills[0].price, c(300));

    // A stop-limit triggered inside its limit.
    let mut b = Broker::new();
    place(&mut b, stop_limit(Side::Buy, 100, c(300), c(307)));
    assert!(b.on_trade("SMPL", c(300), ANY, T0).fills.is_empty());
    assert_eq!(b.on_trade("SMPL", c(302), ANY, T0).fills[0].price, c(302));

    // It pays the spread, and never more than the limit: an ask beyond it makes the order wait.
    let mut b = Broker::new();
    b.set_spread("SMPL", Some(0.04));
    b.on_trade("SMPL", c(300), ANY, T0 - 1);
    place(&mut b, limit(Side::Buy, 100, c(310)));
    assert_eq!(b.on_trade("SMPL", c(300), ANY, T0).fills[0].price, c(306));
    place(&mut b, limit(Side::Buy, 100, c(303)));
    assert_eq!(b.on_trade("SMPL", c(300), ANY, T0).fills[0].price, c(303));
}

/// Once the market has left it, the rest of an order waits, and is not improved again; moving the
/// limit back to the market is a new arrival.
#[test]
fn a_limit_the_market_left_waits_until_it_is_moved() {
    let mut b = Broker::new();
    b.on_trade("SMPL", c(300), ANY, T0 - 1);
    let id = place(&mut b, limit(Side::Buy, 100, c(305)));
    assert_eq!(b.on_trade("SMPL", c(300), 40, T0).fills[0].qty, 40);
    assert!(b.on_trade("SMPL", c(306), ANY, T0).fills.is_empty());
    let out = b.on_trade("SMPL", c(301), 10, T0 + 60_000);
    assert_eq!((out.fills[0].qty, out.fills[0].price), (10, c(305)));
    let to = |cents| Modify {
        limit_price: Some(c(cents)),
        ..Modify::default()
    };
    b.modify(&id, to(320), T0 + 60_000).unwrap();
    let out = b.on_trade("SMPL", c(301), ANY, T0 + 60_001);
    assert_eq!((out.fills[0].qty, out.fills[0].price), (50, c(301)));
}

#[test]
fn within_one_trade_orders_fill_in_creation_order() {
    let mut b = Broker::new();
    let a = place(&mut b, limit(Side::Buy, 10, c(340)));
    let m = place(&mut b, order(Side::Sell, OrderType::Market, 5));
    let s = place(&mut b, stop(Side::Sell, 7, c(340)));
    let out = b.on_trade("SMPL", c(330), ANY, T0);
    let ids: Vec<String> = out
        .fills
        .iter()
        .map(|f| format!("o-{}", f.order_num))
        .collect();
    assert_eq!(ids, vec![a, m, s]);
    assert!(
        out.fills
            .iter()
            .all(|f| f.audit.as_ref().unwrap().fill_seq == 4)
    );
    assert_eq!(
        out.fills
            .iter()
            .map(|f| f.audit.as_ref().unwrap().placed_seq)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2), Some(3)]
    );
    // Net: +10 at 3.40, -5 at 3.30, -7 at 3.30 → short 2.
    assert_eq!(b.position("SMPL").unwrap().qty, -2);
}

#[test]
fn a_big_enough_print_fills_the_whole_order() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Buy, 100_000, c(100)));
    let out = b.on_trade("SMPL", c(99), 100_000, T0);
    assert_eq!(out.fills[0].qty, 100_000);
    assert_eq!(b.order(&id).unwrap().filled_qty, 100_000);
}

// --- validation ----------------------------------------------------------------------------

#[test]
fn tick_grid_is_cents_from_one_dollar_and_hundredths_of_a_cent_below() {
    assert!(on_tick_grid(c(100)));
    assert!(on_tick_grid(c(338)));
    assert!(!on_tick_grid(Price::from_micros(3_385_000)));
    assert!(!on_tick_grid(Price::from_micros(1_000_100)), "$1.0001");
    assert!(on_tick_grid(Price::from_micros(999_900)), "$0.9999");
    assert!(on_tick_grid(Price::from_micros(152_500)), "$0.1525");
    assert!(!on_tick_grid(Price::from_micros(152_550)), "$0.15255");
}

#[test]
fn sub_penny_is_rejected_above_and_below_a_dollar() {
    let mut b = Broker::new();
    let above = limit(Side::Buy, 1, Price::from_micros(3_385_000));
    assert_eq!(reject(&mut b, above), Some(RejectReason::SubPenny));
    let below = limit(Side::Buy, 1, Price::from_micros(152_550));
    assert_eq!(reject(&mut b, below), Some(RejectReason::SubPenny));
    // The stop of a stop-limit is checked too.
    let sl = stop_limit(Side::Buy, 1, Price::from_micros(3_385_000), c(340));
    assert_eq!(reject(&mut b, sl), Some(RejectReason::SubPenny));
    // On-grid sub-dollar is fine.
    let ok = place(&mut b, limit(Side::Buy, 1, Price::from_micros(152_500)));
    assert_eq!(status(&b, &ok), Status::Open);
}

#[test]
fn bad_qty_unknown_symbol_missing_and_bad_price_are_rejected_into_state() {
    let mut b = Broker::new();
    for q in [0, -5, MAX_QTY + 1] {
        assert_eq!(
            reject(&mut b, order(Side::Buy, OrderType::Market, q)),
            Some(RejectReason::BadQty)
        );
    }
    let unknown = NewOrder {
        symbol: "NOPE".into(),
        ..order(Side::Buy, OrderType::Market, 1)
    };
    assert_eq!(reject(&mut b, unknown), Some(RejectReason::UnknownSymbol));
    assert_eq!(
        reject(&mut b, order(Side::Buy, OrderType::Limit, 1)),
        Some(RejectReason::MissingPrice)
    );
    assert_eq!(
        reject(&mut b, order(Side::Sell, OrderType::Stop, 1)),
        Some(RejectReason::MissingPrice)
    );
    let half = NewOrder {
        limit_price: Some(c(340)),
        ..order(Side::Buy, OrderType::StopLimit, 1)
    };
    assert_eq!(reject(&mut b, half), Some(RejectReason::MissingPrice));
    assert_eq!(
        reject(&mut b, limit(Side::Buy, 1, Price::ZERO)),
        Some(RejectReason::BadPrice)
    );
    // Rejected orders never fill and live in the finished list.
    assert!(!b.on_trade("SMPL", c(1), ANY, T0).changed);
    assert!(b.orders().iter().all(|o| o.status == Status::Rejected));
}

#[test]
fn prices_an_order_type_does_not_use_are_dropped() {
    let mut b = Broker::new();
    let o = NewOrder {
        limit_price: Some(c(340)),
        stop_price: Some(Price::from_micros(1)), // would be sub-penny if it counted
        ..order(Side::Buy, OrderType::Market, 1)
    };
    let id = place(&mut b, o);
    let o = b.order(&id).unwrap();
    assert_eq!(
        (o.status, o.limit_price, o.stop_price),
        (Status::Open, None, None)
    );
}

// --- modify / cancel -----------------------------------------------------------------------

#[test]
fn modify_keeps_the_id_and_the_queue_position() {
    let mut b = Broker::new();
    let a = place(&mut b, limit(Side::Buy, 10, c(330)));
    let x = place(&mut b, limit(Side::Buy, 10, c(340)));
    let seq = b.seq();
    b.modify(
        &a,
        Modify {
            qty: Some(20),
            limit_price: Some(c(345)),
            ..Modify::default()
        },
        T0 + 9,
    )
    .unwrap();
    assert_eq!(b.seq(), seq + 1);
    let o = b.order(&a).unwrap();
    assert_eq!(
        (o.qty, o.limit_price, o.updated_at),
        (20, Some(c(345)), T0 + 9)
    );
    let out = b.on_trade("SMPL", c(335), ANY, T0 + 10);
    assert_eq!(
        out.fills.iter().map(|f| f.order_num).collect::<Vec<_>>(),
        vec![1, 2],
        "{a} still fills before {x}"
    );
}

#[test]
fn modify_of_a_non_open_order_is_not_open_and_changes_nothing() {
    let mut b = Broker::new();
    let filled = place(&mut b, order(Side::Buy, OrderType::Market, 1));
    b.on_trade("SMPL", c(300), ANY, T0);
    let cancelled = place(&mut b, limit(Side::Buy, 1, c(100)));
    b.cancel(&cancelled, T0).unwrap();
    let rejected = place(&mut b, order(Side::Buy, OrderType::Market, 0));
    let before = b.state();
    let m = Modify {
        qty: Some(5),
        ..Modify::default()
    };
    for id in [
        &filled,
        &cancelled,
        &rejected,
        &"o-999".to_string(),
        &"x".to_string(),
    ] {
        assert_eq!(b.modify(id, m.clone(), T0), Err(CommandError::NotOpen));
        assert_eq!(b.cancel(id, T0), Err(CommandError::NotOpen));
    }
    assert_eq!(b.state(), before);
    assert_eq!(CommandError::NotOpen.code(), "not_open");
}

#[test]
fn modify_validates_like_place_and_leaves_the_order_alone_on_error() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Buy, 10, c(330)));
    let m_order = place(&mut b, order(Side::Buy, OrderType::Market, 10));
    let before = b.state();
    assert_eq!(
        b.modify(
            &id,
            Modify {
                qty: Some(0),
                ..Modify::default()
            },
            T0
        ),
        Err(CommandError::Invalid(RejectReason::BadQty))
    );
    assert_eq!(
        b.modify(
            &id,
            Modify {
                limit_price: Some(Price::from_micros(3_301_000)),
                ..Modify::default()
            },
            T0
        ),
        Err(CommandError::Invalid(RejectReason::SubPenny))
    );
    assert!(matches!(
        b.modify(&id, Modify::default(), T0),
        Err(CommandError::BadOrder(_))
    ));
    assert!(matches!(
        b.modify(
            &id,
            Modify {
                stop_price: Some(c(300)),
                ..Modify::default()
            },
            T0
        ),
        Err(CommandError::BadOrder(_))
    ));
    assert!(matches!(
        b.modify(
            &m_order,
            Modify {
                limit_price: Some(c(300)),
                ..Modify::default()
            },
            T0
        ),
        Err(CommandError::BadOrder(_))
    ));
    assert_eq!(b.state(), before);
}

#[test]
fn a_triggered_stop_limit_can_move_its_limit_but_not_its_stop() {
    let mut b = Broker::new();
    let id = place(&mut b, stop_limit(Side::Buy, 10, c(350), c(355)));
    b.on_trade("SMPL", c(351), ANY, T0);
    assert_eq!(status(&b, &id), Status::Triggered);
    let stop_move = Modify {
        stop_price: Some(c(352)),
        ..Modify::default()
    };
    assert!(matches!(
        b.modify(&id, stop_move, T0),
        Err(CommandError::BadOrder(_))
    ));
    let limit_move = Modify {
        limit_price: Some(c(360)),
        ..Modify::default()
    };
    b.modify(&id, limit_move, T0).unwrap();
    assert_eq!(b.on_trade("SMPL", c(358), ANY, T0).fills[0].price, c(358));
}

#[test]
fn cancel_finishes_a_working_order() {
    let mut b = Broker::new();
    let id = place(&mut b, stop_limit(Side::Sell, 10, c(300), c(299)));
    b.cancel(&id, T0 + 3).unwrap();
    let o = b.order(&id).unwrap();
    assert_eq!((o.status, o.updated_at), (Status::Cancelled, T0 + 3));
    assert!(!b.on_trade("SMPL", c(100), ANY, T0).changed);
}

// --- positions and P&L ---------------------------------------------------------------------

fn fill_market(b: &mut Broker, side: Side, qty: i64, cents: i64) {
    // Far enough apart that earlier prints say nothing about this one's bid and ask.
    let t = T0 + b.seq() as i64 * 60_000;
    place(b, order(side, OrderType::Market, qty));
    assert_eq!(b.on_trade("SMPL", c(cents), ANY, t).fills.len(), 1);
}

#[test]
fn average_price_and_realized_pnl_on_a_long() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 100, 300);
    fill_market(&mut b, Side::Buy, 100, 400);
    let p = b.position("SMPL").unwrap();
    assert_eq!(p.qty, 200);
    assert_eq!(p.avg_price_micros(), 3_500_000.0);
    assert_eq!(dollars(b.cash()), 100_000.0 - 300.0 - 400.0);
    // Sell 50 at 4.00: realizes (4.00 − 3.50) × 50 = 25; the average is unchanged.
    fill_market(&mut b, Side::Sell, 50, 400);
    let p = b.position("SMPL").unwrap();
    assert_eq!((p.qty, p.avg_price_micros()), (150, 3_500_000.0));
    assert_eq!(dollars(p.realized), 25.0);
    assert_eq!(dollars(b.realized()), 25.0);
    assert_eq!(dollars(b.cash()), 100_000.0 - 700.0 + 200.0);
}

#[test]
fn short_positions_are_signed_and_profit_when_covered_lower() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Sell, 100, 500);
    let p = b.position("SMPL").unwrap();
    assert_eq!((p.qty, p.avg_price_micros()), (-100, 5_000_000.0));
    assert_eq!(dollars(b.cash()), 100_500.0, "a short sale credits cash");
    fill_market(&mut b, Side::Sell, 100, 300);
    assert_eq!(b.position("SMPL").unwrap().avg_price_micros(), 4_000_000.0);
    // Cover 50 at 3.50: realizes (4.00 − 3.50) × 50 = 25.
    fill_market(&mut b, Side::Buy, 50, 350);
    let p = b.position("SMPL").unwrap();
    assert_eq!((p.qty, dollars(p.realized)), (-150, 25.0));
}

#[test]
fn flipping_long_to_short_through_zero() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 100, 300);
    // Sell 150 at 3.20: closes 100 for +20, opens short 50 at 3.20.
    fill_market(&mut b, Side::Sell, 150, 320);
    let p = b.position("SMPL").unwrap();
    assert_eq!((p.qty, p.avg_price_micros()), (-50, 3_200_000.0));
    assert_eq!(dollars(p.realized), 20.0);
    // And back: buy 80 at 3.10 closes 50 for +5, opens long 30 at 3.10.
    fill_market(&mut b, Side::Buy, 80, 310);
    let p = b.position("SMPL").unwrap();
    assert_eq!((p.qty, p.avg_price_micros()), (30, 3_100_000.0));
    assert_eq!(dollars(p.realized), 25.0);
    assert_eq!(dollars(b.realized()), 25.0);
    assert_eq!(
        dollars(b.cash()),
        100_000.0 - 300.0 + 480.0 - 248.0,
        "cash moves by the full traded value"
    );
}

#[test]
fn a_flat_position_is_dropped_but_its_pnl_stays_in_the_account() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 100, 300);
    fill_market(&mut b, Side::Sell, 100, 290);
    assert!(b.position("SMPL").is_none());
    assert_eq!(b.positions().count(), 0);
    assert_eq!(dollars(b.realized()), -10.0);
    assert_eq!(dollars(b.cash()), 99_990.0);
    // A new position starts its own realized P&L from zero.
    fill_market(&mut b, Side::Buy, 10, 300);
    assert_eq!(b.position("SMPL").unwrap().realized, 0);
    assert_eq!(dollars(b.realized()), -10.0);
}

#[test]
fn proportional_basis_with_an_uneven_average() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 1, 100);
    fill_market(&mut b, Side::Buy, 2, 101);
    // avg = 3.02 / 3 = 1.00666…; selling everything leaves no residue.
    fill_market(&mut b, Side::Sell, 1, 102);
    fill_market(&mut b, Side::Sell, 2, 102);
    assert!(b.position("SMPL").is_none());
    assert_eq!(dollars(b.realized()), 0.04);
    assert_eq!(b.cash(), STARTING_CASH_MICROS + 40_000);
}

// --- retention, reset, seq -----------------------------------------------------------------

#[test]
fn only_the_last_fifty_finished_orders_are_kept() {
    let mut b = Broker::new();
    let working = place(&mut b, limit(Side::Buy, 1, c(100)));
    for _ in 0..60 {
        place(&mut b, order(Side::Buy, OrderType::Market, 0));
    }
    let orders = b.orders();
    assert_eq!(orders.len(), 1 + FINISHED_RETAINED);
    assert_eq!(orders[0].id(), working, "working orders are never aged out");
    assert_eq!(orders[1].num, 12, "o-2..o-11 aged out");
    assert!(b.order("o-2").is_none());
    assert_eq!(b.cancel("o-2", T0), Err(CommandError::NotOpen));
}

#[test]
fn the_account_size_applies_to_an_untouched_account_and_never_to_a_trade_in_progress() {
    let small = 200 * 1_000_000;
    let mut b = Broker::new();
    let seq = b.seq();
    assert!(b.set_starting_cash(small));
    assert_eq!((b.cash(), b.available()), (small, small));
    assert!(b.seq() > seq);
    assert!(!b.set_starting_cash(small), "nothing changed");
    fill_market(&mut b, Side::Buy, 10, 300);
    assert!(!b.set_starting_cash(500 * 1_000_000));
    assert_eq!(b.cash(), small - 30 * 1_000_000, "the open trade's money");
    b.reset();
    assert_eq!(b.cash(), 500 * 1_000_000);
    assert_eq!(b.starting_cash(), 500 * 1_000_000);
}

#[test]
fn reset_is_a_flat_account_with_no_orders_and_ids_keep_counting() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 100, 300);
    fill_market(&mut b, Side::Sell, 40, 310);
    place(&mut b, limit(Side::Buy, 1, c(100)));
    let seq = b.seq();
    b.reset();
    assert!(b.seq() > seq);
    assert_eq!(b.cash(), STARTING_CASH_MICROS);
    assert_eq!(b.realized(), 0);
    assert!(b.orders().is_empty());
    assert_eq!(b.positions().count(), 0);
    assert!(
        !b.on_trade("SMPL", c(1), ANY, T0).changed,
        "old orders are gone"
    );
    assert_eq!(place(&mut b, limit(Side::Buy, 1, c(100))), "o-4");
}

#[test]
fn seq_moves_only_on_change() {
    let mut b = Broker::new();
    assert_eq!(b.seq(), 0);
    place(&mut b, limit(Side::Buy, 1, c(100)));
    assert_eq!(b.seq(), 1);
    b.on_trade("SMPL", c(200), ANY, T0);
    b.on_trade("FXLO", c(50), ANY, T0);
    assert_eq!(b.seq(), 1);
    let _ = b.cancel("o-9", T0);
    assert_eq!(b.seq(), 1);
    b.on_trade("SMPL", c(99), ANY, T0);
    assert_eq!(b.seq(), 2);
}

#[test]
fn deterministic_for_the_same_inputs() {
    let run = || {
        let mut b = Broker::new();
        place(&mut b, stop_limit(Side::Buy, 10, c(310), c(320)));
        place(&mut b, limit(Side::Sell, 5, c(330)));
        for (i, p) in [300, 305, 311, 318, 331, 325].into_iter().enumerate() {
            b.on_trade("SMPL", c(p), ANY, T0 + i as i64);
        }
        serde_json::to_string(&b.state()).unwrap()
    };
    assert_eq!(run(), run());
}

// --- wire ----------------------------------------------------------------------------------

#[test]
fn state_json_matches_the_contract() {
    let mut b = Broker::new();
    let cmd: PlaceCommand = serde_json::from_value(json!({
        "clientOrderId": "c-1697", "symbol": " smpl", "side": "buy",
        "orderType": "limit", "qty": 100, "limitPrice": 3.38
    }))
    .unwrap();
    b.place(cmd.into_new_order(), T0, known);
    let v = serde_json::to_value(b.state()).unwrap();
    assert_eq!(
        v,
        json!({
            "type": "paper.state", "simulated": true, "broker": "simulator", "seq": 1,
            "account": {"startingCash": 100000.0, "cash": 100000.0, "realizedPnl": 0.0,
                        "buyingPower": 99662.0, "dayPnl": 0.0, "dailyLossLimit": null,
                        "stoppedToday": false},
            "notice": null,
            "orders": [{
                "id": "o-1", "clientOrderId": "c-1697", "symbol": "SMPL", "side": "buy",
                "orderType": "limit", "qty": 100, "filledQty": 0, "avgFillPrice": null,
                "limitPrice": 3.38, "stopPrice": null, "status": "open", "rejectReason": null,
                "createdAt": T0, "updatedAt": T0,
                "parentId": null, "role": null, "ocoGroup": null
            }],
            "positions": [],
            "fills": []
        })
    );
    let out = b.on_trade("SMPL", c(337), ANY, T0 + 12_345);
    let fill = serde_json::to_value(wire::PaperFill::from(&out.fills[0])).unwrap();
    assert_eq!(
        fill,
        json!({"type": "paper.fill", "simulated": true, "broker": "simulator", "orderId": "o-1", "symbol": "SMPL",
               "side": "buy", "qty": 100, "price": 3.38, "t": T0 + 12_345,
               "audit": {"version":1,"priceMicros":"3380000","orderType":"limit",
                         "stopPriceMicros":null,"limitPriceMicros":"3380000","createdAt":T0,
                         "placedSeq":"1","fillSeq":"2"}})
    );
    let v = serde_json::to_value(b.state()).unwrap();
    assert_eq!(v["account"]["cash"], 99_662.0);
    assert_eq!(
        v["positions"],
        json!([{"symbol": "SMPL", "qty": 100, "avgPrice": 3.38, "realizedPnl": 0.0}])
    );
    assert_eq!(v["orders"][0]["status"], "filled");
    assert_eq!(v["orders"][0]["avgFillPrice"], 3.38);
    assert_eq!(
        v["fills"],
        json!([{"orderId": "o-1", "symbol": "SMPL", "side": "buy", "qty": 100, "price": 3.38,
                "t": T0 + 12_345, "role": null,
                "audit": {"version":1,"priceMicros":"3380000","orderType":"limit",
                          "stopPriceMicros":null,"limitPriceMicros":"3380000","createdAt":T0,
                          "placedSeq":"1","fillSeq":"2"}}])
    );
}

#[test]
fn wire_conversion_rounds_to_micros_then_the_broker_checks_the_grid() {
    let mut b = Broker::new();
    let place_json = |b: &mut Broker, v: serde_json::Value| {
        let cmd: PlaceCommand = serde_json::from_value(v).unwrap();
        let id = b.place(cmd.into_new_order(), T0, known);
        b.order(&id).unwrap().clone()
    };
    // Float noise around a valid price is not a rejection.
    let o = place_json(
        &mut b,
        json!({"symbol":"SMPL","side":"sell","orderType":"stop_limit","qty":1,
               "stopPrice": 0.1 + 0.2, "limitPrice": 0.29}),
    );
    assert_eq!(o.status, Status::Open);
    assert_eq!(o.stop_price, Some(Price::from_micros(300_000)));
    let o = place_json(
        &mut b,
        json!({"symbol":"SMPL","side":"buy","orderType":"limit","qty":1,"limitPrice":3.385}),
    );
    assert_eq!(o.reject_reason, Some(RejectReason::SubPenny));
    let o = place_json(
        &mut b,
        json!({"symbol":"SMPL","side":"buy","orderType":"market","qty":1.5}),
    );
    assert_eq!(o.reject_reason, Some(RejectReason::BadQty));
    let o = place_json(
        &mut b,
        json!({"symbol":"SMPL","side":"buy","orderType":"limit","qty":1,"limitPrice":1e300}),
    );
    assert_eq!(o.reject_reason, Some(RejectReason::BadPrice));
    // Shape errors are not orders at all.
    for bad in [
        json!({"symbol":"SMPL","side":"hold","orderType":"market","qty":1}),
        json!({"symbol":"SMPL","side":"buy","orderType":"trailing","qty":1}),
        json!({"symbol":"SMPL","side":"buy","orderType":"market"}),
        json!({"symbol":"SMPL","side":"buy","orderType":"market","qty":"1"}),
    ] {
        assert!(serde_json::from_value::<PlaceCommand>(bad).is_err());
    }
    let (id, m) = serde_json::from_value::<ModifyCommand>(json!({"id":"o-7","limitPrice":3.36}))
        .unwrap()
        .into_modify();
    assert_eq!(id, "o-7");
    assert_eq!(
        m,
        Modify {
            limit_price: Some(c(336)),
            ..Modify::default()
        }
    );
}

// --- brackets ------------------------------------------------------------------------------

fn bracket(o: NewOrder, tp: Price, sl: Price) -> NewOrder {
    NewOrder {
        bracket: Some(Bracket {
            take_profit: Some(tp),
            stop_loss: Some(sl),
        }),
        ..o
    }
}

/// Places a bracket and returns the (entry, take-profit, stop-loss) ids.
fn place_bracket(b: &mut Broker, o: NewOrder, tp: Price, sl: Price) -> (String, String, String) {
    let entry = place(b, bracket(o, tp, sl));
    let n = parse_id(&entry).unwrap();
    assert_eq!(status(b, &entry), Status::Open, "bracket accepted");
    (entry, format!("o-{}", n + 1), format!("o-{}", n + 2))
}

fn statuses(b: &Broker, ids: [&str; 3]) -> [Status; 3] {
    ids.map(|id| status(b, id))
}

fn set_limit(p: Price) -> Modify {
    Modify {
        limit_price: Some(p),
        ..Modify::default()
    }
}

fn set_stop(p: Price) -> Modify {
    Modify {
        stop_price: Some(p),
        ..Modify::default()
    }
}

#[test]
fn a_long_bracket_is_an_entry_and_two_pending_opposite_exits_in_one_step() {
    let mut b = Broker::new();
    let seq = b.seq();
    let entry = place(
        &mut b,
        bracket(limit(Side::Buy, 1428, c(338)), c(350), c(331)),
    );
    assert_eq!(b.seq(), seq + 1, "one state change for all three");
    let orders = b.orders();
    assert_eq!(orders.len(), 3);
    let [e, tp, sl] = [orders[0], orders[1], orders[2]];
    assert_eq!(e.id(), entry);
    assert_eq!(
        (e.status, e.role, e.parent_num, e.oco_group),
        (Status::Open, Some(Role::Entry), None, Some(1))
    );
    assert_eq!(
        (
            tp.num,
            tp.side,
            tp.order_type,
            tp.qty,
            tp.limit_price,
            tp.stop_price
        ),
        (2, Side::Sell, OrderType::Limit, 1428, Some(c(350)), None)
    );
    assert_eq!(
        (
            sl.num,
            sl.side,
            sl.order_type,
            sl.qty,
            sl.limit_price,
            sl.stop_price
        ),
        (3, Side::Sell, OrderType::Stop, 1428, None, Some(c(331)))
    );
    for (x, role) in [(tp, Role::TakeProfit), (sl, Role::StopLoss)] {
        assert_eq!(
            (x.status, x.role, x.parent_num, x.oco_group, x.created_at),
            (Status::Pending, Some(role), Some(1), Some(1), T0)
        );
        assert!(x.status.is_working());
        assert_eq!(x.client_order_id, None);
    }
    // The next order (bracket or not) continues the ids; the next bracket the groups.
    let (e2, ..) = place_bracket(
        &mut b,
        order(Side::Buy, OrderType::Market, 1),
        c(400),
        c(300),
    );
    assert_eq!(e2, "o-4");
    assert_eq!(b.order("o-4").unwrap().oco_group, Some(2));
}

#[test]
fn a_short_bracket_exits_with_a_buy_limit_and_a_buy_stop() {
    let mut b = Broker::new();
    let (_, tp, sl) = place_bracket(&mut b, limit(Side::Sell, 10, c(400)), c(380), c(410));
    let tp = b.order(&tp).unwrap();
    assert_eq!(
        (tp.side, tp.order_type, tp.limit_price),
        (Side::Buy, OrderType::Limit, Some(c(380)))
    );
    let sl = b.order(&sl).unwrap();
    assert_eq!(
        (sl.side, sl.order_type, sl.stop_price),
        (Side::Buy, OrderType::Stop, Some(c(410)))
    );
}

#[test]
fn pending_exits_neither_fill_nor_trigger_before_the_entry_fills() {
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    // Through the take-profit, then a touch of the entry: neither fills the buy limit 3.38, and
    // the exits do not react to either.
    assert!(!b.on_trade("SMPL", c(360), ANY, T0).changed);
    assert!(
        !b.on_trade("SMPL", c(338), ANY, T0).changed,
        "touch of the entry"
    );
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Open, Status::Pending, Status::Pending]
    );
}

#[test]
fn exits_open_on_the_entry_fill_but_never_fill_on_that_same_trade() {
    // Long: a print at 3.20 fills the buy limit 3.38 and is through the 3.31 stop-loss.
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    let out = b.on_trade("SMPL", c(320), ANY, T0 + 1);
    assert_eq!(out.fills.len(), 1, "only the entry");
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Filled, Status::Open, Status::Open]
    );
    assert_eq!(b.order(&tp).unwrap().updated_at, T0 + 1);
    // From the next trade the stop-loss is live: 3.25 <= 3.31 fills it at the print.
    let out = b.on_trade("SMPL", c(325), ANY, T0 + 60_000);
    assert_eq!(out.fills.len(), 1);
    assert_eq!(out.fills[0].order_num, 3);
    assert_eq!(out.fills[0].price, c(325));
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Filled, Status::Cancelled, Status::Filled]
    );
    assert!(b.position("SMPL").is_none(), "flat again");

    // A buy stop entry gapping through the take-profit: the exit waits for the next print.
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, stop(Side::Buy, 100, c(340)), c(350), c(331));
    let out = b.on_trade("SMPL", c(360), ANY, T0);
    assert_eq!(out.fills.len(), 1);
    assert_eq!(statuses(&b, [&e, &tp, &sl])[1], Status::Open);
    let out = b.on_trade("SMPL", c(355), ANY, T0 + 1);
    assert_eq!(
        (out.fills[0].order_num, out.fills[0].price),
        (2, c(355)),
        "sell limit 3.50 opened below the market, so it sells at the market"
    );
    assert_eq!(b.realized(), -5 * 1_000_000, "(3.55 - 3.60) x 100");

    // Short, market entry: the entry's own print is through the take-profit.
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(
        &mut b,
        order(Side::Sell, OrderType::Market, 10),
        c(380),
        c(420),
    );
    assert_eq!(b.on_trade("SMPL", c(370), ANY, T0).fills.len(), 1);
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Filled, Status::Open, Status::Open]
    );
    // The buy limit 3.80 opened above the market: it buys at the ask, not at its limit.
    assert_eq!(b.on_trade("SMPL", c(379), ANY, T0).fills[0].price, c(379));
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Filled, Status::Filled, Status::Cancelled]
    );
}

#[test]
fn either_exit_filling_cancels_the_other() {
    for (side, tp_px, sl_px, tp_hit, sl_hit) in [
        (Side::Buy, 350, 330, 351, 330),
        (Side::Sell, 330, 350, 329, 350),
    ] {
        // Take-profit side.
        let mut b = Broker::new();
        let mkt = order(side, OrderType::Market, 5);
        let (_, tp, sl) = place_bracket(&mut b, mkt.clone(), c(tp_px), c(sl_px));
        b.on_trade("SMPL", c(340), ANY, T0);
        let out = b.on_trade("SMPL", c(tp_hit), ANY, T0 + 7);
        assert_eq!(out.fills.len(), 1);
        let sib = b.order(&sl).unwrap();
        assert_eq!(
            (
                status(&b, &tp),
                sib.status,
                sib.reject_reason,
                sib.updated_at
            ),
            (Status::Filled, Status::Cancelled, None, T0 + 7),
            "{side:?}"
        );
        assert!(b.position("SMPL").is_none());
        assert!(
            !b.on_trade("SMPL", c(sl_hit), ANY, T0).changed,
            "nothing left"
        );

        // Stop-loss side.
        let mut b = Broker::new();
        let (_, tp, sl) = place_bracket(&mut b, mkt, c(tp_px), c(sl_px));
        b.on_trade("SMPL", c(340), ANY, T0);
        assert_eq!(b.on_trade("SMPL", c(sl_hit), ANY, T0).fills.len(), 1);
        assert_eq!(
            (status(&b, &tp), status(&b, &sl)),
            (Status::Cancelled, Status::Filled),
            "{side:?}"
        );
        assert!(b.position("SMPL").is_none());
    }
}

#[test]
fn cancelling_the_entry_cancels_its_pending_exits() {
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    let other = place(&mut b, limit(Side::Buy, 1, c(100)));
    let seq = b.seq();
    b.cancel(&e, T0 + 4).unwrap();
    assert_eq!(b.seq(), seq + 1);
    assert_eq!(statuses(&b, [&e, &tp, &sl]), [Status::Cancelled; 3]);
    assert_eq!(b.order(&sl).unwrap().updated_at, T0 + 4);
    assert_eq!(status(&b, &other), Status::Open, "unrelated orders stay");
    let out = b.on_trade("SMPL", c(99), ANY, T0);
    assert_eq!(out.fills.len(), 1, "only the unrelated limit");

    // Also once a stop-limit entry has triggered (still unfilled, exits still pending).
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(
        &mut b,
        stop_limit(Side::Sell, 10, c(300), c(299)),
        c(280),
        c(310),
    );
    b.on_trade("SMPL", c(300), ANY, T0);
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Triggered, Status::Pending, Status::Pending]
    );
    b.cancel(&e, T0).unwrap();
    assert_eq!(statuses(&b, [&e, &tp, &sl]), [Status::Cancelled; 3]);
}

#[test]
fn cancelling_one_exit_leaves_the_other_working_and_unlinked() {
    // While pending: the survivor opens with the entry and works alone.
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    b.cancel(&tp, T0).unwrap();
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Open, Status::Cancelled, Status::Pending]
    );
    b.on_trade("SMPL", c(337), ANY, T0);
    assert_eq!(status(&b, &sl), Status::Open);
    assert_eq!(b.order(&sl).unwrap().oco_group, Some(1), "group kept");
    assert_eq!(b.on_trade("SMPL", c(330), ANY, T0).fills[0].order_num, 3);

    // While open: cancelling the stop-loss leaves the take-profit open.
    let mut b = Broker::new();
    let mkt = order(Side::Buy, OrderType::Market, 1);
    let (e, tp, sl) = place_bracket(&mut b, mkt, c(350), c(331));
    b.on_trade("SMPL", c(340), ANY, T0);
    b.cancel(&sl, T0).unwrap();
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Filled, Status::Open, Status::Cancelled]
    );
    assert!(
        b.on_trade("SMPL", c(300), ANY, T0).fills.is_empty(),
        "no stop any more"
    );
    assert_eq!(b.on_trade("SMPL", c(351), ANY, T0).fills[0].order_num, 2);
}

#[test]
fn a_pending_exit_can_be_modified() {
    let mut b = Broker::new();
    let (_, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    let seq = b.seq();
    b.modify(&tp, set_limit(c(355)), T0 + 3).unwrap();
    b.modify(&sl, set_stop(c(320)), T0 + 3).unwrap();
    let qty = Modify {
        qty: Some(50),
        ..Modify::default()
    };
    b.modify(&sl, qty, T0 + 3).unwrap();
    assert_eq!(b.seq(), seq + 3);
    let o = b.order(&tp).unwrap();
    assert_eq!(
        (o.status, o.limit_price, o.updated_at),
        (Status::Pending, Some(c(355)), T0 + 3)
    );
    let o = b.order(&sl).unwrap();
    assert_eq!(
        (o.status, o.stop_price, o.qty),
        (Status::Pending, Some(c(320)), 50)
    );
    // Exits keep their own type's field: a take-profit has no stop, a stop-loss no limit.
    assert!(matches!(
        b.modify(&tp, set_stop(c(330)), T0),
        Err(CommandError::BadOrder(_))
    ));
    assert!(matches!(
        b.modify(&sl, set_limit(c(330)), T0),
        Err(CommandError::BadOrder(_))
    ));
}

#[test]
fn bad_bracket_on_place_for_longs_and_shorts() {
    let bad = |o: NewOrder, tp: i64, sl: i64| {
        let mut b = Broker::new();
        let r = reject(&mut b, bracket(o, c(tp), c(sl)));
        assert_eq!(b.orders().len(), 1, "no exits for a rejected bracket");
        let e = b.orders()[0];
        assert_eq!((e.role, e.oco_group), (Some(Role::Entry), Some(1)));
        r
    };
    let bb = Some(RejectReason::BadBracket);
    let buy = || limit(Side::Buy, 10, c(338));
    let sell = || limit(Side::Sell, 10, c(338));
    // Long: tp > entry > sl, strictly.
    assert_eq!(bad(buy(), 331, 350), bb, "inverted");
    assert_eq!(bad(buy(), 338, 331), bb, "tp at the entry");
    assert_eq!(bad(buy(), 337, 331), bb, "tp below the entry");
    assert_eq!(bad(buy(), 350, 338), bb, "sl at the entry");
    assert_eq!(bad(buy(), 350, 340), bb, "sl above the entry");
    // Short: tp < entry < sl.
    assert_eq!(bad(sell(), 350, 331), bb, "long-shaped on a short");
    assert_eq!(bad(sell(), 339, 350), bb);
    assert_eq!(bad(sell(), 320, 337), bb);
    // A market entry has no price: only tp against sl.
    let mkt = |s| order(s, OrderType::Market, 10);
    assert_eq!(bad(mkt(Side::Buy), 331, 331), bb);
    assert_eq!(bad(mkt(Side::Sell), 350, 331), bb);
    // A stop entry is checked at its stop; a stop-limit at its limit.
    assert_eq!(bad(stop(Side::Buy, 10, c(345)), 344, 331), bb);
    assert_eq!(
        bad(stop_limit(Side::Buy, 10, c(330), c(345)), 344, 331),
        bb,
        "the 3.30 stop is between the exits, the 3.45 limit is not"
    );

    // And the good versions are accepted.
    let mut b = Broker::new();
    place_bracket(&mut b, mkt(Side::Buy), c(331), c(330));
    place_bracket(&mut b, mkt(Side::Sell), c(330), c(331));
    place_bracket(&mut b, stop(Side::Sell, 10, c(300)), c(290), c(301));
    place_bracket(
        &mut b,
        stop_limit(Side::Buy, 10, c(345), c(330)),
        c(331),
        c(329),
    );
}

#[test]
fn bracket_validation_order_entry_first_then_legs_then_order() {
    let mut b = Broker::new();
    // The entry's own reason wins over a bad bracket.
    let o = bracket(limit(Side::Buy, 0, c(338)), c(300), c(400));
    assert_eq!(reject(&mut b, o), Some(RejectReason::BadQty));
    let off_grid = Price::from_micros(3_385_000);
    let o = bracket(limit(Side::Buy, 1, off_grid), c(300), c(400));
    assert_eq!(reject(&mut b, o), Some(RejectReason::SubPenny));
    // No leg at all.
    let o = NewOrder {
        bracket: Some(Bracket::default()),
        ..limit(Side::Buy, 1, c(338))
    };
    assert_eq!(reject(&mut b, o), Some(RejectReason::MissingPrice));
    // Leg values before their order: off-grid and out of order is sub_penny.
    let o = bracket(
        limit(Side::Buy, 1, c(338)),
        Price::from_micros(3_005_000),
        c(400),
    );
    assert_eq!(reject(&mut b, o), Some(RejectReason::SubPenny));
    let o = bracket(limit(Side::Buy, 1, c(338)), c(350), Price::ZERO);
    assert_eq!(reject(&mut b, o), Some(RejectReason::BadPrice));
    // The sub-dollar grid applies to legs too.
    let o = bracket(
        limit(Side::Buy, 1, c(50)),
        Price::from_micros(500_100),
        Price::from_micros(499_900),
    );
    let id = place(&mut b, o);
    assert_eq!(status(&b, &id), Status::Open);
    // Rejected brackets consumed one id each; the accepted one three.
    assert_eq!(place(&mut b, limit(Side::Buy, 1, c(100))), "o-9");
}

#[test]
fn modify_inside_a_bracket_must_keep_it_in_order() {
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    let before = b.state();
    let bb = Err(CommandError::Invalid(RejectReason::BadBracket));
    assert_eq!(b.modify(&tp, set_limit(c(330)), T0), bb, "tp under sl");
    assert_eq!(b.modify(&tp, set_limit(c(338)), T0), bb, "tp at the entry");
    assert_eq!(b.modify(&sl, set_stop(c(340)), T0), bb, "sl over the entry");
    assert_eq!(b.modify(&e, set_limit(c(351)), T0), bb, "entry over tp");
    assert_eq!(b.modify(&e, set_limit(c(330)), T0), bb, "entry under sl");
    assert_eq!(b.state(), before, "all refused, nothing changed");
    assert_eq!(
        CommandError::Invalid(RejectReason::BadBracket).code(),
        "bad_bracket"
    );
    // Grid checks still come first.
    assert_eq!(
        b.modify(&tp, set_limit(Price::from_micros(3_301_000)), T0),
        Err(CommandError::Invalid(RejectReason::SubPenny))
    );
    // Moving within the bracket is fine.
    b.modify(&e, set_limit(c(345)), T0).unwrap();
    b.modify(&tp, set_limit(c(346)), T0).unwrap();

    // Once the entry filled it no longer bounds the exits; the sibling still does.
    b.on_trade("SMPL", c(340), ANY, T0);
    assert_eq!(status(&b, &tp), Status::Open);
    b.modify(&tp, set_limit(c(335)), T0).unwrap();
    assert_eq!(b.modify(&sl, set_stop(c(335)), T0), bb);
    b.modify(&sl, set_stop(c(334)), T0).unwrap();
    // Unlinked by a cancel: the survivor is free.
    b.cancel(&sl, T0).unwrap();
    b.modify(&tp, set_limit(c(200)), T0).unwrap();

    // Short mirror, against a stop entry's stop.
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, stop(Side::Sell, 10, c(300)), c(280), c(310));
    assert_eq!(b.modify(&tp, set_limit(c(300)), T0), bb);
    assert_eq!(b.modify(&sl, set_stop(c(279)), T0), bb);
    assert_eq!(b.modify(&e, set_stop(c(311)), T0), bb);
    b.modify(&e, set_stop(c(305)), T0).unwrap();
    // An exit with its sibling cancelled is still bounded by the unfilled entry.
    b.cancel(&sl, T0).unwrap();
    assert_eq!(b.modify(&tp, set_limit(c(306)), T0), bb);
    b.modify(&tp, set_limit(c(304)), T0).unwrap();
}

#[test]
fn retention_never_drops_a_bracket_still_working() {
    let mut b = Broker::new();
    let (e, tp, sl) = place_bracket(&mut b, limit(Side::Buy, 1, c(100)), c(150), c(50));
    for _ in 0..(FINISHED_RETAINED + 10) {
        place(&mut b, order(Side::Buy, OrderType::Market, 0));
    }
    assert_eq!(b.orders().len(), 3 + FINISHED_RETAINED);
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Open, Status::Pending, Status::Pending]
    );
    // An exit outlives its aged-out entry: parentId may then name an order no longer listed.
    b.on_trade("SMPL", c(99), ANY, T0);
    for _ in 0..(FINISHED_RETAINED + 10) {
        place(&mut b, order(Side::Buy, OrderType::Market, 0));
    }
    assert!(b.order(&e).is_none());
    assert_eq!(
        (status(&b, &tp), status(&b, &sl)),
        (Status::Open, Status::Open)
    );
}

#[test]
fn reset_clears_brackets_and_groups_keep_counting() {
    let mut b = Broker::new();
    place_bracket(&mut b, limit(Side::Buy, 1, c(338)), c(350), c(331));
    b.reset();
    assert!(b.orders().is_empty());
    assert!(!b.on_trade("SMPL", c(300), ANY, T0).changed);
    let (e, ..) = place_bracket(&mut b, limit(Side::Buy, 1, c(338)), c(350), c(331));
    assert_eq!(e, "o-4");
    assert_eq!(
        b.order(&e).unwrap().oco_group,
        Some(2),
        "b-1 is never reused"
    );
}

#[test]
fn bracket_json_shape() {
    let mut b = Broker::new();
    let cmd: PlaceCommand = serde_json::from_value(json!({
        "type": "order.place", "clientOrderId": "c-1", "symbol": "SMPL", "side": "buy",
        "orderType": "limit", "qty": 1428, "limitPrice": 3.38,
        "bracket": {"takeProfit": 3.50, "stopLoss": 3.31}
    }))
    .unwrap();
    b.place(cmd.into_new_order(), T0, known);
    let v = serde_json::to_value(b.state()).unwrap();
    let pick = |o: &serde_json::Value| {
        let keys = [
            "id",
            "side",
            "orderType",
            "qty",
            "limitPrice",
            "stopPrice",
            "status",
            "clientOrderId",
            "parentId",
            "role",
            "ocoGroup",
        ];
        serde_json::Value::Array(keys.iter().map(|k| o[*k].clone()).collect())
    };
    let got: Vec<_> = v["orders"].as_array().unwrap().iter().map(pick).collect();
    assert_eq!(
        got,
        vec![
            json!([
                "o-1", "buy", "limit", 1428, 3.38, null, "open", "c-1", null, "entry", "b-1"
            ]),
            json!([
                "o-2",
                "sell",
                "limit",
                1428,
                3.5,
                null,
                "pending",
                null,
                "o-1",
                "take_profit",
                "b-1"
            ]),
            json!([
                "o-3",
                "sell",
                "stop",
                1428,
                null,
                3.31,
                "pending",
                null,
                "o-1",
                "stop_loss",
                "b-1"
            ]),
        ]
    );
    // A rejected bracket names its reason; `bracket: null` is a plain order.
    let cases = [
        (
            json!({"symbol":"SMPL","side":"sell","orderType":"market","qty":1,
                   "bracket": {"takeProfit": 3.50, "stopLoss": 3.31}}),
            json!("bad_bracket"),
            json!("entry"),
        ),
        (
            json!({"symbol":"SMPL","side":"sell","orderType":"market","qty":1,
                   "bracket": {}}),
            json!("missing_price"),
            json!("entry"),
        ),
        (
            json!({"symbol":"SMPL","side":"sell","orderType":"market","qty":1,"bracket": null}),
            json!(null),
            json!(null),
        ),
    ];
    for (cmd, reason, role) in cases {
        let cmd: PlaceCommand = serde_json::from_value(cmd).unwrap();
        let id = b.place(cmd.into_new_order(), T0, known);
        let v = serde_json::to_value(wire::OrderWire::from(b.order(&id).unwrap())).unwrap();
        assert_eq!((&v["rejectReason"], &v["role"]), (&reason, &role));
        assert_eq!(v["parentId"], json!(null));
    }
    // A non-numeric leg is a malformed command, not an order.
    let bad = json!({"symbol":"SMPL","side":"buy","orderType":"market","qty":1,
                     "bracket": {"takeProfit": "3.50", "stopLoss": 3.31}});
    assert!(serde_json::from_value::<PlaceCommand>(bad).is_err());
}

// --- fill history (docs/architecture/halts-luld-fills.md section 3) ------------------------

#[test]
fn fills_history_keeps_the_last_200_oldest_first_with_roles() {
    let mut b = Broker::new();
    for i in 0..(FILLS_RETAINED as i64 + 5) {
        place(&mut b, order(Side::Buy, OrderType::Market, 1));
        assert_eq!(b.on_trade("SMPL", c(300 + i), ANY, T0 + i).fills.len(), 1);
    }
    let fills: Vec<_> = b.fills().collect();
    assert_eq!(fills.len(), FILLS_RETAINED);
    // The five oldest went; the rest are oldest first.
    assert_eq!(fills[0].0.t, T0 + 5);
    assert_eq!(fills.last().unwrap().0.t, T0 + FILLS_RETAINED as i64 + 4);
    assert!(
        fills
            .windows(2)
            .all(|w| w[0].0.order_num < w[1].0.order_num)
    );
    assert!(fills.iter().all(|(_, r)| r.is_none()));
    // Finished orders are capped at 50, but their fills stay in the history.
    assert!(b.orders().len() <= FINISHED_RETAINED);
    let v = serde_json::to_value(b.state()).unwrap();
    assert_eq!(v["fills"].as_array().unwrap().len(), FILLS_RETAINED);
    assert_eq!(v["fills"][0]["orderId"], "o-6");
}

#[test]
fn fills_history_carries_the_bracket_role() {
    let mut b = Broker::new();
    let (e, tp, _sl) = place_bracket(&mut b, limit(Side::Buy, 100, c(338)), c(350), c(331));
    assert_eq!(b.on_trade("SMPL", c(337), ANY, T0 + 1).fills.len(), 1); // entry
    assert_eq!(b.on_trade("SMPL", c(351), ANY, T0 + 2).fills.len(), 1); // take-profit
    let v = serde_json::to_value(b.state()).unwrap();
    assert_eq!(
        v["fills"],
        json!([
            {"orderId": e, "symbol": "SMPL", "side": "buy", "qty": 100, "price": 3.38,
             "t": T0 + 1, "role": "entry",
             "audit": {"version":1,"priceMicros":"3380000","orderType":"limit",
                       "stopPriceMicros":null,"limitPriceMicros":"3380000","createdAt":T0,
                       "placedSeq":"1","fillSeq":"2"}},
            {"orderId": tp, "symbol": "SMPL", "side": "sell", "qty": 100, "price": 3.50,
             "t": T0 + 2, "role": "take_profit",
             "audit": {"version":1,"priceMicros":"3500000","orderType":"limit",
                       "stopPriceMicros":null,"limitPriceMicros":"3500000","createdAt":T0,
                       "placedSeq":"1","fillSeq":"3"}},
        ])
    );
}

#[test]
fn reset_clears_the_fill_history() {
    let mut b = Broker::new();
    place(&mut b, order(Side::Buy, OrderType::Market, 10));
    b.on_trade("SMPL", c(338), ANY, T0);
    assert_eq!(b.fills().count(), 1);
    b.reset();
    assert_eq!(b.fills().count(), 0);
    assert_eq!(serde_json::to_value(b.state()).unwrap()["fills"], json!([]));
}

#[test]
fn legacy_fill_and_unknown_placement_metadata_are_not_reconstructed() {
    let mut b = Broker::new();
    let id = b.place(stop(Side::Buy, 100, c(350)), 0, known);
    // Represents an order whose optional creation sequence was never recorded.
    b.working[0].placed_seq = None;
    let out = b.on_trade("SMPL", c(350), ANY, T0);
    let audit = out.fills[0].audit.as_ref().unwrap();
    assert_eq!(
        audit.created_at, None,
        "no-clock sentinel is not a placement observation"
    );
    assert_eq!(
        audit.placed_seq, None,
        "do not infer from order id or current sequence"
    );
    assert_eq!(audit.fill_seq, 2);
    assert_eq!(b.order(&id).unwrap().status, Status::Filled);

    // A historical fill with no snapshot remains so in both event and retained state output.
    let mut legacy = out.fills[0].clone();
    legacy.audit = None;
    let event = serde_json::to_value(wire::PaperFill::from(&legacy)).unwrap();
    assert!(event.get("audit").is_none());
    b.fills.clear();
    b.fills.push_back((legacy, None));
    let state = serde_json::to_value(b.state()).unwrap();
    assert!(state["fills"][0].get("audit").is_none());
    let restored: wire::FillWire = serde_json::from_value(state["fills"][0].clone()).unwrap();
    assert_eq!(restored.audit, None);
    assert_eq!(serde_json::to_value(restored).unwrap(), state["fills"][0]);
}

// --- realism (owner, 2026-12-26) -----------------------------------------------------------

fn cash(b: &Broker) -> f64 {
    dollars(b.available())
}

/// The audit's case: $3.56M of a $2-3 stock on a $100,000 account.
#[test]
fn an_order_bigger_than_the_cash_is_rejected() {
    let mut b = Broker::new();
    b.on_trade("SMPL", c(356), 100, T0);
    let id = place(&mut b, order(Side::Buy, OrderType::Market, 1_000_000));
    let o = b.order(&id).unwrap();
    assert_eq!(o.status, Status::Rejected);
    assert_eq!(o.reject_reason, Some(RejectReason::InsufficientBuyingPower));
    // Priced orders are judged at their own price; exactly all the cash is fine.
    let id = place(&mut b, limit(Side::Buy, 25_000, c(400)));
    assert_eq!(status(&b, &id), Status::Open);
    assert_eq!(cash(&b), 0.0);
    // It reserves the cash until it is cancelled.
    assert_eq!(
        reject(&mut b, limit(Side::Buy, 1, c(100))),
        Some(RejectReason::InsufficientBuyingPower)
    );
    b.cancel(&id, T0).unwrap();
    assert_eq!(cash(&b), 100_000.0);
}

#[test]
fn a_market_order_with_no_price_yet_stops_where_the_cash_runs_out() {
    let mut b = Broker::new();
    let id = place(&mut b, order(Side::Buy, OrderType::Market, 30_000));
    let out = b.on_trade("SMPL", c(400), ANY, T0);
    assert_eq!(out.fills[0].qty, 25_000);
    let o = b.order(&id).unwrap();
    assert_eq!(
        (o.status, o.filled_qty, o.reject_reason),
        (
            Status::Cancelled,
            25_000,
            Some(RejectReason::InsufficientBuyingPower)
        )
    );
    assert_eq!(out.finished[0].qty, 25_000);
    assert_eq!(dollars(b.cash()), 0.0);
}

#[test]
fn closing_never_needs_cash_and_shorts_use_it_like_longs() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 25_000, 400);
    assert_eq!(cash(&b), 0.0);
    fill_market(&mut b, Side::Sell, 25_000, 400);
    assert_eq!(cash(&b), 100_000.0);
    // Short sale proceeds are not spendable, and the short itself uses the cash.
    fill_market(&mut b, Side::Sell, 10_000, 400);
    assert_eq!(dollars(b.cash()), 140_000.0);
    assert_eq!(cash(&b), 60_000.0);
    assert_eq!(
        reject(&mut b, limit(Side::Sell, 20_000, c(400))),
        Some(RejectReason::InsufficientBuyingPower)
    );
    // Covering at any price goes through.
    fill_market(&mut b, Side::Buy, 10_000, 900);
    assert_eq!(cash(&b), 50_000.0);
}

#[test]
fn a_modify_past_the_cash_is_refused_and_one_that_costs_less_is_not() {
    let mut b = Broker::new();
    let id = place(&mut b, limit(Side::Buy, 20_000, c(400)));
    let qty = |q| Modify {
        qty: Some(q),
        ..Modify::default()
    };
    assert_eq!(
        b.modify(&id, qty(30_000), T0),
        Err(CommandError::Invalid(RejectReason::InsufficientBuyingPower))
    );
    b.modify(&id, qty(25_000), T0).unwrap();
    b.modify(&id, qty(10_000), T0).unwrap();
    assert_eq!(cash(&b), 60_000.0);
}

#[test]
fn a_market_order_pays_the_quoted_spread() {
    // $2.30 bid, $2.40 ask: the last print was in the middle.
    let mut b = Broker::new();
    b.set_spread("SMPL", Some(0.10 / 2.35));
    place(&mut b, order(Side::Buy, OrderType::Market, 1000));
    assert_eq!(b.on_trade("SMPL", c(235), ANY, T0).fills[0].price, c(240));
    place(&mut b, order(Side::Sell, OrderType::Market, 1000));
    assert_eq!(b.on_trade("SMPL", c(235), ANY, T0).fills[0].price, c(230));
    assert_eq!(dollars(b.realized()), -100.0, "the price never moved");
}

#[test]
fn without_a_quote_the_recent_prints_show_the_spread() {
    let mut b = Broker::new();
    b.on_trade("SMPL", c(240), 100, T0);
    b.on_trade("SMPL", c(230), 100, T0 + 1);
    place(&mut b, order(Side::Buy, OrderType::Market, 10));
    let out = b.on_trade("SMPL", c(230), 100, T0 + 2);
    assert_eq!(out.fills[0].price, c(240), "that print was at the bid");
    // Old prints say nothing about now.
    place(&mut b, order(Side::Buy, OrderType::Market, 10));
    let out = b.on_trade("SMPL", c(230), 100, T0 + 60_000);
    assert_eq!(out.fills[0].price, c(230));
}

#[test]
fn a_fill_is_never_better_than_the_print_and_never_at_zero() {
    let mut b = Broker::new();
    b.set_spread("SMPL", Some(0.9));
    let odd = Price::from_micros(100);
    place(&mut b, order(Side::Buy, OrderType::Market, 10));
    b.on_trade("SMPL", odd, ANY, T0);
    place(&mut b, order(Side::Sell, OrderType::Market, 10));
    let out = b.on_trade("SMPL", odd, ANY, T0);
    assert!(out.fills[0].price.is_positive() && out.fills[0].price <= odd);
    // A nonsense spread is no spread.
    for bad in [f64::NAN, -0.1, 1.0] {
        b.set_spread("SMPL", Some(bad));
        assert_eq!(b.tape["SMPL"].spread, None);
    }
}

#[test]
fn a_big_order_fills_over_the_prints_and_is_one_record() {
    let mut b = Broker::new();
    let id = place(&mut b, order(Side::Buy, OrderType::Market, 1000));
    let out = b.on_trade("SMPL", c(300), 300, T0);
    assert_eq!((out.fills[0].qty, out.finished.len()), (300, 0));
    let o = b.order(&id).unwrap();
    assert_eq!((o.status, o.filled_qty), (Status::Open, 300));
    assert_eq!(b.position("SMPL").unwrap().qty, 300);
    // Another stock's prints are not this one's shares.
    assert!(!b.on_trade("FXLO", c(300), ANY, T0).changed);
    let out = b.on_trade("SMPL", c(310), 5_000, T0 + 60_000);
    assert_eq!(out.fills[0].qty, 700);
    let whole = &out.finished[0];
    assert_eq!((whole.qty, whole.price), (1000, c(307)));
    assert_eq!(b.fills().count(), 1);
    assert_eq!(b.order(&id).unwrap().avg_fill_price, Some(c(307)));
    assert_eq!(dollars(b.cash()), 100_000.0 - 900.0 - 2170.0);
}

#[test]
fn two_orders_share_one_prints_shares() {
    let mut b = Broker::new();
    place(&mut b, order(Side::Buy, OrderType::Market, 80));
    place(&mut b, order(Side::Buy, OrderType::Market, 80));
    let got: Vec<i64> = b
        .on_trade("SMPL", c(300), 100, T0)
        .fills
        .iter()
        .map(|f| f.qty)
        .collect();
    assert_eq!(got, [80, 20]);
}

#[test]
fn a_hit_stop_keeps_selling_even_when_the_price_comes_back() {
    let mut b = Broker::new();
    fill_market(&mut b, Side::Buy, 1000, 300);
    let t = T0 + 3_600_000;
    let id = b.place(stop(Side::Sell, 1000, c(290)), t, known);
    b.on_trade("SMPL", c(290), 100, t);
    assert_eq!(status(&b, &id), Status::Triggered);
    let out = b.on_trade("SMPL", c(299), ANY, t + 60_000);
    assert_eq!((out.fills[0].qty, out.fills[0].price), (900, c(299)));
    assert!(b.position("SMPL").is_none());
}

/// However a bracket's fills are split, the exits close what the entry bought: never flat with an
/// exit working, never a position the other way.
#[test]
fn a_part_filled_bracket_is_protected_and_ends_flat() {
    let new = || {
        let mut b = Broker::new();
        let ids = place_bracket(
            &mut b,
            order(Side::Buy, OrderType::Market, 1000),
            c(350),
            c(290),
        );
        b.on_trade("SMPL", c(300), 400, T0);
        (b, ids)
    };
    // The stop is live for the 400 already bought, and hitting it ends the entry.
    let (mut b, (e, tp, sl)) = new();
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Open, Status::Open, Status::Open]
    );
    // This print also reaches the still-buying entry first: 50 more, then 50 of the stop.
    b.on_trade("SMPL", c(289), 100, T0 + 60_000);
    b.on_trade("SMPL", c(288), ANY, T0 + 120_000);
    assert!(b.position("SMPL").is_none(), "{:?}", b.positions);
    assert!(b.orders().iter().all(|o| !o.status.is_working()));

    // Cancelling the rest of the entry keeps the exits, for the 400.
    let (mut b, (e, tp, sl)) = new();
    b.cancel(&e, T0).unwrap();
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Cancelled, Status::Open, Status::Open]
    );
    assert_eq!(b.order(&sl).unwrap().qty, 400);
    // The target sells 150, then the stop protects the other 250.
    b.on_trade("SMPL", c(351), 150, T0 + 1);
    assert_eq!(b.order(&sl).unwrap().qty, 250);
    assert_eq!(status(&b, &tp), Status::Open);
    let out = b.on_trade("SMPL", c(280), ANY, T0 + 60_000);
    assert_eq!(out.fills[0].qty, 250);
    assert!(b.position("SMPL").is_none());
    assert_eq!(
        statuses(&b, [&e, &tp, &sl]),
        [Status::Cancelled, Status::Cancelled, Status::Filled]
    );
}

/// Random prints and sizes against random brackets: the invariants above, and the money adds up.
#[test]
fn random_brackets_never_flip_overspend_or_lose_money_to_rounding() {
    let mut x: u64 = 0x9e37_79b9;
    let mut rnd = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for round in 0..400 {
        let mut b = Broker::new();
        let long = rnd(2) == 0;
        let side = if long { Side::Buy } else { Side::Sell };
        b.set_spread("SMPL", (rnd(2) == 0).then(|| rnd(500) as f64 / 10_000.0));
        let qty = 1 + rnd(40_000) as i64;
        let (tp, sl) = if long { (320, 280) } else { (280, 320) };
        let (e, _, _) = place_bracket(&mut b, order(side, OrderType::Market, qty), c(tp), c(sl));
        let mut t = T0;
        for step in 0..300 {
            t += rnd(4_000) as i64;
            let out = b.on_trade("SMPL", c(270 + rnd(60) as i64), 1 + rnd(3_000), t);
            if step == 5 && rnd(3) == 0 {
                let _ = b.cancel(&e, t);
            }
            let held = b.position("SMPL").map_or(0, |p| p.qty);
            assert!(if long { held >= 0 } else { held <= 0 }, "round {round}");
            assert!(
                b.cash() >= 0,
                "round {round}: spent more than the account has"
            );
            assert!(out.fills.iter().all(|f| f.qty > 0));
        }
        let working = b.orders().iter().any(|o| o.status.is_working());
        let held = b.position("SMPL").is_some();
        assert!(!held && !working, "round {round}: {held} {working}");
        assert_eq!(b.cash() - STARTING_CASH_MICROS, b.realized());
    }
}

/// After a restart or a replay seek the broker has seen no print yet: the market's last price
/// costs the order, and never fills it.
#[test]
fn an_order_is_costed_before_the_first_print() {
    let mut b = Broker::new();
    b.set_last("SMPL", Price::from_cents(1_230));
    let market = |qty| NewOrder {
        symbol: "SMPL".into(),
        side: Side::Buy,
        order_type: OrderType::Market,
        qty,
        limit_price: None,
        stop_price: None,
        client_order_id: None,
        bracket: None,
    };
    assert_eq!(
        reject(&mut b, market(50_000)),
        Some(RejectReason::InsufficientBuyingPower)
    );
    let id = place(&mut b, market(1_000));
    assert_eq!(status(&b, &id), Status::Open);
    assert_eq!(b.fills().count(), 0);
}

/// A restart in the middle of a trade: the account read back from its file does exactly what the
/// one that never stopped does, down to the finished round trip.
#[test]
fn a_saved_account_carries_on_exactly() {
    let mut b = Broker::new();
    b.set_spread("SMPL", Some(0.004));
    b.on_trade("SMPL", Price::from_cents(1_000), ANY, T0);
    b.on_trade("FXLO", Price::from_cents(200), ANY, T0);
    let mut o = order(Side::Buy, OrderType::Market, 500);
    o.bracket = Some(Bracket {
        take_profit: Some(Price::from_cents(1_100)),
        stop_loss: Some(Price::from_cents(950)),
    });
    place(&mut b, o);
    // Part filled: an entry still working, and exits that cover what it bought.
    b.on_trade("SMPL", Price::from_cents(1_001), 200, T0 + 1_000);
    let text = serde_json::to_string(&b.to_save()).unwrap();
    let mut back: Broker = serde_json::from_str(&text).unwrap();
    assert_eq!(back.last_event(), Some(T0 + 1_000));
    assert!(!text.contains("FXLO"), "only stocks with something open");
    assert!(!back.set_starting_cash(200 * 1_000_000), "its own money");
    b.set_starting_cash(200 * 1_000_000);
    for (i, cents) in [1_002, 1_010, 1_101, 1_102].into_iter().enumerate() {
        let t = T0 + 2_000 + i as i64 * 1_000;
        let p = Price::from_cents(cents);
        assert_eq!(
            back.on_trade("SMPL", p, 400, t),
            b.on_trade("SMPL", p, 400, t)
        );
    }
    assert_eq!(
        serde_json::to_value(back.state()).unwrap(),
        serde_json::to_value(b.state()).unwrap()
    );
    assert!(b.positions().next().is_none(), "the target sold it all");
    assert!(b.realized() > 0);
}

/// Down 6 % on the day: nothing new opens, what is held can still be sold, and the next trading
/// day starts free.
#[test]
fn a_day_that_lost_its_limit_opens_nothing_more() {
    let mut b = Broker::new();
    b.set_starting_cash(1_000 * 1_000_000);
    b.set_daily_loss_limit(6.0);
    let buy = |b: &mut Broker, qty, t| b.place(order(Side::Buy, OrderType::Market, qty), t, known);
    b.on_trade("SMPL", c(1_000), ANY, T0);
    buy(&mut b, 50, T0);
    b.on_trade("SMPL", c(1_000), ANY, T0 + 1);
    // Down on paper is not a result yet.
    b.on_trade("SMPL", c(800), ANY, T0 + 2);
    assert!(!b.stopped_today());
    let out = b.place(order(Side::Sell, OrderType::Market, 40), T0 + 3, known);
    b.on_trade("SMPL", c(800), ANY, T0 + 4);
    assert_eq!(status(&b, &out), Status::Filled);
    assert_eq!(b.today(), (b.realized(), Some(60 * 1_000_000)));
    assert!(b.stopped_today());
    let no = buy(&mut b, 1, T0 + 5);
    assert_eq!(
        b.order(&no).unwrap().reject_reason,
        Some(RejectReason::DailyLossLimit)
    );
    let rest = b.place(order(Side::Sell, OrderType::Market, 10), T0 + 6, known);
    assert_eq!(status(&b, &rest), Status::Open, "closing is allowed");
    b.on_trade("SMPL", c(800), ANY, T0 + 7);
    // The next morning, by any print; the limit is 6 % of what is left.
    let next = T0 + 86_400_000;
    assert!(b.on_trade("FXLO", c(200), ANY, next).changed);
    assert!(!b.stopped_today());
    let yes = buy(&mut b, 1, next);
    assert_eq!(status(&b, &yes), Status::Open);
    b.set_daily_loss_limit(0.0);
    assert_eq!(b.today().1, None);
}

/// Buys `qty` SMPL at $10 with only the exits given, and fills it.
fn held_with(b: &mut Broker, qty: i64, take_profit: Option<Price>, stop_loss: Option<Price>) {
    b.on_trade("SMPL", c(1_000), ANY, T0);
    let req = NewOrder {
        bracket: Some(Bracket {
            take_profit,
            stop_loss,
        }),
        ..order(Side::Buy, OrderType::Market, qty)
    };
    b.place(req, T0, known);
    b.on_trade("SMPL", c(1_000), ANY, T0 + 1);
}

#[test]
fn a_stop_or_a_target_can_stand_alone() {
    for (tp, sl, at) in [(None, Some(c(950)), 940), (Some(c(1_100)), None, 1_110)] {
        let mut b = Broker::new();
        held_with(&mut b, 10, tp, sl);
        assert_eq!(b.position("SMPL").unwrap().qty, 10);
        assert_eq!(b.working.len(), 1);
        let out = b.on_trade("SMPL", c(at), ANY, T0 + 2);
        assert_eq!(out.trades.len(), 1);
        assert!(b.position("SMPL").is_none() && b.working.is_empty());
        // Ids go on after the two that were used.
        assert_eq!(
            b.place(order(Side::Buy, OrderType::Market, 1), T0 + 3, known),
            "o-3"
        );
    }
}

/// Sold by hand: the waiting exits must not open a short later.
#[test]
fn exits_never_outlive_or_exceed_the_position() {
    let mut b = Broker::new();
    held_with(&mut b, 10, Some(c(1_100)), Some(c(950)));
    b.place(order(Side::Sell, OrderType::Market, 4), T0 + 2, known);
    b.on_trade("SMPL", c(1_000), ANY, T0 + 3);
    // Six left: the stop sells those, not the ten it was placed for.
    let out = b.on_trade("SMPL", c(940), ANY, T0 + 4);
    assert_eq!(out.fills[0].qty, 6);
    assert!(b.position("SMPL").is_none() && b.working.is_empty());

    let mut b = Broker::new();
    held_with(&mut b, 10, Some(c(1_100)), Some(c(950)));
    b.place(order(Side::Sell, OrderType::Market, 10), T0 + 2, known);
    b.on_trade("SMPL", c(1_000), ANY, T0 + 3);
    assert!(b.working.is_empty(), "both exits went with the position");
    b.on_trade("SMPL", c(940), ANY, T0 + 4);
    assert!(b.position("SMPL").is_none());
}

#[test]
fn a_trade_costs_its_fee_once_and_never_more_than_the_cash() {
    let mut b = Broker::new();
    b.set_starting_cash(200 * 1_000_000);
    b.set_fee(2_000_000);
    held_with(&mut b, 10, None, Some(c(950)));
    assert_eq!(b.cash(), 98 * 1_000_000);
    let out = b.place(order(Side::Sell, OrderType::Market, 10), T0 + 2, known);
    let done = b.on_trade("SMPL", c(1_000), ANY, T0 + 3);
    assert_eq!(status(&b, &out), Status::Filled);
    assert_eq!(done.trades[0].result_micros(), -2_000_000);
    assert_eq!((b.cash(), b.realized()), (198 * 1_000_000, -2_000_000));
    // $198 buys 19 shares and the fee, not 19.8; 20 would need $202.
    let no = b.place(order(Side::Buy, OrderType::Market, 20), T0 + 4, known);
    assert_eq!(
        b.order(&no).unwrap().reject_reason,
        Some(RejectReason::InsufficientBuyingPower)
    );
    b.reset();
    assert_eq!(b.cash(), 200 * 1_000_000);
    held_with(&mut b, 1, None, Some(c(950)));
    assert_eq!(b.realized(), -2_000_000, "a reset keeps the fee");
}
