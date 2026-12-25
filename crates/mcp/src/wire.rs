//! The `/ws` client frames this MCP sends, byte-compatible with the server's `ClientMessage`
//! (crates/server/src/ws.rs) and packages/shared/src/protocol.ts. Pure functions, so the
//! encodings are unit-tested without a server. Field names are the wire's own (camelCase where
//! the server renames: `profileBin`, `opId`, `ifAbsent`, `orderType`, `limitPrice`, ...).

use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const CLIENT: &str = concat!("stockwatcher-mcp/", env!("CARGO_PKG_VERSION"));

/// Which of the server's two markets a connection or HTTP read uses (`hello.source`,
/// `?source=`). The server keeps them apart: a replay connection never sees live frames and
/// replay never feeds the live alerts, pushes or trading route (crates/server/src/main.rs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Live,
    Replay,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Live => "live",
            Mode::Replay => "replay",
        }
    }
}

pub fn hello(token: Option<&str>, mode: Mode) -> Value {
    let mut v = json!({ "type": "hello", "client": CLIENT, "source": mode.as_str() });
    if let Some(t) = token {
        v["token"] = Value::String(t.to_owned());
    }
    v
}

pub fn pong(ts: u64) -> Value {
    json!({ "type": "pong", "ts": ts })
}

/// The streams `watch` can follow.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Detection,
    Movers,
    Rocket,
    Pressure,
    Quotes,
    Favorites,
    Ross,
    Chart,
    Symbols,
    Notices,
    Ai,
    Hod,
    Pending,
    Prewatch,
    /// No subscribe: price alerts, Runners notices and practice notices every connection gets.
    Alerts,
    /// No subscribe: `replay.clock` (also sent once a second in live mode).
    Clock,
    /// No subscribe: `paper.state` / `paper.fill` of the connection's market.
    Paper,
}

pub const TIMEFRAMES: [&str; 8] = ["10s", "15s", "30s", "1m", "5m", "1h", "1d", "1w"];

/// The frames that start a stream and the frame-type prefixes that belong to it. `error`
/// frames are always kept by the caller.
pub fn subscribe(
    stream: Stream,
    symbol: Option<&str>,
    timeframe: Option<&str>,
) -> Result<(Vec<Value>, &'static [&'static str]), String> {
    let simple = |t: &str| vec![json!({ "type": format!("{t}.subscribe") })];
    Ok(match stream {
        // Deltas keep a watch light: the full board is ~5 MB per frame in production.
        Stream::Detection => (
            vec![json!({ "type": "detection.subscribe", "delta": true })],
            &["detection."],
        ),
        Stream::Movers => (simple("movers"), &["movers."]),
        Stream::Rocket => (simple("rocket"), &["rocket.", "runners.event"]),
        Stream::Pressure => (simple("pressure"), &["pressure."]),
        Stream::Quotes => (simple("quotes"), &["quotes."]),
        Stream::Favorites => (simple("favorites"), &["favorites."]),
        Stream::Ross => (simple("ross"), &["ross."]),
        Stream::Symbols => (simple("symbols"), &["symbols."]),
        Stream::Notices => (simple("notices"), &["notices."]),
        Stream::Ai => (simple("ai"), &["ai."]),
        Stream::Pending => (simple("pending"), &["pending."]),
        Stream::Prewatch => (simple("prewatch"), &["prewatch."]),
        Stream::Hod => (
            vec![json!({ "type": "hod.subscribe", "filtered": false })],
            &["hod."],
        ),
        Stream::Chart => (
            vec![chart_subscribe(
                symbol.ok_or("stream chart needs a symbol")?,
                timeframe.unwrap_or("1m"),
            )?],
            &["chart.", "tape."],
        ),
        Stream::Alerts => (
            vec![],
            &["alert.", "alerts.", "runners.notice", "practice.notice"],
        ),
        Stream::Clock => (vec![], &["replay.clock"]),
        Stream::Paper => (vec![], &["paper."]),
    })
}

