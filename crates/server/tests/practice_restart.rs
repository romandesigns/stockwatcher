//! A restart in the middle of a practice session (`stockwatcher_server::practice_state`): the
//! replay comes back on its day, at its instant, paused, with the orders and positions it had, and
//! the trade then finishes there.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use stockwatcher_server::{Market, MarketConfig, Markets};

fn config(root: &Path) -> MarketConfig {
    let archive = root.join("archive").to_string_lossy().into_owned();
    let vars: Vec<(&str, String)> = vec![
        ("ARCHIVE_ROOT", archive),
        ("ARCHIVE_MIN_FREE_MB", "0".into()),
        ("SIM_AUTOFIXTURE", "1".into()),
        ("SIM_FIXTURE_SYMBOLS", "SMPL,FXLO,FXMD,FXHI".into()),
        ("REPLAY_START", "10:40".into()),
        ("REPLAY_SPEED", "10".into()),
        ("REPLAY_AUTOPLAY", "0".into()),
    ];
    let mut cfg =
        MarketConfig::from_lookup(|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone()))
            .unwrap();
    cfg.practice_dir = Some(root.join("paper-trades"));
    cfg
}

/// Waits until `f` gives an answer.
async fn until<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    for _ in 0..1200 {
        if let Some(v) = f() {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out: {what}");
}

/// The replay's (time ms, playing) once it is not loading.
fn at(m: &Market) -> Option<(i64, bool)> {
    let f: Value = serde_json::from_str(&m.clock_frame()?).unwrap();
    let now = f["clock"]["now"].as_i64().filter(|n| *n > 0)?;
    f["loading"]
        .is_null()
        .then(|| (now, f["clock"]["playing"] == true))
}

fn paper(m: &Market) -> Value {
    serde_json::from_str(&m.paper_state_frame()).unwrap()
}

async fn start(cfg: &MarketConfig) -> Market {
    let (markets, _) = Markets::start(cfg);
    let m = markets.replay.clone();
    m.wake();
    until("the replay opens", || at(&m)).await;
    m
}

async fn control(m: &Market, action: &str) {
    m.queue_control(action, None).await.unwrap().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_keeps_the_open_trade_and_the_replays_place() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let m = start(&cfg).await;
    let opened = at(&m).unwrap().0;

    let place = |v: Value| m.paper_place(serde_json::from_value(v).unwrap());
    place(json!({"symbol": "SMPL", "side": "buy", "orderType": "market", "qty": 100}));
    // Never reached: it is still waiting after the restart.
    let limit = place(
        json!({"symbol": "SMPL", "side": "buy", "orderType": "limit", "qty": 7, "limitPrice": 0.5}),
    );
    control(&m, "play").await;
    until("the buy fills", || {
        (paper(&m)["positions"][0]["qty"] == 100).then_some(())
    })
    .await;
    control(&m, "pause").await;
    until("paused", || at(&m).filter(|(_, playing)| !playing)).await;
    let (stopped, before) = (at(&m).unwrap().0, paper(&m));
    assert!(stopped > opened);
    m.save_practice();
    drop(m);

    // A restart nobody opens the practice page after reads nothing, and leaves the file alone.
    let file = tmp.path().join("paper-trades/replay-account.json");
    let kept = std::fs::read(&file).unwrap();
    let (unopened, _) = Markets::start(&cfg);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let r = &unopened.replay;
    assert!(r.asleep() && r.clock_frame().is_none());
    assert_eq!(r.state_json()["seq"], 0, "no event was applied");
    assert_eq!(paper(r)["positions"][0]["qty"], 100, "the account is there");
    r.save_practice();
    assert_eq!(std::fs::read(&file).unwrap(), kept);
    drop(unopened);

    // Opened: the first thing a client hears is which day is loading.
    let (markets, _) = Markets::start(&cfg);
    let mut feed = markets.replay.subscribe();
    markets.replay.wake();
    let first = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let stockwatcher_server::market::OutKind::Clock(f) = &feed.recv().await.unwrap().kind
            {
                return serde_json::from_str::<Value>(f).unwrap();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(first["loading"]["day"], "2026-10-15", "{first}");
    assert_eq!(first["clock"]["now"], stopped);
    drop(markets);

    let m = start(&cfg).await;
    let (now, playing) = at(&m).unwrap();
    assert_eq!(now, stopped, "the same instant");
    assert!(!playing, "paused until asked");
    let after = paper(&m);
    for part in ["account", "positions", "orders", "fills"] {
        assert_eq!(after[part], before[part], "{part}");
    }
    assert!(
        after["orders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["id"] == limit.as_str() && o["status"] == "open")
    );
    // And it is a working account, not a picture of one.
    m.paper_place(
        serde_json::from_value(
            json!({"symbol": "SMPL", "side": "sell", "orderType": "market", "qty": 100}),
        )
        .unwrap(),
    );
    control(&m, "play").await;
    until("the sale fills", || {
        paper(&m)["positions"]
            .as_array()
            .unwrap()
            .is_empty()
            .then_some(())
    })
    .await;

    // A reset empties the account; the next start opens the day at its usual time.
    control(&m, "pause").await;
    until("paused", || at(&m).filter(|(_, playing)| !playing)).await;
    m.paper_reset();
    m.save_practice();
    drop(m);
    let m = start(&cfg).await;
    assert_eq!(at(&m).unwrap().0, opened);
    assert!(paper(&m)["orders"].as_array().unwrap().is_empty());
}
