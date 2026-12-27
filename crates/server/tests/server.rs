use std::path::Path;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use stockwatcher_server::{AppState, router};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

const TOKEN: &str = "test-token-0123456789abcdef0123456789";
const INDEX: &str = "<!doctype html><title>stockwatcher test shell</title>";

/// static/{index.html, assets/app.js} plus a secret file OUTSIDE static/.
fn site() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("static/assets")).unwrap();
    std::fs::write(root.join("static/index.html"), INDEX).unwrap();
    std::fs::write(root.join("static/assets/app.js"), "console.log(1)").unwrap();
    std::fs::write(root.join("secret.txt"), "TOP-SECRET").unwrap();
    std::fs::create_dir_all(root.join("data/updates/desktop")).unwrap();
    std::fs::write(
        root.join("data/updates/desktop/latest.json"),
        r#"{"version":"0.1.7"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("data/updates/desktop/stockwatcher_0.1.7_x64-setup.exe"),
        "MZ",
    )
    .unwrap();
    std::fs::write(
        root.join("data/updates/desktop/stockwatcher_0.1.7_x64_en-US.msi"),
        "MSI",
    )
    .unwrap();
    std::fs::write(
        root.join("data/updates/desktop/stockwatcher_0.1.7_x64-setup.exe.sig"),
        "SIG",
    )
    .unwrap();
    std::fs::write(root.join("data/db-secret.txt"), "DATA-SECRET").unwrap();
    dir
}

fn app(root: &Path, token: Option<&str>) -> axum::Router {
    router(
        AppState::new(token.map(str::to_owned)),
        &root.join("static"),
        &root.join("data"),
    )
}

async fn get(
    app: axum::Router,
    uri: &str,
    bearer: Option<&str>,
) -> (StatusCode, String, Option<String>) {
    let mut req = Request::get(uri);
    if let Some(t) = bearer {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let res = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let cache = res
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_owned());
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned(), cache)
}

