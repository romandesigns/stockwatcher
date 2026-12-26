//! Matching order and event-time eligibility of the simulator, not a claim about real fills.
use market_events::Price;
use paper_broker::wire::{FillWire, PaperFill, PlaceCommand};
use paper_broker::{Broker, Modify, NewOrder, OrderType, Side, Status};
use serde_json::json;

const PLACED: i64 = 1_800_000_000_000;
const ANY: u64 = u64::MAX;

fn buy_stop(b: &mut Broker, now: i64) -> String {
    let cmd: PlaceCommand = serde_json::from_value(json!({
        "symbol":"CSBR", "side":"buy", "orderType":"stop", "qty":100,
        "stopPrice":16.15, "clientOrderId":"audit-control"
    }))
    .unwrap();
    b.place(cmd.into_new_order(), now, |s| s == "CSBR")
}

#[test]
fn threshold_and_precision_controls_do_not_reproduce_a_below_stop_buy() {
    // Fresh accounts prevent an earlier threshold crossing from contaminating each control.
    for micros in [16_060_000, 16_149_999, 16_150_000, 16_150_001, 16_173_456] {
        let mut b = Broker::new();
        let id = buy_stop(&mut b, PLACED);
        let before = b.state();
        assert!(
            b.on_trade("OTHER", Price::from_micros(micros), ANY, PLACED + 1)
                .fills
                .is_empty()
        );
        assert_eq!(b.state(), before);
        let out = b.on_trade("CSBR", Price::from_micros(micros), ANY, PLACED + 2);
        if micros < 16_150_000 {
            assert!(!out.changed);
            assert!(out.fills.is_empty());
            assert_eq!(b.state(), before);
            assert_eq!(b.order(&id).unwrap().status, Status::Open);
        } else {
            assert_eq!(out.fills.len(), 1);
            let f = &out.fills[0];
            assert_eq!((f.qty, f.price.micros(), f.t), (100, micros, PLACED + 2));
            assert_eq!(b.order(&id).unwrap().avg_fill_price, Some(f.price));
            let event = serde_json::to_value(PaperFill::from(f)).unwrap();
            let state = serde_json::to_value(b.state()).unwrap();
            assert_eq!(event["audit"], state["fills"][0]["audit"]);
            assert_eq!(event["audit"]["priceMicros"], micros.to_string());
            assert_eq!(event["audit"]["stopPriceMicros"], "16150000");
            assert_eq!(event["audit"]["placedSeq"], "1");
            assert_eq!(event["audit"]["fillSeq"], "2");
            assert_eq!(event["orderId"], id);
            assert_eq!(event["broker"], "simulator");
            assert_eq!(state["positions"][0]["qty"], 100);
            assert_eq!(
                b.cash(),
                paper_broker::STARTING_CASH_MICROS - 100 * micros as i128
            );
            // Stop orders filled already cannot fill again on a subsequent lower print.
            assert!(
                !b.on_trade("CSBR", Price::from_cents(1606), ANY, PLACED + 3)
                    .changed
            );
        }
    }
}

#[test]
fn processing_before_placement_is_distinct_from_an_old_timestamp_delivered_after_it() {
    // Broker call order is the matching boundary. Even a future-dated print processed before
    // placement is not remembered as a trigger for a later order.
    let mut b = Broker::new();
    assert!(
        !b.on_trade("CSBR", Price::from_cents(1700), ANY, PLACED + 60_000)
            .changed
    );
    let id = buy_stop(&mut b, PLACED);
    assert!(
        b.on_trade("CSBR", Price::from_cents(1606), ANY, PLACED + 1)
            .fills
            .is_empty()
    );
    assert_eq!(b.order(&id).unwrap().status, Status::Open);

    // A print executed before the order existed cannot fill it, however late it is delivered
    // (it used to; changed 2026-12-25). The order keeps working for the next print.
    let mut b = Broker::new();
    let id = buy_stop(&mut b, PLACED);
    let late = b.on_trade("CSBR", Price::from_cents(1615), ANY, PLACED - 1);
    assert!(!late.changed && late.fills.is_empty());
    assert_eq!(b.order(&id).unwrap().status, Status::Open);

    // An equal or newer event time qualifies.
    for t in [PLACED, PLACED + 1] {
        let mut b = Broker::new();
        let id = buy_stop(&mut b, PLACED);
        let out = b.on_trade("CSBR", Price::from_cents(1615), ANY, t);
        assert_eq!(out.fills.len(), 1);
        assert_eq!(out.fills[0].t, t);
        assert_eq!(b.order(&id).unwrap().updated_at, t);
        let audit = out.fills[0].audit.as_ref().unwrap();
        assert_eq!(audit.created_at, Some(PLACED));
        assert!(audit.placed_seq.unwrap() < audit.fill_seq);
    }
}

#[test]
fn stop_limit_and_sell_stop_are_distinct_controls() {
    let mut b = Broker::new();
    let cmd: PlaceCommand = serde_json::from_value(json!({
        "symbol":"CSBR", "side":"buy", "orderType":"stop_limit", "qty":100,
        "stopPrice":16.15, "limitPrice":16.20
    }))
    .unwrap();
    let id = b.place(cmd.into_new_order(), PLACED, |_| true);
    let trigger = b.on_trade("CSBR", Price::from_cents(1615), ANY, PLACED + 1);
    assert!(trigger.changed && trigger.fills.is_empty());
    assert_eq!(b.order(&id).unwrap().status, Status::Triggered);
    // A later lower trade can fill a triggered stop-limit: at the estimated ask (the highest of the
    // last prints), inside its limit of 16.20.
    let fill = b.on_trade("CSBR", Price::from_cents(1606), ANY, PLACED + 2);
    assert_eq!(fill.fills[0].price, Price::from_cents(1615));
    assert_eq!(fill.fills[0].audit.as_ref().unwrap().fill_seq, 3);

    let cmd: PlaceCommand = serde_json::from_value(json!({
        "symbol":"CSBR", "side":"sell", "orderType":"stop", "qty":100, "stopPrice":16.15
    }))
    .unwrap();
    b.place(cmd.into_new_order(), PLACED, |_| true);
    assert!(
        b.on_trade("CSBR", Price::from_cents(1616), ANY, PLACED)
            .fills
            .is_empty()
    );
    let out = b.on_trade("CSBR", Price::from_cents(1596), ANY, PLACED);
    assert_eq!(
        (out.fills[0].side, out.fills[0].price),
        (Side::Sell, Price::from_cents(1596))
    );
    assert!(b.position("CSBR").is_none());
}