/// A chart slot named `mcp`, with server-side levels, frames coalesced to once a second and no
/// trade rows: enough to see the candles move without a print-by-print flood.
pub fn chart_subscribe(symbol: &str, timeframe: &str) -> Result<Value, String> {
    if !TIMEFRAMES.contains(&timeframe) {
        return Err(format!(
            "unknown timeframe {timeframe:?} (expected one of {TIMEFRAMES:?})"
        ));
    }
    Ok(json!({
        "type": "chart.subscribe",
        "id": "mcp",
        "symbol": symbol.trim().to_ascii_uppercase(),
        "timeframe": timeframe,
        "levels": true,
        "coalesce": 1000,
        "tape": false,
        "compact": true,
    }))
}

pub fn context_get(symbol: &str) -> Value {
    json!({ "type": "context.get", "symbol": symbol.trim().to_ascii_uppercase() })
}

/// crate::market::parse_control's actions, plus `scope` (`chart` | `market`), which
/// crate::market::Market::queue_control handles before it.
pub const REPLAY_ACTIONS: [&str; 8] = [
    "play",
    "pause",
    "step",
    "stepInterval",
    "seek",
    "speed",
    "day",
    "scope",
];

/// `replay.control {action, value}`; the value's shape is checked by the server
/// (crate::market::parse_control) and a refusal comes back as an `error` frame.
pub fn replay_control(action: &str, value: Option<Value>) -> Result<Value, String> {
    if !REPLAY_ACTIONS.contains(&action) {
        return Err(format!(
            "unknown replay action {action:?} (expected one of {REPLAY_ACTIONS:?})"
        ));
    }
    let mut v = json!({ "type": "replay.control", "action": action });
    if let Some(x) = value.filter(|x| !x.is_null()) {
        v["value"] = x;
    }
    Ok(v)
}

#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
pub struct Order {
    pub symbol: String,
    /// `buy` or `sell`.
    pub side: String,
    /// `market`, `limit`, `stop` or `stop_limit`.
    pub order_type: String,
    /// Whole shares.
    pub qty: f64,
    pub limit_price: Option<f64>,
    pub stop_price: Option<f64>,
    /// Bracket take-profit price (makes the order a bracket entry).
    pub take_profit: Option<f64>,
    /// Bracket stop-loss price.
    pub stop_loss: Option<f64>,
    pub client_order_id: Option<String>,
}

/// `order.place` (paper_broker::wire::PlaceCommand, camelCase fields).
pub fn order_place(o: &Order) -> Result<Value, String> {
    let side = o.side.trim().to_ascii_lowercase();
    if side != "buy" && side != "sell" {
        return Err("side must be buy or sell".into());
    }
    let ty = o.order_type.trim().to_ascii_lowercase();
    if !["market", "limit", "stop", "stop_limit"].contains(&ty.as_str()) {
        return Err("order_type must be market, limit, stop or stop_limit".into());
    }
    let mut v = json!({
        "type": "order.place",
        "symbol": o.symbol.trim().to_ascii_uppercase(),
        "side": side,
        "orderType": ty,
        "qty": o.qty,
    });
    put(&mut v, "limitPrice", o.limit_price.map(Value::from));
    put(&mut v, "stopPrice", o.stop_price.map(Value::from));
    put(
        &mut v,
        "clientOrderId",
        o.client_order_id.clone().map(Value::from),
    );
    if o.take_profit.is_some() || o.stop_loss.is_some() {
        let mut b = json!({});
        put(&mut b, "takeProfit", o.take_profit.map(Value::from));
        put(&mut b, "stopLoss", o.stop_loss.map(Value::from));
        v["bracket"] = b;
    }
    Ok(v)
}

/// `order.modify` (ModifyCommand).
pub fn order_modify(id: &str, qty: Option<f64>, limit: Option<f64>, stop: Option<f64>) -> Value {
    let mut v = json!({ "type": "order.modify", "id": id });
    put(&mut v, "qty", qty.map(Value::from));
    put(&mut v, "limitPrice", limit.map(Value::from));
    put(&mut v, "stopPrice", stop.map(Value::from));
    v
}

