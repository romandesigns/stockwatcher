use super::*;

const S: i64 = 1_000_000_000;

fn listed(b: &Board, now: i64) -> (Vec<String>, Vec<(String, String)>) {
    let v = b.snapshot(now);
    let s = |v: &Value| v.as_str().unwrap().to_owned();
    (
        v["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| s(&w["symbol"]))
            .collect(),
        v["trades"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (s(&t["symbol"]), s(&t["state"])))
            .collect(),
    )
}

#[test]
fn the_frame_starts_with_its_type() {
    let f = Board::default().frame(S);
    assert!(f.starts_with(r#"{"type":"opportunities.snapshot","#), "{f}");
    let v: Value = serde_json::from_str(&f).unwrap();
    assert_eq!(v["now"], 1_000);
    assert_eq!(v["study"]["trades"], dip::STUDY.trades);
}

#[test]
fn a_stock_is_listed_once_it_can_be_traded_and_bought_on_the_dip() {
    let mut b = Board::default();
    b.alert("AAA", 0, 2.0, Some(1.8));
    b.print("AAA", 2.2, S);
    assert!(listed(&b, S).0.is_empty(), "no quote yet, so not listed");
    b.priced("AAA", 0, Some(40));
    let v = b.snapshot(S);
    assert_eq!(v["waiting"][0]["buy"], 2.0);
    assert_eq!(v["waiting"][0]["awayPct"], 10.0);
    assert_eq!(v["waiting"][0]["upPct"], 22.2);

    b.print("AAA", 1.99, 10 * S);
    assert_eq!(
        listed(&b, 10 * S),
        (vec![], vec![("AAA".into(), "entry".into())])
    );
    assert_eq!(b.entries.len(), 1);
    // The tested trade: bought 5 s after the touch, +10 % reached, the spread paid.
    b.print("AAA", 2.0, 16 * S);
    b.print("AAA", 2.1, 140 * S);
    assert_eq!(listed(&b, 140 * S).1[0].1, "running", "too late to join");
    b.print("AAA", 2.3, 200 * S);
    let v = b.snapshot(200 * S);
    assert_eq!(v["trades"][0]["state"], "done");
    assert_eq!(v["trades"][0]["netPct"], 9.6);
    assert_eq!(v["today"], json!({"trades": 1, "wins": 1, "netPct": 9.6}));
    assert!(!b.active(), "nothing left to watch");
}

#[test]
fn a_dip_before_the_quote_arrives_is_kept_and_a_costly_stock_never_listed() {
    let mut b = Board::default();
    b.alert("AAA", 0, 2.0, Some(1.8));
    b.alert("BBB", 0, 2.0, Some(1.8));
    b.print("AAA", 1.89, S);
    b.print("AAA", 1.95, 2 * S);
    b.print("BBB", 1.89, S);
    b.priced("AAA", 0, Some(40));
    b.priced("BBB", 0, None);
    assert_eq!(
        b.entries,
        [Entry {
            symbol: "AAA".into(),
            at_ns: S,
            price: 1.89
        }]
    );
    assert!(b.waits.is_empty());
    // A later alert whose quote failed leaves a stock that already had a yes on the list.
    b.alert("CCC", 0, 2.0, Some(1.8));
    b.priced("CCC", 0, Some(40));
    b.alert("CCC", 9 * S, 2.1, Some(1.9));
    b.priced("CCC", 9 * S, None);
    assert_eq!(listed(&b, 9 * S).0, ["CCC"]);
}

#[test]
fn time_alone_ends_a_wait_and_a_trade() {
    let mut b = Board::default();
    b.alert("AAA", 0, 2.0, Some(1.8));
    b.priced("AAA", 0, Some(100));
    b.alert("BBB", 0, 2.0, Some(1.8));
    b.priced("BBB", 0, Some(100));
    b.print("BBB", 1.89, S);
    b.print("BBB", 1.89, 7 * S);
    b.tick(7 * S + 1801 * S);
    assert_eq!(b.snapshot(0)["trades"][0]["netPct"], -1.0, "the spread");
    assert_eq!(b.snapshot(0)["trades"][0]["how"], "time");
    b.tick(dip::LIFE_NS + 1);
    assert!(listed(&b, 0).0.is_empty() && !b.active());
}

#[test]
fn a_seek_clears_the_list_and_drops_answers_from_before_it() {
    let d = Desk::default();
    d.at_era(0, |b| b.alert("AAA", 0, 2.0, Some(1.8)));
    assert!(d.active.load(Ordering::Relaxed));
    d.clear();
    d.at_era(0, |b| b.alert("AAA", 0, 2.0, Some(1.8)));
    assert!(d.board().waits.is_empty() && !d.active.load(Ordering::Relaxed));
}

/// Alpaca's quotes endpoint, enough of it: WIDE costs 5 %, any other stock 1 cent on $2.
async fn quotes() -> QuoteSource {
    use axum::extract::{Path, Query};
    let app = axum::Router::new().route(
        "/v2/stocks/{sym}/quotes",
        axum::routing::get(
            |Path(sym): Path<String>,
             Query(q): Query<std::collections::HashMap<String, String>>| async move {
                let ask = if sym == "WIDE" { 2.1 } else { 2.01 };
                axum::Json(json!({"quotes": [{"t": q["end"], "bp": 2.0, "ap": ask}]}))
            },
        ),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    QuoteSource::for_test(format!("http://{addr}"))
}

/// The whole path on a real market: notices in as a detector offers them, prints in as the feed
/// sends them, and out come the frames a client gets and the line the nightly scorecard reads.
#[tokio::test]
async fn an_alert_becomes_a_listed_stock_and_its_dip_a_recorded_entry() {
    use market_events::{MarketEvent, Price, Trade, UnixNanos};
    use market_providers::{ClockMode, FeedItem};
    let dir = tempfile::tempdir().unwrap();
    let ledger = Ledger::start(dir.path());
    // Thursday 2026-11-19, 10:00 ET.
    let t0 = 1_795_100_400 * S;
    let market = Market::idle(ClockMode::Live, "test", None);
    spawn(&market, quotes().await, Some(ledger));
    let _sub = market.opportunities_subscribe();
    let mut rx = market.subscribe();
    let print = |s: &str, at: i64, cents: i64, size: u64| {
        market.bench_set_clock(UnixNanos(at));
        let t = Trade::new(s, UnixNanos(at), Price::from_cents(cents), size, 1);
        market.apply(FeedItem::Event(MarketEvent::Trade(t)));
    };
    for s in ["GOOD", "WIDE", "THIN"] {
        let size = if s == "THIN" { 100 } else { 100_000 };
        print(s, t0 - 60 * S, 180, size);
        print(s, t0, 200, size);
    }
    let notices = ["GOOD", "WIDE", "THIN"].map(|s| {
        let mut n = Notice::test(crate::rocket::NoticeKind::New, s);
        (n.at_ns, n.price) = (t0, 2.0);
        n
    });
    market.test_offer_notices(notices.to_vec());
    let mut next = async |want: &str| {
        let wait = async {
            loop {
                let o = rx.recv().await.unwrap();
                if let crate::market::OutKind::Opportunities(f) = &o.kind {
                    let v: Value = serde_json::from_str(f).unwrap();
                    if v[want].as_array().is_some_and(|a| !a.is_empty()) {
                        return v;
                    }
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .unwrap_or_else(|_| panic!("no {want}"))
    };
    let v = next("waiting").await;
    assert_eq!(v["waiting"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["waiting"][0]["symbol"], "GOOD");
    assert_eq!(v["waiting"][0]["buy"], 1.9);
    assert_eq!(v["waiting"][0]["spreadBp"], 50);
    let check = async |s| market.trade_check(s).await["tradable"].clone();
    assert_eq!(check("THIN").await, "unknown", "no quote source of its own");
    print("GOOD", t0 + 20 * S, 189, 500);
    let v = next("trades").await;
    assert_eq!(v["trades"][0]["state"], "entry");
    assert_eq!(v["trades"][0]["stop"], 1.8);
    let file = dir
        .path()
        .join(crate::oplog::NOTICES_DIR)
        .join("2026-11-19.jsonl");
    let line = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match std::fs::read_to_string(&file) {
                Ok(s) if s.lines().count() == 2 => return s,
                _ => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    })
    .await
    .expect("two ledger lines");
    let ev = market_providers::import::scorecard::events("", &line);
    assert_eq!(ev.len(), 1);
    assert_eq!(
        (ev[0].kind.as_str(), ev[0].spread_bp),
        ("dip-1", Some(50.0))
    );
    assert_eq!(ev[0].at_ns, t0 + 20 * S);
    // It told nobody, so the notification log does not list it.
    let (items, _) = crate::notices::group(&line);
    assert!(items.is_empty());
}
