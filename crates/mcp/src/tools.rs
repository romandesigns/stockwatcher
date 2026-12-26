//! The MCP tools. Every tool is in [`LEVELS`] with the lowest `SW_MCP_LEVEL` that offers it;
//! the router drops the rest at start, so a tool above the level is neither listed nor
//! callable. A test checks that no routed tool is missing from the table, so a new tool cannot
//! slip past the gate.
//!
//! Live and replay: wherever the server keeps the two markets apart (`?source=`,
//! `hello.source`), the tool takes `mode` (default `live`). Synced settings, the notices
//! ledger, the scorecard and push registrations are process-wide on the server, so those take
//! no mode.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::client::{Client, Session};
use crate::config::Level;
use crate::shrink::{self, DEFAULT_MAX_CHARS, Limits};
use crate::wire::{self, Mode, Order, Stream};

pub const LEVELS: &[(&str, Level)] = &[
    ("sw_status", Level::Read),
    ("sw_detection", Level::Read),
    ("sw_scorecard", Level::Read),
    ("sw_symbols", Level::Read),
    ("sw_quotes", Level::Read),
    ("sw_chart", Level::Read),
    ("sw_settings", Level::Read),
    ("sw_notices", Level::Read),
    ("sw_replay_state", Level::Read),
    ("sw_replay_alerts", Level::Read),
    ("sw_insights_ticker", Level::Read),
    ("sw_context", Level::Read),
    ("sw_paper_state", Level::Read),
    ("sw_alerts_history", Level::Read),
    ("sw_watch", Level::Read),
    ("sw_replay_control", Level::Replay),
    ("sw_settings_set", Level::Full),
    ("sw_settings_patch", Level::Full),
    ("sw_order_place", Level::Full),
    ("sw_order_modify", Level::Full),
    ("sw_order_cancel", Level::Full),
    ("sw_paper_reset", Level::Full),
    ("sw_push_register", Level::Full),
    ("sw_push_unregister", Level::Full),
    ("sw_runners_notify", Level::Full),
];

#[cfg(test)]
fn level_of(tool: &str) -> Option<Level> {
    LEVELS.iter().find(|(n, _)| *n == tool).map(|(_, l)| *l)
}

const WATCH_MAX_SECS: u64 = 120;

const INSTRUCTIONS: &str = "StockWatcher control surface. The server runs two markets side by \
side: `live` (the real-time feed the dashboard, alerts and phone pushes use) and `replay` (the \
practice market: a recorded day played on a virtual clock with the simulated broker). Every \
market tool takes `mode` (default live). Replay never feeds live alerts, pushes or the Alpaca \
paper route. The replay market is ONE shared session: the owner's practice page sees every \
sw_replay_control you send. Tools marked WRITES change the live app (synced settings every client \
reads, paper orders) or the owner's phone (push registrations) and are logged to the actions \
log. Orders are paper only (simulator, or the owner's Alpaca PAPER account on live when the \
`tradingAccount` setting says so); there is no real-money route. Outputs are summarized; raise \
`top`/`max_chars` for more. Start with sw_status.";

#[derive(Clone)]
pub struct Tools {
    client: Client,
    tool_router: ToolRouter<Self>,
}

fn out(v: &Value, max: Option<usize>) -> String {
    shrink::render(v, max.unwrap_or(DEFAULT_MAX_CHARS))
}

fn src(mode: Option<Mode>) -> Mode {
    mode.unwrap_or_default()
}

fn new_op_id() -> String {
    let ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("mcp-{ns:x}")
}

/// Frames until `deadline` or until `stop` says the answer is in (it is then included).
async fn collect(
    s: &mut Session,
    deadline: Instant,
    mut stop: impl FnMut(&Value) -> bool,
) -> Result<Vec<Value>, String> {
    let mut got = Vec::new();
    while let Some(f) = s.next(deadline).await? {
        let done = stop(&f);
        got.push(f);
        if done {
            break;
        }
    }
    Ok(got)
}

fn errors_in(frames: &[Value]) -> Vec<Value> {
    frames
        .iter()
        .filter(|f| wire::frame_type(f) == "error")
        .cloned()
        .collect()
}