#[test]
fn effective_order_snapshot_survives_modification_eviction_and_rewinds() {
    let mut b = Broker::new();
    let id = buy_stop(&mut b, PLACED);
    b.modify(
        &id,
        Modify {
            stop_price: Some(Price::from_cents(1600)),
            ..Modify::default()
        },
        PLACED + 1,
    )
    .unwrap();
    let out = b.on_trade("CSBR", Price::from_micros(16_060_123), ANY, PLACED + 1);
    let expected = b.state().fills[0].clone();
    assert_eq!(
        expected
            .audit
            .as_ref()
            .unwrap()
            .stop_price_micros
            .as_deref(),
        Some("16000000")
    );
    assert_eq!(
        expected.audit.as_ref().unwrap().price_micros.as_deref(),
        Some("16060123")
    );
    assert_eq!(expected.audit.as_ref().unwrap().created_at, Some(PLACED));
    assert_eq!(
        (
            out.fills[0].audit.as_ref().unwrap().placed_seq,
            out.fills[0].audit.as_ref().unwrap().fill_seq
        ),
        (Some(1), 3)
    );
    // Finish enough subsequent orders to evict the original; no history lookup is required.
    for _ in 0..paper_broker::FINISHED_RETAINED {
        let next = b.place(
            NewOrder {
                symbol: "CSBR".into(),
                client_order_id: None,
                side: Side::Buy,
                order_type: OrderType::Market,
                qty: 1,
                limit_price: None,
                stop_price: None,
                bracket: None,
            },
            PLACED,
            |_| true,
        );
        b.cancel(&next, PLACED).unwrap();
    }
    assert!(b.order(&id).is_none());
    assert_eq!(b.state().fills, vec![expected]);
    let before_reset = b.seq();
    b.reset();
    assert!(b.state().fills.is_empty());
    let next = buy_stop(&mut b, PLACED - 86_400_000);
    assert_ne!(next, id);
    assert!(b.order(&next).unwrap().placed_seq.unwrap() > before_reset);
}

#[test]
fn sub_penny_fill_wire_restores_exact_snapshot_after_order_history_eviction() {
    let mut b = Broker::new();
    let cmd: PlaceCommand = serde_json::from_value(json!({
        "symbol":"CSBR", "side":"buy", "orderType":"stop", "qty":100,
        "stopPrice":0.1234
    }))
    .unwrap();
    let id = b.place(cmd.into_new_order(), PLACED, |_| true);
    let out = b.on_trade("CSBR", Price::from_micros(123_456), ANY, PLACED + 1);
    assert_eq!(out.fills[0].price.micros(), 123_456);
    let event = serde_json::to_value(PaperFill::from(&out.fills[0])).unwrap();
    for _ in 0..paper_broker::FINISHED_RETAINED {
        let next = buy_stop(&mut b, PLACED);
        b.cancel(&next, PLACED).unwrap();
    }
    assert!(b.order(&id).is_none());
    let bytes = serde_json::to_vec(&b.state().fills).unwrap();
    let restored: Vec<FillWire> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored, b.state().fills);
    let restored_json = serde_json::to_value(&restored[0]).unwrap();
    assert_eq!(restored_json["audit"], event["audit"]);
    assert_eq!(restored_json["audit"]["priceMicros"], "123456");
    assert_eq!(restored_json["audit"]["stopPriceMicros"], "123400");
}

#[test]
fn legacy_null_partial_and_future_fill_metadata_decode_without_inventing_values() {
    let legacy = json!({
        "orderId":"external-or-old-id", "symbol":"CSBR", "side":"buy", "qty":100,
        "price":0.123456, "t":PLACED, "role":null
    });
    for audit in [
        None,
        Some(json!(null)),
        Some(json!({})),
        Some(json!({"version":1,"priceMicros":"123456"})),
        Some(json!({"version":2,"priceMicros":"123456"})),
    ] {
        let mut raw = legacy.clone();
        if let Some(a) = audit {
            raw["audit"] = a;
        }
        let restored: FillWire = serde_json::from_value(raw.clone()).unwrap();
        if raw.get("audit").is_none_or(|a| a.is_null()) {
            assert!(restored.audit.is_none());
            assert!(
                serde_json::to_value(&restored)
                    .unwrap()
                    .get("audit")
                    .is_none()
            );
        } else {
            let a = restored.audit.as_ref().unwrap();
            assert_eq!(a.placed_seq, None);
            assert_eq!(a.fill_seq, None);
            assert_eq!(a.created_at, None);
            assert_eq!(a.order_type, None);
            assert_eq!(a.stop_price_micros, None);
            assert_eq!(a.limit_price_micros, None);
        }
        let roundtrip: FillWire =
            serde_json::from_slice(&serde_json::to_vec(&restored).unwrap()).unwrap();
        assert_eq!(roundtrip, restored);
        assert_eq!(restored.price, 0.123456);
    }
}
