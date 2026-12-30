use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use paper_broker::Side;
use paper_broker::trades::RoundTrip;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::AppState;

struct App {
    state: AppState,
    dir: tempfile::TempDir,
}

impl App {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(Some("token".into()));
        state.set_trade_review(TradeReview::open(dir.path(), state.settings().clone()).unwrap());
        Self { state, dir }
    }
    async fn call(&self, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let router = crate::router(self.state.clone(), self.dir.path(), self.dir.path());
        let req = Request::builder()
            .method(method)
            .uri(format!("/api/review{uri}"))
            .header(header::AUTHORIZATION, "Bearer token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = router.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn post(&self, uri: &str, body: Value) -> Value {
        let (status, v) = self.call("POST", uri, body).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {v}");
        v
    }
    async fn view(&self, acct: &str) -> Value {
        let (status, v) = self.call("GET", &format!("?acct={acct}"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }
}

#[tokio::test]
async fn a_report_is_previewed_added_once_reviewed_undone_and_kept() {
    let app = App::new();
    let text = import::REPORT;
    let seen = app.post("/import", json!({ "text": text })).await;
    assert_eq!(
        (&seen["buys"], &seen["sells"], &seen["times"]),
        (&json!(2), &json!(3), &json!(false))
    );
    assert_eq!(
        (&seen["from"], &seen["to"]),
        (&json!("2026-12-08"), &json!("2026-12-11"))
    );
    assert_eq!(
        app.view("real").await["trades"],
        json!([]),
        "a preview adds nothing"
    );

    let first = app
        .post("/import", json!({ "text": text, "save": true }))
        .await;
    assert_eq!(first["added"], 5);
    let again = app
        .post("/import", json!({ "text": text, "save": true }))
        .await;
    assert_eq!((&again["added"], &again["undo"]), (&json!(0), &Value::Null));

    let v = app.view("real").await;
    let t = &v["trades"][0];
    assert_eq!(
        (&t["id"], &t["time"], &v["todo"], &v["orphans"]),
        (
            &json!("ABCD_2026-12-11_0"),
            &Value::Null,
            &json!(1),
            &json!(1)
        )
    );
    assert_eq!(v["open"][0]["symbol"], "EFGH");
    assert_eq!(v["rules"].as_array().unwrap().len(), 5);

    // The review: bounds are kept, the risk multiple follows the stop, the rule is scored.
    let review = json!({ "setup": " Pullback ", "stop": 2.1, "target": -1, "checks": { "c1": true, "c2": false },
        "habits": ["Chased", ""], "lesson": "x".repeat(900), "done": true });
    app.post(
        "/trade",
        json!({ "acct": "real", "id": "ABCD_2026-12-11_0", "review": review }),
    )
    .await;
    app.post("/rule", json!({ "text": "Volume is rising" }))
        .await;
    app.post("/rule", json!({ "id": "c3", "on": false })).await;

    // A restart, from the file alone.
    let app = App {
        state: {
            let s = AppState::new(Some("token".into()));
            s.set_trade_review(TradeReview::open(app.dir.path(), s.settings().clone()).unwrap());
            s
        },
        dir: app.dir,
    };
    let v = app.view("real").await;
    let r = &v["trades"][0]["review"];
    assert_eq!(
        (&r["setup"], &r["target"], &r["habits"]),
        (&json!("Pullback"), &Value::Null, &json!(["Chased"]))
    );
    assert_eq!(r["lesson"].as_str().unwrap().len(), MAX_TEXT);
    assert!((v["trades"][0]["risk"].as_f64().unwrap() - 1.5).abs() < 1e-9);
    assert_eq!(
        (
            &v["todo"],
            &v["groups"][0]["name"],
            &v["groups"][0]["rows"][0]["few"]
        ),
        (&json!(0), &json!("How you handled it"), &json!(true))
    );
    assert_eq!(
        (
            &v["rules"][0]["yes"]["trades"],
            &v["rules"][1]["no"]["trades"],
            &v["rules"][2]["on"]
        ),
        (&json!(1), &json!(1), &json!(false))
    );
    assert_eq!(
        (&v["rules"][5]["id"], &v["rules"][5]["text"]),
        (&json!("c6"), &json!("Volume is rising"))
    );

    // Undo takes back the latest import only, once, and the review waits for its trade.
    let more = "Date,Symbol,Side,Qty,Price\n2026-12-14,ZZZ,buy,1,1\n2026-12-14,ZZZ,sell,1,2\n";
    let ticket = app
        .post("/import", json!({ "text": more, "save": true }))
        .await["undo"]
        .clone();
    assert_eq!(
        app.view("real").await["trades"].as_array().unwrap().len(),
        2
    );
    app.post("/undo", json!({ "ticket": ticket })).await;
    assert_eq!(
        app.view("real").await["trades"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        app.call("POST", "/undo", json!({ "ticket": ticket }))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn practice_trades_come_from_the_simulator_and_changes_reach_every_device() {
    let app = App::new();
    // 2026-12-03 09:41:35 and 09:45 ET; a short sold at 3 and bought back at 2.
    let (open, close) = (1_796_308_895_000, 1_796_309_100_000);
    let trip = |side, entry: i64, exit: i64| RoundTrip {
        symbol: "BIAF".into(),
        side,
        qty: 10,
        opened_at: open,
        closed_at: close,
        entry_micros: entry * 10_000_000,
        exit_micros: exit * 10_000_000,
        fee_micros: 0,
    };
    // The test server has one market, in the replay slot.
    app.state
        .market_for(Some(Source::Replay))
        .trades()
        .record(vec![trip(Side::Buy, 3, 2), trip(Side::Sell, 3, 2)]);
    let mut news = app.state.settings().subscribe();
    app.post(
        "/trade",
        json!({ "acct": "practice", "id": "r2", "review": { "stop": 4.0 } }),
    )
    .await;
    let frame: Value = serde_json::from_str(&news.recv().await.unwrap()).unwrap();
    assert_eq!(
        (&frame["ns"], &frame["value"]["rev"]),
        (&json!(NS), &json!(1))
    );

    let v = app.view("practice").await;
    let t = &v["trades"][0];
    assert_eq!(
        (&t["id"], &t["side"], &t["result"], &t["time"], &t["day"]),
        (
            &json!("r2"),
            &json!("sell"),
            &json!(10.0),
            &json!("09:41:35"),
            &json!("2026-12-03")
        )
    );
    assert_eq!(t["risk"], 1.0, "a short's stop is above its entry");
    assert_eq!(
        (&v["stats"]["total"], &v["trades"][1]["running"]),
        (&json!(0.0), &json!(-10.0))
    );
    assert_eq!(app.view("real").await["trades"], json!([]));
}

#[tokio::test]
async fn an_alert_counts_only_when_it_was_sent_and_a_day_without_a_log_says_nothing() {
    let app = App::new();
    let ledger = tempfile::tempdir().unwrap();
    let line = |at: i64, symbol: &str, decision: &str, price: f64| {
        json!({ "kind": "decision", "decided_at": at, "notice": "runners.burst", "symbol": symbol, "price": price, "decision": decision }).to_string()
    };
    // Held first, then sent at 9:40:00 and again later; 2026-12-03.
    let nine_forty = 1_796_308_800_000;
    let lines = [
        line(nine_forty - 60_000, "AAA", "held", 0.5),
        "torn {".into(),
        line(nine_forty + 5_000, "AAA", "sent", 0.71),
        line(nine_forty, "AAA", "sent", 0.6505),
        line(nine_forty + 600_000, "LATE", "sent", 2.0),
    ];
    std::fs::write(ledger.path().join("2026-12-03.jsonl"), lines.join("\n")).unwrap();
    app.state.set_notices_dir(ledger.path().to_path_buf());
    let mut text = "Date,Time,Symbol,Side,Qty,Price\n".to_string();
    for (day, s) in [
        ("2026-12-03", "AAA"),
        ("2026-12-03", "LATE"),
        ("2026-12-03", "NONE"),
        ("2026-12-04", "AAA"),
    ] {
        text += &format!("{day},9:41,{s},buy,1,1\n{day},9:45,{s},sell,1,2\n");
    }
    app.post("/import", json!({ "text": text, "save": true }))
        .await;
    let v = app.view("real").await;
    let by = |id: &str| {
        v["trades"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()["alert"]
            .clone()
    };
    assert_eq!(
        by("AAA_2026-12-03_0"),
        json!({ "time": "09:40:00", "price": 0.6505, "kind": "Buying burst", "when": "before" })
    );
    assert_eq!(by("LATE_2026-12-03_0")["when"], "after");
    assert_eq!(
        (by("NONE_2026-12-03_0"), by("AAA_2026-12-04_0")),
        (Value::Null, Value::Null)
    );
    let g = v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "StockWatcher alert")
        .unwrap();
    let rows: Vec<_> = g["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["trades"].as_u64().unwrap()))
        .collect();
    // The fourth trade's day has no log: it is in no row.
    assert_eq!(
        rows,
        [
            ("Rang before you bought", 1),
            ("Rang after you bought", 1),
            ("Didn't ring", 1)
        ]
    );
}

#[tokio::test]
async fn nobody_without_the_token_and_a_broken_file_is_kept_aside() {
    let app = App::new();
    let router = crate::router(app.state.clone(), app.dir.path(), app.dir.path());
    let res = router
        .oneshot(
            Request::get("/api/review?acct=real")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    std::fs::write(app.dir.path().join(FILE), "{ torn").unwrap();
    TradeReview::open(app.dir.path(), Settings::in_memory()).unwrap();
    let aside = std::fs::read_dir(app.dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| e.file_name().to_string_lossy().contains("corrupt-"));
    assert!(aside);
}
