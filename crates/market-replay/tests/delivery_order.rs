//! Synthetic controls for replay delivery order versus execution time; no archive or network.
use chrono::NaiveDate;
use market_events::{MarketEvent, Price, Trade, UnixNanos};
use market_replay::{FeedItem, ReplayCore, VecSource};
use std::sync::Arc;

fn source(receive_stamps: bool) -> Arc<VecSource> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
    let t = market_events::session::et(day, 10, 0, 0, 0)
        .unwrap()
        .nanos();
    let print = |seq, event, receive| {
        let mut trade = Trade::new("CSBR", UnixNanos(event), Price::from_cents(1615), 100, seq);
        trade.receive_ts = receive_stamps.then_some(UnixNanos(receive));
        MarketEvent::Trade(trade)
    };
    // Physical arrival order includes an old execution and then a regressing receive stamp.
    Arc::new(VecSource {
        day,
        fixture: true,
        streams: vec![(
            "CSBR".into(),
            vec![
                print(1, t, t + 1_000_000_000),
                print(2, t - 60_000_000_000, t + 2_000_000_000),
                print(3, t - 30_000_000_000, t + 1_500_000_000),
            ],
        )],
    })
}

fn trades(items: &[FeedItem]) -> Vec<Trade> {
    items
        .iter()
        .filter_map(|i| match i {
            FeedItem::Event(MarketEvent::Trade(t)) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn delayed_print_uses_receive_delivery_and_never_rewinds_virtual_now() {
    let src = source(true);
    let t = src.streams[0].1[0].event_ts().nanos();
    let mut c = ReplayCore::new(src, 1_000_000_000).unwrap();
    let mut items = Vec::new();
    c.advance(UnixNanos(t + 1_500_000_000), 10, &mut items)
        .unwrap();
    assert_eq!(
        trades(&items)
            .iter()
            .map(|t| t.source_seq)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(c.next_delivery(), Some(UnixNanos(t + 2_000_000_000)));
    items.clear();
    c.advance(UnixNanos(t + 2_000_000_000), 10, &mut items)
        .unwrap();
    let late = trades(&items);
    assert_eq!(
        late.iter().map(|t| t.source_seq).collect::<Vec<_>>(),
        vec![2, 3]
    );
    assert_eq!(late[0].event_ts, UnixNanos(t - 60_000_000_000));
    assert_eq!(c.now(), UnixNanos(t + 2_000_000_000));
    // The event keeps its old execution timestamp; the engine mark is delivery-clock time.
    assert!(matches!(items.first(), Some(FeedItem::Advance(x)) if *x == c.now()));
}

#[test]
fn missing_receive_time_falls_back_to_running_max_event_time_with_step_reset_parity() {
    for receive in [false, true] {
        let src = source(receive);
        let mut stepped = ReplayCore::new(src.clone(), 1_000_000_000).unwrap();
        let mut a = Vec::new();
        let mut previous = stepped.now();
        for _ in 0..3 {
            assert!(stepped.step(&mut a).unwrap());
            assert!(stepped.now() >= previous);
            previous = stepped.now();
        }
        assert_eq!(
            trades(&a).iter().map(|t| t.source_seq).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        let mut batched = ReplayCore::new(src, 1_000_000_000).unwrap();
        let mut b = Vec::new();
        assert!(batched.advance(previous, 10, &mut b).unwrap());
        assert_eq!(trades(&a), trades(&b));
        batched.reset().unwrap();
        let mut rebuilt = Vec::new();
        while !batched.advance(previous, 1, &mut rebuilt).unwrap() {}
        assert_eq!(b, rebuilt);
        assert_eq!(batched.now(), previous);
    }
}