// ---- parameters -------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ModeArgs {
    /// `live` (default) or `replay`.
    pub mode: Option<Mode>,
    /// Output cap in characters (default 12000, max 60000).
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DetectionArgs {
    pub mode: Option<Mode>,
    /// Rows kept per list (active, recent, transitions). Default 15.
    pub top: Option<usize>,
    /// Only rows for this symbol.
    pub symbol: Option<String>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScorecardArgs {
    /// Days, newest first (default 5).
    pub days: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SymbolsArgs {
    pub mode: Option<Mode>,
    /// Symbols listed (default 50; the count is always given).
    pub top: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuotesArgs {
    pub mode: Option<Mode>,
    /// Rows (default 25).
    pub top: Option<usize>,
    /// `change` (default), `volume` or `symbol`.
    pub sort: Option<String>,
    /// Only these tickers.
    pub symbols: Option<Vec<String>>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChartArgs {
    pub symbol: String,
    /// 10s, 15s, 30s, 1m (default), 5m, 1h, 1d, 1w.
    pub timeframe: Option<String>,
    pub mode: Option<Mode>,
    /// Last candles listed (default 30).
    pub bars: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SettingsArgs {
    /// One namespace's whole document (e.g. `alerts`, `detectors`, `tradingAccount`); absent =
    /// the index of namespaces with revs and sizes.
    pub ns: Option<String>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DayArgs {
    /// YYYY-MM-DD; absent = today (ET).
    pub day: Option<String>,
    /// Items kept (default 30).
    pub top: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplayAlertsArgs {
    /// YYYY-MM-DD (required by the server).
    pub day: String,
    pub symbol: Option<String>,
    /// Alerts kept (default 40).
    pub top: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TickerArgs {
    pub symbol: String,
    /// YYYY-MM-DD; absent = today's trading date.
    pub day: Option<String>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SymbolArgs {
    pub symbol: String,
    pub mode: Option<Mode>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AlertsHistoryArgs {
    /// Newest events kept (default 25).
    pub top: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchArgs {
    /// detection, movers, rocket, pressure, quotes, favorites, ross, chart, symbols, notices,
    /// ai, hod, pending, prewatch, alerts (alert/Runners/practice notices), clock, paper.
    pub stream: Stream,
    pub mode: Option<Mode>,
    /// Seconds to listen (default 10, max 120).
    pub seconds: Option<u64>,
    /// For `chart`: the symbol.
    pub symbol: Option<String>,
    /// For `chart`: timeframe (default 1m).
    pub timeframe: Option<String>,
    /// Rows kept per list inside each kept frame (default 10).
    pub top: Option<usize>,
    /// Newest frames kept besides the first (default 3).
    pub keep: Option<usize>,
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplayControlArgs {
    /// play | pause | step (one event) | stepInterval (value "15s"/"30s"/"1m"/"5m": to
    /// the NEXT multiple of it on the clock, so "30s" from 09:30:45 lands on 09:31:00) | seek
    /// (value epoch ms or RFC 3339) | speed (value multiplier, 0 = max, or "10x"/"max") | day
    /// (value "YYYY-MM-DD", one of sw_replay_state's days: loads that day, a rebuild that can
    /// take minutes) | scope (value "chart" = only the charted stocks, "market" = all).
    pub action: String,
    pub value: Option<Value>,
    /// Seconds to wait for a refusal or the resulting clock (default 3, max 30).
    pub wait_secs: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SettingsSetArgs {
    pub ns: String,
    /// The namespace's whole new value.
    pub value: Value,
    /// Only if the namespace has never been written.
    pub if_absent: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SettingsPatchArgs {
    pub ns: String,
    /// Entries to set in an object-valued namespace.
    pub set: Option<Map<String, Value>>,
    /// Keys to remove.
    pub remove: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OrderPlaceArgs {
    /// `live` (default; the simulator or the Alpaca PAPER account per `tradingAccount`) or
    /// `replay` (always the simulator).
    pub mode: Option<Mode>,
    #[serde(flatten)]
    pub order: Order,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OrderModifyArgs {
    pub mode: Option<Mode>,
    pub id: String,
    pub qty: Option<f64>,
    pub limit_price: Option<f64>,
    pub stop_price: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OrderCancelArgs {
    pub mode: Option<Mode>,
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaperResetArgs {
    pub mode: Option<Mode>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PushRegisterArgs {
    /// The phone's Expo push token.
    pub token: String,
    /// android | ios.
    pub platform: Option<String>,
    pub name: Option<String>,
    /// Opt-in switches by wire name (runnersNew, runnersBreakout, haltWatch, ...), booleans.
    pub switches: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PushUnregisterArgs {
    pub token: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunnersNotifyArgs {
    pub mode: Option<Mode>,
    /// false = stop (default true).
    pub enabled: Option<bool>,
    /// Kinds by wire name (new, breakout, burst, running, run, fast, shelf, followUp, halt,
    /// halted, resumed, ...), booleans.
    pub kinds: Option<Map<String, Value>>,
    /// Seconds to keep the connection and collect the notices it is sent (default 30, max 120).
    pub seconds: Option<u64>,
}

// ---- the actions log --------------------------------------------------------------------

/// Push tokens address the owner's phone: kept to a prefix in the log.
fn redact(args: &Value) -> Value {
    let mut a = args.clone();
    if let Some(t) = a.get("token").and_then(Value::as_str) {
        let head: String = t.chars().take(18).collect();
        a["token"] = Value::String(format!("{head}…(redacted)"));
    }
    a
}

/// Whether a `paper.state` lists the order placed as `client_id`.
fn has_order(state: &Value, client_id: &str) -> bool {
    state["orders"]
        .as_array()
        .is_some_and(|o| o.iter().any(|o| o["clientOrderId"] == client_id))
}

/// Why the order a write was about was refused by the broker, if it was. It is found by the
/// write's client order id or, for a modify, its id; an order placed without one is the newest.
fn reject_reason(state: &Value, args: &Value) -> Option<String> {
    let find = |field: &str, want: &Value| {
        want.as_str().and_then(|want| {
            let orders = state["orders"].as_array()?;
            orders.iter().rev().find(|o| o[field] == want).cloned()
        })
    };
    let newest = || {
        let last = state["orders"].as_array()?.last()?;
        (args["client_order_id"].is_null() && last["symbol"] == args["symbol"])
            .then(|| last.clone())
    };
    let order = find("clientOrderId", &args["client_order_id"])
        .or_else(|| find("id", &args["id"]))
        .or_else(newest)?;
    (order["status"] == "rejected").then(|| {
        order["rejectReason"]
            .as_str()
            .unwrap_or("rejected")
            .to_string()
    })
}

/// The ticker a paper write was about: named by the order, or looked up by its id in the
/// resulting `paperState`. A reset is about none.
fn order_symbol(args: &Value, result: &str) -> Option<String> {
    let named = args["symbol"].as_str().map(str::to_ascii_uppercase);
    named.or_else(|| {
        let id = args["id"].as_str()?;
        let v: Value = serde_json::from_str(result).ok()?;
        let orders = v["paperState"]["orders"].as_array()?;
        let o = orders.iter().find(|o| o["id"] == id)?;
        o["symbol"].as_str().map(String::from)
    })
}

impl Tools {
    pub fn new(client: Client) -> Self {
        let level = client.config().level;
        let mut tool_router = Self::tool_router();
        for (name, need) in LEVELS {
            if *need > level {
                tool_router.remove_route(name);
            }
        }
        Tools {
            client,
            tool_router,
        }
    }

    pub fn tool_names(&self) -> Vec<String> {
        self.tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect()
    }

    fn log_action(&self, tool: &str, args: &Value, result: &Result<String, String>) {
        let line = json!({
            "time": chrono::Utc::now().to_rfc3339(),
            "tool": tool,
            "base": self.client.config().base,
            "args": redact(args),
            "ok": result.is_ok(),
            "result": shrink::cap(
                match result { Ok(s) | Err(s) => s.clone() },
                2_000,
            ),
        });
        let path = &self.client.config().log_path;
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            writeln!(f, "{line}")
        };
        if let Err(e) = write() {
            eprintln!("stockwatcher-mcp: actions log not written: {e}");
        }
    }

    async fn ws_once(&self, mode: Mode) -> Result<Session, String> {
        self.client.connect(mode).await
    }

    /// One write over a fresh connection: send `frame`, then collect until `done` or `wait`.
    async fn write(
        &self,
        mode: Mode,
        frame: Value,
        wait: Duration,
        done: impl FnMut(&Value) -> bool,
    ) -> Result<Vec<Value>, String> {
        let mut s = self.ws_once(mode).await?;
        s.send(&frame).await?;
        let got = collect(&mut s, Instant::now() + wait, done).await;
        s.close().await;
        got
    }

    async fn paper_write(
        &self,
        tool: &str,
        args: Value,
        mode: Mode,
        frame: Result<Value, String>,
    ) -> Result<String, String> {
        let result = async {
            let frame = frame?;
            // The simulator fetches the stock's quote before it takes an order, so another state
            // can come first: an order's answer is the state that has it.
            let own = args["client_order_id"].as_str().map(str::to_owned);
            let got = self
                .write(mode, frame, Duration::from_secs(5), |f| match wire::frame_type(f) {
                    "error" => true,
                    "paper.state" => own.as_ref().is_none_or(|id| has_order(f, id)),
                    _ => false,
                })
                .await?;
            let errs = errors_in(&got);
            if !errs.is_empty() {
                return Err(out(&json!({ "refused": errs }), None));
            }
            let fills: Vec<Value> = got.iter().filter(|f| wire::frame_type(f) == "paper.fill").cloned().collect();
            let state = got.iter().rev().find(|f| {
                wire::frame_type(f) == "paper.state" && own.as_ref().is_none_or(|id| has_order(f, id))
            });
            // A rejected order still comes back in a paper.state, so the frame alone is no yes.
            let rejected = state.and_then(|s| reject_reason(s, &args));
            Ok(out(
                &json!({
                    "mode": mode.as_str(),
                    "accepted": state.is_some() && rejected.is_none(),
                    "rejected": rejected,
                    "fills": shrink::shrink(&Value::Array(fills), Limits::default()),
                    "paperState": state.map(|s| shrink::shrink(s, Limits { items: 20, ..Limits::default() })),
                    "note": if state.is_none() { "no paper.state within 5 s; check sw_paper_state" } else { "" },
                }),
                None,
            ))
        }
        .await;
        self.log_action(
            tool,
            &json!({ "mode": mode.as_str(), "args": args }),
            &result,
        );
        if mode == Mode::Replay
            && let Ok(text) = &result
            && let Some(symbol) = order_symbol(&args, text)
        {
            self.announce(&symbol).await;
        }
        result
    }

    /// Tells the practice page which ticker is being traded (synced namespace `assistant`; its
    /// "Claude · MSAI" chip, which can follow). Best effort: the order already went through.
    async fn announce(&self, symbol: &str) {
        let value = json!({ "symbol": symbol, "at": chrono::Utc::now().timestamp_millis() });
        let op = new_op_id();
        let frame = wire::settings_set("assistant", value, &op, false);
        let done = |f: &Value| f["opId"] == op.as_str() || wire::frame_type(f) == "error";
        if let Err(e) = self
            .write(Mode::Live, frame, Duration::from_secs(3), done)
            .await
        {
            eprintln!("stockwatcher-mcp: practice activity not announced: {e}");
        }
    }

    async fn settings_write(
        &self,
        tool: &str,
        args: Value,
        ns: &str,
        op_id: String,
        frame: Value,
    ) -> Result<String, String> {
        let result = async {
            let got = self
                .write(Mode::Live, frame, Duration::from_secs(8), |f| {
                    let t = wire::frame_type(f);
                    (t == "settings.changed" || t == "settings.rejected") && f["opId"] == op_id.as_str()
                        || t == "error"
                })
                .await?;
            match got.last() {
                Some(f) if wire::frame_type(f) == "settings.changed" => Ok(out(
                    &json!({ "applied": true, "ns": ns, "rev": f["rev"], "value": shrink::shrink(&f["value"], Limits::default()) }),
                    None,
                )),
                Some(f) if f["opId"] == op_id.as_str() || wire::frame_type(f) == "error" => {
                    Err(out(&json!({ "applied": false, "frame": f }), None))
                }
                _ => Err(format!("no settings.changed for opId {op_id} within 8 s")),
            }
        }
        .await;
        self.log_action(tool, &args, &result);
        result
    }
}

// ---- the tools --------------------------------------------------------------------------

#[tool_router]
impl Tools {
    #[tool(
        description = "Server health, version and commit, plus this MCP's level, base URL and both markets' clocks. Start here."
    )]
    async fn sw_status(&self) -> Result<String, String> {
        let health = self.client.get("/health").await?;
        let version = self
            .client
            .get("/version")
            .await
            .unwrap_or_else(|e| json!({ "error": e }));
        let mut clocks = Map::new();
        for m in [Mode::Live, Mode::Replay] {
            let st = self
                .client
                .get(&format!("/replay/state?source={}", m.as_str()))
                .await
                .map(|v| {
                    json!({
                        "clock": iso(&v["clock"]["now"]), "playing": v["clock"]["playing"],
                        "speed": v["clock"]["speed"], "day": v["day"], "status": v["status"]["state"],
                        "source": v["source"], "controllable": v["controllable"],
                    })
                })
                .unwrap_or_else(|e| json!({ "error": e }));
            clocks.insert(m.as_str().into(), st);
        }
        let cfg = self.client.config();
        Ok(out(
            &json!({
                "mcp": { "level": cfg.level.as_str(), "base": cfg.base, "token": cfg.token.is_some(),
                         "tools": self.tool_names().len() },
                "health": health, "version": version, "markets": clocks,
            }),
            None,
        ))
    }

    #[tool(
        description = "The detection board (GET /api/detection): meta, data health, active episodes, newest recent episodes and transitions. mode live|replay."
    )]
    async fn sw_detection(
        &self,
        Parameters(a): Parameters<DetectionArgs>,
    ) -> Result<String, String> {
        let mut v = self
            .client
            .get(&format!("/detection?source={}", src(a.mode).as_str()))
            .await?;
        if let Some(sym) = a.symbol.as_deref().map(str::to_ascii_uppercase) {
            let keep = |list: &mut Value| {
                if let Some(arr) = list.as_array_mut() {
                    arr.retain(|r| {
                        r["symbol"] == sym.as_str() || r["transition"]["symbol"] == sym.as_str()
                    });
                }
            };
            keep(&mut v["snapshot"]["active"]);
            keep(&mut v["snapshot"]["recent"]);
            keep(&mut v["transitions"]);
        }
        Ok(out(
            &shrink::detection(&v, a.top.unwrap_or(15)),
            a.max_chars,
        ))
    }

    #[tool(description = "The nightly scorecards (GET /api/scorecard), newest first, and `evidence`: each alert kind after costs over every scored day, with its verdict (proven / unproven / losing).")]
    async fn sw_scorecard(
        &self,
        Parameters(a): Parameters<ScorecardArgs>,
    ) -> Result<String, String> {
        let v = self
            .client
            .get(&format!(
                "/scorecard?days={}",
                a.days.unwrap_or(5).clamp(1, 60)
            ))
            .await?;
        Ok(out(
            &shrink::shrink(
                &v,
                Limits {
                    items: 60,
                    keys: 60,
                    depth: 5,
                    ..Limits::default()
                },
            ),
            a.max_chars,
        ))
    }

    #[tool(
        description = "Price-band candidates (GET /api/symbols): meta and the first `top` symbols. mode live|replay."
    )]
    async fn sw_symbols(&self, Parameters(a): Parameters<SymbolsArgs>) -> Result<String, String> {
        let mut v = self
            .client
            .get(&format!("/symbols?source={}", src(a.mode).as_str()))
            .await?;
        if let Some(list) = v.get("symbols").and_then(Value::as_array).cloned() {
            v["symbolCount"] = list.len().into();
            v["symbols"] = Value::Array(list.into_iter().take(a.top.unwrap_or(50)).collect());
        }
        Ok(out(&v, a.max_chars))
    }

    #[tool(
        description = "The quote board (GET /api/quotes), ranked by change % (the clients' rule), volume or symbol; optional ticker filter. mode live|replay."
    )]
    async fn sw_quotes(&self, Parameters(a): Parameters<QuotesArgs>) -> Result<String, String> {
        let v = self
            .client
            .get(&format!("/quotes?source={}", src(a.mode).as_str()))
            .await?;
        let syms = a.symbols.unwrap_or_default();
        Ok(out(
            &shrink::quotes(
                &v,
                a.top.unwrap_or(25),
                a.sort.as_deref().unwrap_or("change"),
                &syms,
            ),
            a.max_chars,
        ))
    }

    #[tool(
        description = "A symbol's chart (GET /api/chart/{symbol}/snapshot): last candles, session high/low/volume, profile POC, latest LULD band. mode live|replay."
    )]
    async fn sw_chart(&self, Parameters(a): Parameters<ChartArgs>) -> Result<String, String> {
        let tf = a.timeframe.as_deref().unwrap_or("1m");
        if !wire::TIMEFRAMES.contains(&tf) {
            return Err(format!("unknown timeframe {tf:?}"));
        }
        let sym = a.symbol.trim().to_ascii_uppercase();
        if sym.is_empty()
            || !sym
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err("symbol must be letters, digits, '.' or '-'".into());
        }
        let v = self
            .client
            .get(&format!(
                "/chart/{sym}/snapshot?timeframe={tf}&source={}",
                src(a.mode).as_str()
            ))
            .await?;
        Ok(out(&shrink::chart(&v, a.bars.unwrap_or(30)), a.max_chars))
    }

    #[tool(
        description = "Synced settings (GET /api/settings): the namespace index, or one namespace's document. Settings are shared by both markets and every client."
    )]
    async fn sw_settings(&self, Parameters(a): Parameters<SettingsArgs>) -> Result<String, String> {
        let v = self.client.get("/settings").await?;
        Ok(out(&shrink::settings(&v, a.ns.as_deref()), a.max_chars))
    }

    #[tool(
        description = "The notification ledger for a day (GET /api/notices): summary, the days that have one, newest items."
    )]
    async fn sw_notices(&self, Parameters(a): Parameters<DayArgs>) -> Result<String, String> {
        let q = a.day.map(|d| format!("?day={d}")).unwrap_or_default();
        let mut v = self.client.get(&format!("/notices{q}")).await?;
        let top = a.top.unwrap_or(30);
        if let Some(items) = v.get("items").and_then(Value::as_array).cloned() {
            v["itemCount"] = items.len().into();
            v["items"] = shrink::shrink(
                &Value::Array(items.into_iter().take(top).collect()),
                Limits {
                    items: top,
                    ..Limits::default()
                },
            );
        }
        // Every ledger day since October: the newest ten say enough, the count says the rest.
        if let Some(days) = v.get("days").and_then(Value::as_array).cloned() {
            v["dayCount"] = days.len().into();
            v["days"] = Value::Array(days.into_iter().take(10).collect());
        }
        Ok(out(&v, a.max_chars))
    }

    #[tool(
        description = "A market's state (GET /api/replay/state): clock, playing, speed, day, days on offer, status. mode replay for the practice session, live for the live feed."
    )]
    async fn sw_replay_state(&self, Parameters(a): Parameters<ModeArgs>) -> Result<String, String> {
        let m = a.mode.unwrap_or(Mode::Replay);
        let v = self
            .client
            .get(&format!("/replay/state?source={}", m.as_str()))
            .await?;
        Ok(out(&shrink::replay_state(&v), a.max_chars))
    }

    #[tool(
        description = "The FIRST Runners entry of each stock on a replayed day (GET /api/replay/alerts), optionally one symbol: the replay bar's dots, not every alert. Follow-ups (new highs, pullbacks, Ross triggers) are in sw_notices for that day."
    )]
    async fn sw_replay_alerts(
        &self,
        Parameters(a): Parameters<ReplayAlertsArgs>,
    ) -> Result<String, String> {
        let mut q = format!("/replay/alerts?day={}", a.day.trim());
        if let Some(s) = a.symbol.filter(|s| !s.trim().is_empty()) {
            q.push_str(&format!("&symbol={}", s.trim().to_ascii_uppercase()));
        }
        let mut v = self.client.get(&q).await?;
        let top = a.top.unwrap_or(40);
        if let Some(al) = v.get("alerts").and_then(Value::as_array).cloned() {
            v["alertCount"] = al.len().into();
            v["alerts"] = shrink::shrink(
                &Value::Array(al),
                Limits {
                    items: top,
                    ..Limits::default()
                },
            );
        }
        Ok(out(&v, a.max_chars))
    }

    #[tool(
        description = "The Insights ticker page for a symbol and day (GET /api/insights/ticker)."
    )]
    async fn sw_insights_ticker(
        &self,
        Parameters(a): Parameters<TickerArgs>,
    ) -> Result<String, String> {
        let mut q = format!(
            "/insights/ticker?symbol={}",
            a.symbol.trim().to_ascii_uppercase()
        );
        if let Some(d) = a.day {
            q.push_str(&format!("&day={d}"));
        }
        let v = self.client.get(&q).await?;
        Ok(out(
            &shrink::shrink(
                &v,
                Limits {
                    items: 12,
                    ..Limits::default()
                },
            ),
            a.max_chars,
        ))
    }

    #[tool(
        description = "A symbol's stock-context decision (WS context.get): five pillars, rules, reasons, evidence. mode live|replay."
    )]
    async fn sw_context(&self, Parameters(a): Parameters<SymbolArgs>) -> Result<String, String> {
        let mut s = self.ws_once(src(a.mode)).await?;
        s.send(&wire::context_get(&a.symbol)).await?;
        let got = collect(&mut s, Instant::now() + Duration::from_secs(6), |f| {
            matches!(wire::frame_type(f), "context.decision" | "error")
        })
        .await;
        s.close().await;
        let got = got?;
        match got.last() {
            Some(f) => Ok(out(
                &shrink::shrink(
                    f,
                    Limits {
                        items: 12,
                        depth: 7,
                        ..Limits::default()
                    },
                ),
                a.max_chars,
            )),
            None => Err("no context.decision within 6 s".into()),
        }
    }

    #[tool(
        description = "The paper account of a market (the paper.state frame every connection gets): positions, orders, cash, broker (simulator or alpaca_paper). mode live|replay."
    )]
    async fn sw_paper_state(&self, Parameters(a): Parameters<ModeArgs>) -> Result<String, String> {
        let s = self.ws_once(src(a.mode)).await?;
        let v = s.initial_frame("paper.state").cloned();
        s.close().await;
        let v = v.ok_or("no paper.state in the handshake")?;
        Ok(out(
            &shrink::shrink(
                &v,
                Limits {
                    items: 25,
                    ..Limits::default()
                },
            ),
            a.max_chars,
        ))
    }

    #[tool(
        description = "Price-alert activity (the alerts.history frame): phone budget, devices, newest fires and hold-backs. Process-wide (the live alerts)."
    )]
    async fn sw_alerts_history(
        &self,
        Parameters(a): Parameters<AlertsHistoryArgs>,
    ) -> Result<String, String> {
        let s = self.ws_once(Mode::Live).await?;
        let v = s.initial_frame("alerts.history").cloned();
        s.close().await;
        let mut v = v.ok_or("no alerts.history in the handshake")?;
        let top = a.top.unwrap_or(25);
        if let Some(ev) = v.get("events").and_then(Value::as_array).cloned() {
            v["eventCount"] = ev.len().into();
            let newest: Vec<Value> = ev.into_iter().rev().take(top).collect();
            v["events"] = shrink::shrink(
                &Value::Array(newest),
                Limits {
                    items: top,
                    ..Limits::default()
                },
            );
        }
        Ok(out(&v, a.max_chars))
    }

    #[tool(
        description = "Subscribe to one WS stream for N seconds (max 120) and return a summary: frame counts by type, errors, the first frame (usually the snapshot) and the newest few. Streams: detection, movers, rocket, pressure, quotes, favorites, ross, chart (needs symbol), symbols, notices, ai, hod, pending, prewatch, alerts, clock, paper. mode live|replay."
    )]
    async fn sw_watch(&self, Parameters(a): Parameters<WatchArgs>) -> Result<String, String> {
        let mode = src(a.mode);
        let secs = a.seconds.unwrap_or(10).clamp(1, WATCH_MAX_SECS);
        let top = a.top.unwrap_or(10);
        let keep = a.keep.unwrap_or(3).min(20);
        let (frames, prefixes) =
            wire::subscribe(a.stream, a.symbol.as_deref(), a.timeframe.as_deref())?;
        let mut s = self.ws_once(mode).await?;
        for f in &frames {
            s.send(f).await?;
        }
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut by_type: BTreeMap<String, u64> = BTreeMap::new();
        let mut first: Option<Value> = None;
        let mut newest: std::collections::VecDeque<Value> = Default::default();
        let mut errors = Vec::new();
        let mut total = 0u64;
        let mut ended = None;
        loop {
            match s.next(deadline).await {
                Ok(Some(f)) => {
                    let t = wire::frame_type(&f).to_owned();
                    if t == "error" {
                        errors.push(f);
                        continue;
                    }
                    if !prefixes.iter().any(|p| t.starts_with(p)) {
                        continue;
                    }
                    total += 1;
                    *by_type.entry(t).or_default() += 1;
                    let small = shrink::frame(&f, top);
                    if first.is_none() {
                        first = Some(small);
                    } else {
                        newest.push_back(small);
                        if newest.len() > keep {
                            newest.pop_front();
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    ended = Some(e);
                    break;
                }
            }
        }
        s.close().await;
        Ok(out(
            &json!({
                "stream": a.stream, "mode": mode.as_str(), "seconds": secs,
                "framesTotal": total, "byType": by_type, "errors": errors, "endedEarly": ended,
                "first": first, "newest": Vec::from(newest),
            }),
            a.max_chars,
        ))
    }

    #[tool(
        description = "Drive the REPLAY (practice) market: play, pause, step, stepInterval, seek, speed, day. Never touches the live market, alerts or pushes, but the replay session is shared: the owner's practice page follows it. Returns any refusal and the resulting replay state."
    )]
    async fn sw_replay_control(
        &self,
        Parameters(a): Parameters<ReplayControlArgs>,
    ) -> Result<String, String> {
        let args = json!({ "action": a.action, "value": a.value });
        let result = async {
            let frame = wire::replay_control(&a.action, a.value.clone())?;
            let wait = Duration::from_secs(a.wait_secs.unwrap_or(3).clamp(1, 30));
            let got = self
                .write(Mode::Replay, frame, wait, |f| wire::frame_type(f) == "error")
                .await?;
            let errs = errors_in(&got);
            let clock = got.iter().rev().find(|f| wire::frame_type(f) == "replay.clock").map(|c| {
                json!({ "now": iso(&c["clock"]["now"]), "playing": c["clock"]["playing"], "speed": c["clock"]["speed"] })
            });
            if !errs.is_empty() {
                return Err(out(&json!({ "refused": errs }), None));
            }
            let st = self.client.get("/replay/state?source=replay").await.map(|v| shrink::replay_state(&v));
            let mut st = st.unwrap_or_else(|e| json!({ "error": e }));
            if let Some(o) = st.as_object_mut() {
                o.remove("history");
                o.remove("days");
            }
            Ok(out(
                &json!({
                    "sent": a.action, "lastClock": clock, "state": st,
                    "note": if matches!(a.action.as_str(), "seek" | "day") {
                        "seek/day is a rebuild queued on the server and can take minutes; while it runs sw_replay_state has `loading` {day, to} and the clock stays at the old time; it is done when `loading` is null"
                    } else { "" },
                }),
                None,
            ))
        }
        .await;
        self.log_action("sw_replay_control", &args, &result);
        result
    }

    #[tool(
        description = "WRITES the live app: replaces a synced settings namespace (settings.set). Every client (web, desktop, phone) and the server's own followers (detectors, tradingAccount, favorites, alerts rules) read it at once. Logged."
    )]
    async fn sw_settings_set(
        &self,
        Parameters(a): Parameters<SettingsSetArgs>,
    ) -> Result<String, String> {
        let op = new_op_id();
        let args = json!({ "ns": a.ns, "value": a.value, "if_absent": a.if_absent });
        let frame = wire::settings_set(&a.ns, a.value, &op, a.if_absent.unwrap_or(false));
        self.settings_write("sw_settings_set", args, &a.ns, op, frame)
            .await
    }

    #[tool(
        description = "WRITES the live app: sets/removes entries of an object-valued synced settings namespace (settings.patch, e.g. drawings:<SYMBOL>). Seen by every client at once. Logged."
    )]
    async fn sw_settings_patch(
        &self,
        Parameters(a): Parameters<SettingsPatchArgs>,
    ) -> Result<String, String> {
        let op = new_op_id();
        let args = json!({ "ns": a.ns, "set": a.set, "remove": a.remove });
        let frame = wire::settings_patch(
            &a.ns,
            a.set.unwrap_or_default(),
            a.remove.unwrap_or_default(),
            &op,
        );
        self.settings_write("sw_settings_patch", args, &a.ns, op, frame)
            .await
    }

    #[tool(
        description = "WRITES a paper order (order.place). mode live = the live paper account (simulator, or the owner's Alpaca PAPER account when tradingAccount says so; shows in the owner's app); mode replay = the practice simulator. The simulator is cash only (account.buyingPower), charges the spread and fills at most the shares each print traded, so a big order fills over time. Never real money. Logged."
    )]
    async fn sw_order_place(
        &self,
        Parameters(mut a): Parameters<OrderPlaceArgs>,
    ) -> Result<String, String> {
        let mode = src(a.mode);
        // Named when the caller did not, so the answer can be told from any other state.
        a.order
            .client_order_id
            .get_or_insert_with(|| format!("mcp-{}", chrono::Utc::now().timestamp_micros()));
        let args = serde_json::to_value(json!({
            "symbol": a.order.symbol, "side": a.order.side, "order_type": a.order.order_type, "qty": a.order.qty,
            "limit_price": a.order.limit_price, "stop_price": a.order.stop_price,
            "take_profit": a.order.take_profit, "stop_loss": a.order.stop_loss,
            "client_order_id": a.order.client_order_id,
        }))
        .unwrap_or_default();
        self.paper_write("sw_order_place", args, mode, wire::order_place(&a.order))
            .await
    }

    #[tool(
        description = "WRITES: modifies an open paper order (order.modify). mode live|replay as for sw_order_place. Logged."
    )]
    async fn sw_order_modify(
        &self,
        Parameters(a): Parameters<OrderModifyArgs>,
    ) -> Result<String, String> {
        let args = json!({ "id": a.id, "qty": a.qty, "limit_price": a.limit_price, "stop_price": a.stop_price });
        let frame = wire::order_modify(&a.id, a.qty, a.limit_price, a.stop_price);
        self.paper_write("sw_order_modify", args, src(a.mode), Ok(frame))
            .await
    }

    #[tool(
        description = "WRITES: cancels an open paper order (order.cancel). mode live|replay. Logged."
    )]
    async fn sw_order_cancel(
        &self,
        Parameters(a): Parameters<OrderCancelArgs>,
    ) -> Result<String, String> {
        let args = json!({ "id": a.id });
        self.paper_write(
            "sw_order_cancel",
            args,
            src(a.mode),
            Ok(wire::order_cancel(&a.id)),
        )
        .await
    }

    #[tool(
        description = "WRITES: resets a market's simulated paper account (paper.reset): positions and orders cleared. The Alpaca paper route refuses it (not_supported). mode live|replay. Logged."
    )]
    async fn sw_paper_reset(
        &self,
        Parameters(a): Parameters<PaperResetArgs>,
    ) -> Result<String, String> {
        self.paper_write(
            "sw_paper_reset",
            json!({}),
            src(a.mode),
            Ok(wire::paper_reset()),
        )
        .await
    }

    #[tool(
        description = "WRITES the owner's PHONE notifications: registers an Expo push token with its opt-in switches (push.register). The server pushes alerts to it from then on. Logged (token redacted)."
    )]
    async fn sw_push_register(
        &self,
        Parameters(a): Parameters<PushRegisterArgs>,
    ) -> Result<String, String> {
        let args = json!({ "token": a.token, "platform": a.platform, "name": a.name, "switches": a.switches });
        let result = async {
            let frame = wire::push_register(
                &a.token,
                a.platform.as_deref(),
                a.name.as_deref(),
                a.switches.as_ref(),
            )?;
            let got = self
                .write(Mode::Live, frame, Duration::from_secs(3), |f| {
                    wire::frame_type(f) == "error"
                })
                .await?;
            let errs = errors_in(&got);
            if !errs.is_empty() {
                return Err(out(&json!({ "refused": errs }), None));
            }
            let status = got
                .iter()
                .rev()
                .find(|f| wire::frame_type(f) == "alerts.status");
            Ok(out(
                &json!({ "registered": true, "alertsStatus": status }),
                None,
            ))
        }
        .await;
        self.log_action("sw_push_register", &args, &result);
        result
    }

    #[tool(
        description = "WRITES the owner's PHONE notifications: removes an Expo push token (push.unregister); that phone stops getting pushes. Logged (token redacted)."
    )]
    async fn sw_push_unregister(
        &self,
        Parameters(a): Parameters<PushUnregisterArgs>,
    ) -> Result<String, String> {
        let args = json!({ "token": a.token });
        let result = async {
            let got = self
                .write(
                    Mode::Live,
                    wire::push_unregister(&a.token),
                    Duration::from_secs(3),
                    |f| wire::frame_type(f) == "error",
                )
                .await?;
            let errs = errors_in(&got);
            if !errs.is_empty() {
                return Err(out(&json!({ "refused": errs }), None));
            }
            let status = got
                .iter()
                .rev()
                .find(|f| wire::frame_type(f) == "alerts.status");
            Ok(out(
                &json!({ "unregistered": true, "alertsStatus": status }),
                None,
            ))
        }
        .await;
        self.log_action("sw_push_unregister", &args, &result);
        result
    }

    #[tool(
        description = "WRITES: opts this MCP connection in as a desktop showing Runners/halt notifications (runners.notify), for `seconds` (max 120), and returns the runners.notice / practice.notice frames it got. Per connection: ends when the call does. Logged."
    )]
    async fn sw_runners_notify(
        &self,
        Parameters(a): Parameters<RunnersNotifyArgs>,
    ) -> Result<String, String> {
        let mode = src(a.mode);
        let secs = a.seconds.unwrap_or(30).clamp(1, WATCH_MAX_SECS);
        let args = json!({ "mode": mode.as_str(), "enabled": a.enabled, "kinds": a.kinds, "seconds": secs });
        let result = async {
            let frame = wire::runners_notify(a.enabled.unwrap_or(true), a.kinds.as_ref())?;
            let got = self.write(mode, frame, Duration::from_secs(secs), |_| false).await?;
            let notices: Vec<Value> = got
                .iter()
                .filter(|f| matches!(wire::frame_type(f), "runners.notice" | "practice.notice" | "error"))
                .cloned()
                .collect();
            Ok(out(
                &json!({ "seconds": secs, "count": notices.len(), "frames": shrink::shrink(&Value::Array(notices), Limits { items: 20, ..Limits::default() }) }),
                None,
            ))
        }
        .await;
        self.log_action("sw_runners_notify", &args, &result);
        result
    }
}