pub fn order_cancel(id: &str) -> Value {
    json!({ "type": "order.cancel", "id": id })
}

pub fn paper_reset() -> Value {
    json!({ "type": "paper.reset" })
}

pub fn settings_set(ns: &str, value: Value, op_id: &str, if_absent: bool) -> Value {
    json!({ "type": "settings.set", "ns": ns, "value": value, "opId": op_id, "ifAbsent": if_absent })
}

pub fn settings_patch(
    ns: &str,
    set: Map<String, Value>,
    remove: Vec<String>,
    op_id: &str,
) -> Value {
    json!({ "type": "settings.patch", "ns": ns, "set": set, "remove": remove, "opId": op_id })
}

/// `push.register {token, platform, name, ...opt-ins}`. `opts` carries the boolean opt-in
/// switches by their wire names (`runnersNew`, `haltWatch`, ...); anything not a boolean is
/// refused here rather than sent.
pub fn push_register(
    token: &str,
    platform: Option<&str>,
    name: Option<&str>,
    opts: Option<&Map<String, Value>>,
) -> Result<Value, String> {
    let mut v = json!({ "type": "push.register", "token": token });
    put(&mut v, "platform", platform.map(Value::from));
    put(&mut v, "name", name.map(Value::from));
    merge_bools(&mut v, opts, &["type", "token", "platform", "name"])?;
    Ok(v)
}

pub fn push_unregister(token: &str) -> Value {
    json!({ "type": "push.unregister", "token": token })
}

/// `runners.notify {enabled, ...kinds}` (kinds by wire name: `new`, `breakout`, `halt`, ...).
pub fn runners_notify(enabled: bool, kinds: Option<&Map<String, Value>>) -> Result<Value, String> {
    let mut v = json!({ "type": "runners.notify", "enabled": enabled });
    merge_bools(&mut v, kinds, &["type", "enabled"])?;
    Ok(v)
}

fn merge_bools(
    v: &mut Value,
    extra: Option<&Map<String, Value>>,
    reserved: &[&str],
) -> Result<(), String> {
    for (k, x) in extra.into_iter().flatten() {
        if reserved.contains(&k.as_str()) {
            return Err(format!("{k:?} cannot be set through the switches object"));
        }
        if !x.is_boolean() {
            return Err(format!("switch {k:?} must be true or false"));
        }
        v[k.as_str()] = x.clone();
    }
    Ok(())
}

fn put(v: &mut Value, k: &str, x: Option<Value>) {
    if let Some(x) = x {
        v[k] = x;
    }
}