#[tokio::test]
async fn health_is_public_and_reports_build() {
    let dir = site();
    let (status, body, cache) = get(app(dir.path(), Some(TOKEN)), "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["status"], "ok");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert!(v["commit"].is_string());
    // The input-driven v2 detectors' readiness (`crate::readiness`): none on this test server.
    assert_eq!(v["detectors"], json!({}));
    assert_eq!(cache.as_deref(), Some("no-cache"));
}

#[tokio::test]
async fn auth_off_allows_api() {
    let dir = site();
    let (status, body, _) = get(app(dir.path(), None), "/api/version", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("\"version\""));
}

#[tokio::test]
async fn auth_on_requires_matching_bearer() {
    let dir = site();
    let a = app(dir.path(), Some(TOKEN));
    assert_eq!(
        get(a.clone(), "/api/version", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(
            a.clone(),
            "/api/version",
            Some("wrong-token-0123456789abcdef012345")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(get(a, "/api/version", Some(TOKEN)).await.0, StatusCode::OK);
}

/// The daily scorecards: behind the token like every other read, and an empty list (never an
/// error) before the maintainer has scored a night.
#[tokio::test]
async fn scorecard_needs_the_token_and_is_empty_before_any_night() {
    let dir = site();
    let a = app(dir.path(), Some(TOKEN));
    assert_eq!(
        get(a.clone(), "/api/scorecard?days=30", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body, _) = get(a, "/api/scorecard?days=9999", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["days"], json!([]));
}

/// The installed desktop app's page is `http://tauri.localhost`, so its API calls are cross-origin:
/// the preflight (no token) must be answered for it, and only for it.
#[tokio::test]
async fn api_allows_the_desktop_origin_only() {
    let dir = site();
    let a = app(dir.path(), Some(TOKEN));
    let preflight = |origin: &'static str| {
        Request::builder()
            .method("OPTIONS")
            .uri("/api/symbols")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "authorization")
            .body(Body::empty())
            .unwrap()
    };
    let res = a
        .clone()
        .oneshot(preflight("http://tauri.localhost"))
        .await
        .unwrap();
    assert!(res.status().is_success());
    assert_eq!(
        res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://tauri.localhost"
    );
    let res = a
        .clone()
        .oneshot(preflight("https://evil.example"))
        .await
        .unwrap();
    assert!(
        !res.headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );

    let res = a
        .oneshot(
            Request::get("/api/version")
                .header(header::ORIGIN, "http://tauri.localhost")
                .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://tauri.localhost"
    );
}

#[tokio::test]
async fn sign_in_is_public_and_off_until_configured() {
    let dir = site();
    let a = app(dir.path(), Some(TOKEN));
    let (status, body, _) = get(a.clone(), "/api/auth", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"email":false}"#);
    let post = |uri: &'static str, body: &'static str| {
        Request::post(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap()
    };
    let start = post("/api/auth/start", r#"{"email":"me@example.com"}"#);
    let res = a.clone().oneshot(start).await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let verify = post("/api/auth/verify", r#"{"flow":"x","code":"123456"}"#);
    let res = a.clone().oneshot(verify).await.unwrap();
    assert_eq!(res.status(), StatusCode::GONE);
    // Something shaped like a session is not one.
    let (status, _, _) = get(a, "/api/version", Some("sws_0123456789abcdef")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unknown_api_route_is_json_404_not_the_spa() {
    let dir = site();
    let (status, body, _) = get(app(dir.path(), None), "/api/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("not_found"));
}

#[tokio::test]
async fn spa_fallback_and_cache_headers() {
    let dir = site();
    let a = app(dir.path(), None);

    let (status, body, cache) = get(a.clone(), "/watchlist/deep/link", None).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, INDEX));
    assert_eq!(cache.as_deref(), Some("no-cache"));

    let (status, body, cache) = get(a.clone(), "/assets/app.js", None).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "console.log(1)"));
    assert_eq!(
        cache.as_deref(),
        Some("public, max-age=31536000, immutable")
    );

    // A stale chunk URL gets the shell, and must not be cached as immutable.
    let (_, body, cache) = get(a, "/assets/gone-1234.js", None).await;
    assert_eq!(body, INDEX);
    assert_eq!(cache.as_deref(), Some("no-cache"));
}

#[tokio::test]
async fn path_traversal_never_escapes_static_dir() {
    let dir = site();
    for uri in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/assets/..%2f..%2fsecret.txt",
        "/assets/%2e%2e/%2e%2e/secret.txt",
        "/..%5csecret.txt",
    ] {
        let (_, body, _) = get(app(dir.path(), None), uri, None).await;
        assert!(
            !body.contains("TOP-SECRET"),
            "{uri} leaked a file outside static_dir"
        );
    }
}

// --- WebSocket: real server on an ephemeral port ---------------------------

async fn spawn(token: Option<&str>) -> (String, tempfile::TempDir) {
    let dir = site();
    let a = app(dir.path(), token);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, a).await.unwrap() });
    (format!("ws://{addr}/ws"), dir)
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn recv(ws: &mut Ws) -> Value {
    loop {
        match ws.next().await.expect("stream ended").unwrap() {
            Message::Text(t) => return serde_json::from_str(&t).unwrap(),
            Message::Close(_) => panic!("closed while waiting for a message"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn ws_handshake_with_token_then_ping_pong() {
    let (url, _dir) = spawn(Some(TOKEN)).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(
        &mut ws,
        json!({ "type": "hello", "token": TOKEN, "client": "test" }),
    )
    .await;
    let welcome = recv(&mut ws).await;
    assert_eq!(welcome["type"], "welcome");
    assert_eq!(welcome["heartbeatSecs"], 15);
    // The simulated account follows immediately (docs/architecture/chart-trading-sim.md).
    let paper = recv(&mut ws).await;
    assert_eq!(paper["type"], "paper.state");
    assert_eq!(paper["simulated"], true);
    assert_eq!(paper["orders"], json!([]));
    // Then the synced settings (no clock on an idle market; tests/settings.rs covers the rest).
    let settings = recv(&mut ws).await;
    assert_eq!(settings, json!({ "type": "settings.snapshot", "docs": [] }));
    // Then the alerts' Activity (crate::alerts; empty, with the default phone budget).
    let alerts = recv(&mut ws).await;
    assert_eq!(alerts["type"], "alerts.history");
    assert_eq!(alerts["events"], json!([]));
    assert_eq!(alerts["phoneBudget"], 20);

    send(&mut ws, json!({ "type": "ping", "ts": 42 })).await;
    assert_eq!(recv(&mut ws).await, json!({ "type": "pong", "ts": 42 }));
}

/// `runners.notify` (desktop and web Runners notifications) is accepted without a reply, in
/// its full and its minimal form: the next answer is the pong, not an error.
#[tokio::test]
async fn ws_accepts_runners_notify() {
    let (url, _dir) = spawn(None).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(&mut ws, json!({ "type": "hello" })).await;
    for want in [
        "welcome",
        "paper.state",
        "settings.snapshot",
        "alerts.history",
    ] {
        assert_eq!(recv(&mut ws).await["type"], want);
    }
    send(&mut ws, json!({ "type": "runners.notify", "new": true, "breakout": false, "burst": true, "running": true, "run": false, "fast": true })).await;
    send(&mut ws, json!({ "type": "runners.notify" })).await;
    send(
        &mut ws,
        json!({ "type": "runners.notify", "enabled": false }),
    )
    .await;
    send(&mut ws, json!({ "type": "ping", "ts": 7 })).await;
    assert_eq!(recv(&mut ws).await, json!({ "type": "pong", "ts": 7 }));
}

#[tokio::test]
async fn ws_rejects_bad_token() {
    let (url, _dir) = spawn(Some(TOKEN)).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(&mut ws, json!({ "type": "hello", "token": "nope" })).await;
    let err = recv(&mut ws).await;
    assert_eq!(err["type"], "error");
    assert_eq!(err["code"], "unauthorized");
    match ws.next().await {
        Some(Ok(Message::Close(Some(frame)))) => assert_eq!(u16::from(frame.code), 4401),
        other => panic!("expected close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn ws_without_auth_needs_no_token() {
    let (url, _dir) = spawn(None).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(&mut ws, json!({ "type": "hello" })).await;
    assert_eq!(recv(&mut ws).await["type"], "welcome");
}

#[tokio::test]
async fn ws_first_message_must_be_hello() {
    let (url, _dir) = spawn(None).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(&mut ws, json!({ "type": "ping", "ts": 1 })).await;
    let err = recv(&mut ws).await;
    assert_eq!(err["code"], "bad_request");
}

#[test]
fn short_token_is_refused_without_echoing_it() {
    let err = stockwatcher_server::Config::from_lookup(|k| {
        (k == "STOCKWATCHER_API_TOKEN").then(|| "short-secret".to_owned())
    })
    .unwrap_err();
    assert!(!err.contains("short-secret"));
    let ok = stockwatcher_server::Config::from_lookup(|_| None).unwrap();
    assert!(ok.api_token.is_none());
    assert_eq!(ok.port, 8790);
}

async fn get_full(app: axum::Router, uri: &str) -> (StatusCode, String, String, Option<String>) {
    let res = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let header_str = |h| {
        res.headers()
            .get(h)
            .map(|v: &axum::http::HeaderValue| v.to_str().unwrap().to_owned())
    };
    let ct = header_str(header::CONTENT_TYPE).unwrap_or_default();
    let cache = header_str(header::CACHE_CONTROL);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        ct,
        String::from_utf8_lossy(&body).into_owned(),
        cache,
    )
}

#[tokio::test]
async fn updates_are_public_typed_and_uncached() {
    let dir = site();
    // Token set: /updates must still work without one (the updater can't send it).
    let a = app(dir.path(), Some(TOKEN));
    let cases = [
        ("latest.json", "application/json"),
        (
            "stockwatcher_0.1.7_x64-setup.exe",
            "application/vnd.microsoft.portable-executable",
        ),
        ("stockwatcher_0.1.7_x64_en-US.msi", "application/x-msi"),
        (
            "stockwatcher_0.1.7_x64-setup.exe.sig",
            "text/plain; charset=utf-8",
        ),
    ];
    for (file, want) in cases {
        let (status, ct, _, cache) = get_full(a.clone(), &format!("/updates/desktop/{file}")).await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(ct, want, "{file}");
        assert_eq!(cache.as_deref(), Some("no-cache"), "{file}");
    }
    let (_, _, body, _) = get_full(a, "/updates/desktop/latest.json").await;
    assert_eq!(body, r#"{"version":"0.1.7"}"#);
}

#[tokio::test]
async fn updates_never_list_fall_back_or_escape() {
    let dir = site();
    let a = app(dir.path(), None);
    for uri in [
        "/updates",
        "/updates/",
        "/updates/desktop",
        "/updates/desktop/",
        "/updates/desktop/missing.json",
    ] {
        let (status, _, body, _) = get_full(a.clone(), uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert!(
            !body.contains("latest.json") && !body.contains("stockwatcher test shell"),
            "{uri}"
        );
    }
    for uri in [
        "/updates/../db-secret.txt",
        "/updates/%2e%2e/db-secret.txt",
        "/updates/desktop/..%2f..%2fdb-secret.txt",
        "/updates/desktop/%2e%2e/%2e%2e/secret.txt",
    ] {
        let (_, _, body, _) = get_full(a.clone(), uri).await;
        assert!(
            !body.contains("SECRET"),
            "{uri} leaked a file outside updates/"
        );
    }
    // Read-only: anything but GET/HEAD is refused.
    let res = a
        .oneshot(
            Request::put("/updates/desktop/latest.json")
                .body(Body::from("x"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
}

/// One server per DATA_DIR: while one holds the lock a second is refused, and once it is gone
/// (the process exited) the next one starts.
#[test]
fn a_second_server_cannot_take_the_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let first = stockwatcher_server::lock_data_dir(dir.path()).unwrap();
    let err = stockwatcher_server::lock_data_dir(dir.path()).unwrap_err();
    assert!(
        err.to_string().contains("another stockwatcher server"),
        "{err}"
    );
    drop(first);
    assert!(stockwatcher_server::lock_data_dir(dir.path()).is_ok());
}

/// The Insights page's log: the ledger's day grouped per notice, behind auth, a bad day refused.
#[tokio::test]
async fn notices_reads_the_ledger_day() {
    let dir = site();
    let notices = dir.path().join("notices");
    std::fs::create_dir_all(&notices).unwrap();
    std::fs::write(
        notices.join("2026-10-26.jsonl"),
        concat!(
            r#"{"kind":"decision","v":1,"decided_at":5,"event_id":"a","notice":"runners.fast","symbol":"SRTM","path":"phone","decision":"sent","held":null,"devices":1,"title":"t","body":"b"}"#,
            "\n"
        ),
    )
    .unwrap();
    let state = AppState::new(Some(TOKEN.to_owned()));
    state.set_notices_dir(notices);
    let a = router(state, &dir.path().join("static"), &dir.path().join("data"));
    assert_eq!(
        get(a.clone(), "/api/notices?day=2026-10-26", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body, _) = get(a.clone(), "/api/notices?day=2026-10-26", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["items"][0]["symbol"], "SRTM");
    assert_eq!(v["items"][0]["phone"]["decision"], "sent");
    // Rows assembled by the server (`notices.rows.v1`).
    assert_eq!(v["items"][0]["status"], "sent");
    assert_eq!(v["items"][0]["reason"], Value::Null);
    assert_eq!(v["summary"], json!({"sent": 1, "held": 0, "reasons": []}));
    assert_eq!(v["days"][0], "2026-10-26");
    assert_eq!(
        get(a, "/api/notices?day=../x", Some(TOKEN)).await.0,
        StatusCode::BAD_REQUEST
    );
}

/// The pushed Insights log (`notices.v1`, crate::notices): the welcome lists it; a subscribe
/// gets today's snapshot, then each ledger line as an append of its whole item, and the next
/// day's snapshot at midnight; a past day is a snapshot only; a malformed day is refused.
#[tokio::test]
async fn ws_pushes_the_notification_log() {
    use stockwatcher_server::notices::NoticeFeed;
    use stockwatcher_server::oplog::{et_date_ms, now_ms};
    let dir = site();
    let notices = dir.path().join("notices");
    std::fs::create_dir_all(&notices).unwrap();
    std::fs::write(
        notices.join("2026-10-26.jsonl"),
        concat!(
            r#"{"kind":"decision","v":1,"decided_at":5,"event_id":"past","notice":"runners.fast","symbol":"SRTM","path":"phone","decision":"sent","held":null,"devices":1,"title":"t","body":"b"}"#,
            "\n"
        ),
    )
    .unwrap();
    let today = et_date_ms(now_ms());
    let feed = NoticeFeed::open(Some(notices.clone()), today);
    let state = AppState::new(None);
    state.set_notices_dir(notices);
    state.set_notice_feed(feed.clone());
    let a = router(state, &dir.path().join("static"), &dir.path().join("data"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, a).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    send(&mut ws, json!({ "type": "hello" })).await;
    let welcome = recv(&mut ws).await;
    assert!(
        welcome["features"]
            .as_array()
            .unwrap()
            .contains(&json!("notices.v1")),
        "{welcome}"
    );
    async fn until(ws: &mut Ws, t: &str) -> Value {
        loop {
            let m = recv(ws).await;
            if m["type"] == t {
                return m;
            }
        }
    }

    send(&mut ws, json!({ "type": "notices.subscribe" })).await;
    let snap = until(&mut ws, "notices.snapshot").await;
    assert_eq!(snap["day"], today.format("%Y-%m-%d").to_string());
    assert_eq!(snap["items"], json!([]));
    assert_eq!(snap["days"][0], "2026-10-26");
    feed.push(
        today,
        &json!({"kind":"decision","v":1,"decided_at":7,"event_id":"now","notice":"runners.burst",
               "symbol":"WFF","path":"desk","decision":"sent","held":null,"devices":1}),
    );
    let append = until(&mut ws, "notices.append").await;
    assert_eq!(append["items"][0]["event_id"], "now");
    assert_eq!(append["items"][0]["desk"]["decision"], "sent");
    assert_eq!(append["items"][0]["status"], "sent");
    assert_eq!(append["summary"]["sent"], 1);
    feed.push(
        today,
        &json!({"kind":"decision","v":1,"decided_at":7,"event_id":"now","notice":"runners.burst",
               "symbol":"WFF","path":"phone","decision":"held","held":"no_device","devices":0}),
    );
    // The phone's hold decides the row, and the day's summary moves with it.
    let append = until(&mut ws, "notices.append").await;
    assert_eq!(append["items"][0]["status"], "held");
    assert_eq!(append["items"][0]["reason_text"], "no device wanted it");
    assert_eq!(
        append["summary"],
        json!({"sent": 0, "held": 1, "reasons": [{"reason": "no_device", "text": "no device wanted it", "n": 1}]})
    );

    // Midnight: the subscription following today moves to the new day's (empty) log at once,
    // not when that day's first notice comes.
    let tomorrow = today.succ_opt().unwrap();
    feed.roll(tomorrow);
    let next_day = until(&mut ws, "notices.snapshot").await;
    assert_eq!(next_day["day"], tomorrow.format("%Y-%m-%d").to_string());
    assert_eq!(next_day["items"], json!([]));
    feed.push(
        tomorrow,
        &json!({"kind":"decision","v":1,"decided_at":9,"event_id":"after","path":"desk","decision":"sent"}),
    );
    let append = until(&mut ws, "notices.append").await;
    assert_eq!(
        (
            append["day"].clone(),
            append["items"][0]["event_id"].clone()
        ),
        (
            json!(tomorrow.format("%Y-%m-%d").to_string()),
            json!("after")
        )
    );

    send(
        &mut ws,
        json!({ "type": "notices.subscribe", "day": "2026-10-26" }),
    )
    .await;
    let past = until(&mut ws, "notices.snapshot").await;
    assert_eq!(past["items"][0]["event_id"], "past");
    // Today's lines no longer reach a connection showing a past day.
    feed.push(
        today,
        &json!({"kind":"decision","v":1,"decided_at":8,"event_id":"later","path":"desk","decision":"sent"}),
    );
    send(
        &mut ws,
        json!({ "type": "notices.subscribe", "day": "../x" }),
    )
    .await;
    let err = recv(&mut ws).await;
    assert_eq!(
        (err["type"].as_str(), err["code"].as_str()),
        (Some("error"), Some("bad_request"))
    );
}

/// The Insights ticker page (`insights.ticker.v1`, crate::insights): listed in the welcome, served
/// over HTTP behind auth with a bad request refused, and over the socket as a snapshot (today's
/// through the shared follower). A server without an archive says every day is unavailable.
#[tokio::test]
async fn insights_ticker_over_http_and_ws() {
    let dir = site();
    let state = AppState::new(Some(TOKEN.to_owned()));
    let a = router(state, &dir.path().join("static"), &dir.path().join("data"));
    assert_eq!(
        get(
            a.clone(),
            "/api/insights/ticker?symbol=INO&day=2026-10-30",
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body, _) = get(
        a.clone(),
        "/api/insights/ticker?symbol=ino&day=2026-10-30",
        Some(TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (
            v["symbol"].as_str(),
            v["available"].as_bool(),
            v["unavailable_reason"].as_str()
        ),
        (Some("INO"), Some(false), Some("not_archived"))
    );
    assert_eq!(v["prev_day"]["day"], "2026-10-29");
    for bad in [
        "/api/insights/ticker?symbol=../x",
        "/api/insights/ticker?symbol=INO&day=10-30",
    ] {
        assert_eq!(
            get(a.clone(), bad, Some(TOKEN)).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, a).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    send(&mut ws, json!({ "type": "hello", "token": TOKEN })).await;
    let welcome = recv(&mut ws).await;
    let features = welcome["features"].as_array().unwrap();
    assert!(features.contains(&json!("insights.ticker.v1")), "{welcome}");
    assert!(features.contains(&json!("notices.rows.v1")), "{welcome}");
    assert!(
        features.contains(&json!("insights.ticker.indicators.v1")),
        "{welcome}"
    );
    async fn until(ws: &mut Ws, t: &str) -> Value {
        loop {
            let m = recv(ws).await;
            if m["type"] == t {
                return m;
            }
        }
    }
    send(
        &mut ws,
        json!({ "type": "insights.ticker.subscribe", "symbol": "INO", "day": "2026-10-30" }),
    )
    .await;
    let snap = until(&mut ws, "insights.ticker.snapshot").await;
    assert_eq!(
        (snap["symbol"].as_str(), snap["day"].as_str()),
        (Some("INO"), Some("2026-10-30"))
    );
    // No day: the latest trading day (followed while it runs, else one snapshot).
    send(
        &mut ws,
        json!({ "type": "insights.ticker.subscribe", "symbol": "INO" }),
    )
    .await;
    let snap = until(&mut ws, "insights.ticker.snapshot").await;
    assert_eq!(snap["symbol"], "INO", "{snap}");
    send(&mut ws, json!({ "type": "insights.ticker.unsubscribe" })).await;
    send(
        &mut ws,
        json!({ "type": "insights.ticker.subscribe", "symbol": "a/b" }),
    )
    .await;
    let err = until(&mut ws, "error").await;
    assert_eq!(err["code"], "bad_request");

    // Indicators (`insights.ticker.indicators.v1`): computed over the package's bars and sent
    // after it, again in answer to a set, and an empty list answers with no studies.
    send(
        &mut ws,
        json!({ "type": "insights.ticker.subscribe", "symbol": "INO", "day": "2026-10-30",
                "indicators": [{"id": "vwap", "kind": "vwap"}, {"id": "ema-9", "kind": "ema", "period": 9}],
                "rth": true }),
    )
    .await;
    let snap = until(&mut ws, "insights.ticker.snapshot").await;
    assert_eq!(snap["day"], "2026-10-30");
    let ind = recv(&mut ws).await;
    assert_eq!(ind["type"], "insights.ticker.indicators", "{ind}");
    assert_eq!(
        (
            ind["symbol"].as_str(),
            ind["day"].as_str(),
            ind["rth"].as_bool()
        ),
        (Some("INO"), Some("2026-10-30"), Some(true))
    );
    let keys: Vec<&str> = ind["studies"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["key"].as_str())
        .collect();
    assert_eq!(keys, ["vwap", "ema:9"]);
    send(
        &mut ws,
        json!({ "type": "insights.ticker.indicators.set", "indicators": [{"id": "rsi-14", "kind": "rsi", "period": 14}] }),
    )
    .await;
    let ind = recv(&mut ws).await;
    assert_eq!(ind["type"], "insights.ticker.indicators", "{ind}");
    assert_eq!(ind["studies"][0]["key"], "rsi:14");
    assert_eq!(ind["rth"], false, "rth absent = extended hours on");
    send(
        &mut ws,
        json!({ "type": "insights.ticker.indicators.set", "indicators": [] }),
    )
    .await;
    let ind = recv(&mut ws).await;
    assert_eq!(ind["studies"], json!([]), "{ind}");
    send(
        &mut ws,
        json!({ "type": "insights.ticker.indicators.set", "indicators": "vwap" }),
    )
    .await;
    let err = until(&mut ws, "error").await;
    assert_eq!(err["code"], "bad_request");
}