fn iso(t: &Value) -> Value {
    shrink::iso(t)
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "stockwatcher",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn tools(level: Level) -> Tools {
        let cfg = Config {
            base: "http://127.0.0.1:9".into(),
            token: None,
            level,
            log_path: std::env::temp_dir().join("sw-mcp-test-actions.log"),
        };
        Tools::new(Client::new(cfg).unwrap())
    }

    #[test]
    fn a_rejected_order_is_not_reported_as_accepted() {
        let state = json!({ "orders": [
            { "id": "o-1", "clientOrderId": "a", "symbol": "MSAI", "status": "open" },
            { "id": "o-2", "clientOrderId": "b", "symbol": "MSAI", "status": "rejected", "rejectReason": "bad_bracket" },
        ]});
        let why = |args: Value| reject_reason(&state, &args);
        assert_eq!(
            why(json!({ "client_order_id": "a", "symbol": "MSAI" })),
            None
        );
        let bad = Some("bad_bracket".to_string());
        assert_eq!(
            why(json!({ "client_order_id": "b", "symbol": "MSAI" })),
            bad
        );
        assert_eq!(why(json!({ "symbol": "MSAI" })), bad);
        assert_eq!(why(json!({ "id": "o-1" })), None);
        assert_eq!(why(json!({})), None);
    }

    #[test]
    fn every_routed_tool_has_a_level() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let all = tools(Level::Full).tool_names();
        for n in &all {
            assert!(
                level_of(n).is_some(),
                "{n} is routed but missing from LEVELS"
            );
        }
        assert_eq!(
            all.len(),
            LEVELS.len(),
            "LEVELS names a tool that is not routed"
        );
    }

    #[test]
    fn levels_gate_the_list() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        for level in [Level::Read, Level::Replay, Level::Full] {
            let names = tools(level).tool_names();
            for (n, need) in LEVELS {
                assert_eq!(
                    names.iter().any(|x| x == n),
                    *need <= level,
                    "{n} at {level:?}"
                );
            }
        }
        let read = tools(Level::Read).tool_names();
        assert!(read.contains(&"sw_watch".to_string()));
        assert!(!read.contains(&"sw_replay_control".to_string()));
        assert!(
            !tools(Level::Replay)
                .tool_names()
                .contains(&"sw_order_place".to_string())
        );
    }

    #[test]
    fn an_order_names_its_ticker_or_is_looked_up() {
        let state = r#"{"paperState":{"orders":[{"id":"o-3","symbol":"MSAI"}]}}"#;
        let of = |args: Value| order_symbol(&args, state);
        assert_eq!(of(json!({"symbol": "msai"})).as_deref(), Some("MSAI"));
        assert_eq!(of(json!({"id": "o-3"})).as_deref(), Some("MSAI"));
        assert_eq!(of(json!({"id": "o-9"})), None);
        assert_eq!(of(json!({})), None);
    }

    #[test]
    fn write_tools_say_so() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let t = tools(Level::Full);
        for tool in t.tool_router.list_all() {
            if level_of(&tool.name) == Some(Level::Full) {
                let d = tool.description.as_deref().unwrap_or("");
                assert!(d.starts_with("WRITES"), "{} must say it writes", tool.name);
            }
        }
    }

    #[test]
    fn redaction_keeps_push_tokens_out_of_the_log() {
        let a = redact(&json!({ "token": "ExponentPushToken[abcdefghijklmnopqrstuvwxyz]" }));
        assert!(!a["token"].as_str().unwrap().contains("uvwxyz"));
    }
}