/// The frame's `type`, or "".
pub fn frame_type(v: &Value) -> &str {
    v.get("type").and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_names_the_market_and_carries_the_token() {
        let h = hello(Some("t"), Mode::Replay);
        assert_eq!(
            h,
            json!({"type":"hello","client":CLIENT,"source":"replay","token":"t"})
        );
        assert!(hello(None, Mode::Live).get("token").is_none());
        assert_eq!(hello(None, Mode::Live)["source"], "live");
    }

    #[test]
    fn mode_parses_lowercase() {
        assert_eq!(
            serde_json::from_value::<Mode>(json!("replay")).unwrap(),
            Mode::Replay
        );
        assert!(serde_json::from_value::<Mode>(json!("paper")).is_err());
    }

    #[test]
    fn subscriptions_match_the_server_enum() {
        let (f, p) = subscribe(Stream::Detection, None, None).unwrap();
        assert_eq!(f, vec![json!({"type":"detection.subscribe","delta":true})]);
        assert_eq!(p, &["detection."]);
        let (f, _) = subscribe(Stream::Hod, None, None).unwrap();
        assert_eq!(f[0], json!({"type":"hod.subscribe","filtered":false}));
        let (f, _) = subscribe(Stream::Movers, None, None).unwrap();
        assert_eq!(f[0], json!({"type":"movers.subscribe"}));
        let (f, _) = subscribe(Stream::Chart, Some(" axg "), Some("5m")).unwrap();
        assert_eq!(f[0]["symbol"], "AXG");
        assert_eq!(f[0]["timeframe"], "5m");
        assert_eq!(f[0]["tape"], false);
        assert!(subscribe(Stream::Chart, None, None).is_err());
        assert!(subscribe(Stream::Chart, Some("A"), Some("2m")).is_err());
        assert!(subscribe(Stream::Alerts, None, None).unwrap().0.is_empty());
        let s: Stream = serde_json::from_value(json!("prewatch")).unwrap();
        assert_eq!(s, Stream::Prewatch);
    }

    #[test]
    fn replay_control_encoding() {
        assert_eq!(
            replay_control("play", None).unwrap(),
            json!({"type":"replay.control","action":"play"})
        );
        assert_eq!(
            replay_control("seek", Some(json!(1_792_072_800_000_i64))).unwrap(),
            json!({"type":"replay.control","action":"seek","value":1_792_072_800_000_i64})
        );
        assert_eq!(
            replay_control("day", Some(json!("2026-12-21"))).unwrap()["value"],
            "2026-12-21"
        );
        assert!(replay_control("rewind", None).is_err());
        assert!(
            replay_control("pause", Some(Value::Null))
                .unwrap()
                .get("value")
                .is_none()
        );
    }

    #[test]
    fn orders_use_the_paper_broker_field_names() {
        let o = Order {
            symbol: "axg".into(),
            side: "BUY".into(),
            order_type: "limit".into(),
            qty: 100.0,
            limit_price: Some(0.52),
            stop_price: None,
            take_profit: Some(0.6),
            stop_loss: None,
            client_order_id: Some("c1".into()),
        };
        assert_eq!(
            order_place(&o).unwrap(),
            json!({"type":"order.place","symbol":"AXG","side":"buy","orderType":"limit","qty":100.0,
                   "limitPrice":0.52,"clientOrderId":"c1","bracket":{"takeProfit":0.6}})
        );
        let mut bad = o.clone();
        bad.side = "short".into();
        assert!(order_place(&bad).is_err());
        assert_eq!(
            order_modify("o1", None, Some(1.0), None),
            json!({"type":"order.modify","id":"o1","limitPrice":1.0})
        );
        assert_eq!(order_cancel("o1"), json!({"type":"order.cancel","id":"o1"}));
        assert_eq!(paper_reset(), json!({"type":"paper.reset"}));
    }

    #[test]
    fn settings_frames() {
        assert_eq!(
            settings_set("detectors", json!({"a":1}), "op1", false),
            json!({"type":"settings.set","ns":"detectors","value":{"a":1},"opId":"op1","ifAbsent":false})
        );
        let mut m = Map::new();
        m.insert("k".into(), json!(1));
        assert_eq!(
            settings_patch("drawings:AXG", m, vec!["x".into()], "op2"),
            json!({"type":"settings.patch","ns":"drawings:AXG","set":{"k":1},"remove":["x"],"opId":"op2"})
        );
    }

    #[test]
    fn push_and_notify_switches_are_booleans_only() {
        let mut m = Map::new();
        m.insert("runnersNew".into(), json!(false));
        let v = push_register("ExponentPushToken[x]", Some("android"), None, Some(&m)).unwrap();
        assert_eq!(
            v,
            json!({"type":"push.register","token":"ExponentPushToken[x]","platform":"android","runnersNew":false})
        );
        m.insert("haltWatch".into(), json!("yes"));
        assert!(push_register("t", None, None, Some(&m)).is_err());
        let mut k = Map::new();
        k.insert("token".into(), json!(true));
        assert!(push_register("t", None, None, Some(&k)).is_err());
        let mut n = Map::new();
        n.insert("breakout".into(), json!(true));
        assert_eq!(
            runners_notify(true, Some(&n)).unwrap(),
            json!({"type":"runners.notify","enabled":true,"breakout":true})
        );
    }
}
