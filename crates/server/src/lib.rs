/// Benches only (`--features bench-mimalloc`): tests otherwise run on the system allocator,
/// so an ingest bench would measure glibc's malloc instead of the server's mimalloc
/// (src/main.rs): on the 2026-11-25 close that alone was a third of the apply time.
#[cfg(all(test, feature = "bench-mimalloc"))]
#[global_allocator]
static BENCH_ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod admit;
pub mod ai;
pub mod alerts;
pub mod api;
pub mod auth;
pub mod auto_zones;
pub mod bgood;
pub mod c4_live;
pub mod chart_context;
pub mod chart_flow;
pub mod config;
pub mod context;
pub mod cue_notices;
pub mod daily_chart;
pub mod day_line;
pub mod days;
pub mod detection;
pub mod early_climb;
pub mod evidence;
pub mod favorites;
pub mod gap_ctx;
pub mod history;
pub mod hod;
pub mod indicators;
pub mod insights;
pub mod lanes;
pub mod latency;
pub mod level_odds;
pub mod lstack;
pub mod market;
pub mod movers;
pub mod mp5_gate;
pub mod n1_live;
pub mod notice_memory;
pub mod notices;
pub mod observe;
pub mod oplog;
pub mod opportunity;
pub mod pending;
pub mod practice;
pub mod practice_state;
pub mod pressure;
pub mod prev_highs;
pub mod prewatch;
pub mod prior_sessions;
pub mod profile_frames;
pub mod quote_search;
pub mod quotes;
pub mod readiness;
#[cfg(test)]
mod relay_model;
pub mod replay_alerts;
pub mod rocket;
#[cfg(test)]
mod ross_audit;
pub mod rw2_live;
pub mod settings;
pub mod shadow;
pub mod signin;
pub mod spread;
pub mod symbols;
pub mod tape;
pub mod time_marks;
pub mod trade_log;
pub mod trade_review;
pub mod trading;
pub mod watchdog;
pub mod wire_compact;
pub mod wire_traffic;
pub mod wires;
pub mod ws;
pub mod xfloat_live;
pub mod xhalt_live;
pub mod zones;

use std::path::Path;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::watch;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

pub use config::Config;
pub use market::{Market, MarketConfig, Markets, Source};
pub use settings::Settings;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Set by build.rs from the GIT_SHA build env ("unknown" for local builds).
pub const COMMIT: &str = env!("STOCKWATCHER_COMMIT");

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    api_token: Option<String>,
    markets: Markets,
    /// Synced settings and drawings (settings.rs). Independent of the market: a seek or a day
    /// switch rebuilds the market, never this.
    settings: Settings,
    /// Price alerts on the live market (crate::alerts); idle in tests that do not start them.
    alerts: alerts::Alerts,
    /// Only WebSocket sessions subscribe, so `closed()` resolving means
    /// every session has finished.
    shutdown: watch::Sender<bool>,
    /// Where the notification ledger's day files are (`crate::notices`, `GET /api/notices`);
    /// unset = no ledger (tests, a replay-only server).
    notices_dir: std::sync::OnceLock<std::path::PathBuf>,
    /// The pushed notification log (`crate::notices::NoticeFeed`, `notices.v1`): set at start
    /// with the ledger that feeds it; idle (empty, silent) when never set.
    notice_feed: std::sync::OnceLock<notices::NoticeFeed>,
    insights: std::sync::OnceLock<insights::Insights>,
    sign_in: std::sync::OnceLock<signin::SignIn>,
    trade_review: std::sync::OnceLock<trade_review::TradeReview>,
}

impl AppState {
    /// No market data (an idle market reports `idle`). Used by tests that don't need it.
    pub fn new(api_token: Option<String>) -> Self {
        Self::with_market(
            api_token,
            Market::idle(market_providers::ClockMode::Replay, "idle", None),
        )
    }

    /// A memory-only settings store: nothing written survives the process (tests).
    pub fn with_market(api_token: Option<String>, market: Market) -> Self {
        Self::with_parts(api_token, market, Settings::in_memory())
    }

    /// One market, in the slot its mode says ([`Markets::single`]); tests.
    pub fn with_parts(api_token: Option<String>, market: Market, settings: Settings) -> Self {
        Self::with_markets(api_token, Markets::single(market), settings)
    }

    /// The production constructor: main.rs starts both markets and opens the store under
    /// `DATA_DIR/settings`.
    pub fn with_markets(api_token: Option<String>, markets: Markets, settings: Settings) -> Self {
        Self::with_alerts(api_token, markets, settings, alerts::Alerts::idle())
    }

    /// With the alerts service (main.rs starts it on the live market and the same store).
    pub fn with_alerts(
        api_token: Option<String>,
        markets: Markets,
        settings: Settings,
        alerts: alerts::Alerts,
    ) -> Self {
        Self(Arc::new(Inner {
            api_token,
            markets,
            settings,
            alerts,
            shutdown: watch::Sender::new(false),
            notices_dir: std::sync::OnceLock::new(),
            notice_feed: std::sync::OnceLock::new(),
            insights: std::sync::OnceLock::new(),
            sign_in: std::sync::OnceLock::new(),
            trade_review: std::sync::OnceLock::new(),
        }))
    }

    /// The notification ledger's directory, for the Insights page's log (`crate::notices`). Set
    /// once at start; a second call is ignored.
    pub fn set_notices_dir(&self, dir: std::path::PathBuf) {
        let _ = self.0.notices_dir.set(dir);
    }

    pub fn notices_dir(&self) -> Option<&std::path::Path> {
        self.0.notices_dir.get().map(|p| p.as_path())
    }

    /// The pushed notification log, fed by the ledger (`crate::alerts::ledger::Ledger::with_feed`).
    /// Set once at start, before any connection reads it: after a read it is ignored (the idle
    /// feed that read installed stays).
    pub fn set_notice_feed(&self, feed: notices::NoticeFeed) {
        let _ = self.0.notice_feed.set(feed);
    }

    pub fn notice_feed(&self) -> &notices::NoticeFeed {
        self.0.notice_feed.get_or_init(notices::NoticeFeed::idle)
    }

    /// The Insights ticker page (crate::insights). Without one set, every day is unavailable.
    pub fn set_insights(&self, insights: insights::Insights) {
        let _ = self.0.insights.set(insights);
    }

    pub fn insights(&self) -> &insights::Insights {
        self.0.insights.get_or_init(insights::Insights::idle)
    }

    /// The owner's trade review (crate::trade_review), set once at start.
    pub fn set_trade_review(&self, r: trade_review::TradeReview) {
        let _ = self.0.trade_review.set(r);
    }

    pub fn trade_review(&self) -> &trade_review::TradeReview {
        self.0
            .trade_review
            .get_or_init(|| trade_review::TradeReview::in_memory(self.settings().clone()))
    }

    pub fn alerts(&self) -> &alerts::Alerts {
        &self.0.alerts
    }

    /// The default market (`MARKET_DATA_MODE`).
    pub fn market(&self) -> &Market {
        self.0.markets.get(None)
    }

    /// The market a client asked for (`hello.source`, `?source=`), else the default.
    pub fn market_for(&self, source: Option<Source>) -> &Market {
        self.0.markets.get(source)
    }

    pub fn markets(&self) -> &Markets {
        &self.0.markets
    }

    pub fn settings(&self) -> &Settings {
        &self.0.settings
    }

    pub fn api_token(&self) -> Option<&str> {
        self.0.api_token.as_deref()
    }

    /// Email sign-in (crate::signin), set once at start. Without it only the access token works.
    pub fn set_sign_in(&self, s: signin::SignIn) {
        let _ = self.0.sign_in.set(s);
    }

    pub fn sign_in(&self) -> &signin::SignIn {
        self.0.sign_in.get_or_init(signin::SignIn::off)
    }

    /// Whether a client come in with this token: the access token or a signed-in session.
    /// Everyone may when the server has no access token (local dev).
    pub fn authorized(&self, token: Option<&str>) -> bool {
        let Some(expected) = self.api_token() else {
            return true;
        };
        token.is_some_and(|t| auth::token_matches(expected, t) || self.sign_in().accepts(t))
    }

    pub fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.0.shutdown.subscribe()
    }

    /// Tells every WebSocket session to close, then waits (bounded) until
    /// they have. Upgraded connections aren't covered by axum's graceful
    /// shutdown, so without this they'd be cut mid-frame on exit.
    pub async fn close_sessions(&self, grace: std::time::Duration) {
        self.0.shutdown.send_replace(true);
        let _ = tokio::time::timeout(grace, self.0.shutdown.closed()).await;
    }

    /// Writes out the live market's recording (crate::history): the last step of a clean
    /// shutdown, so a deploy loses none of the day's recorded events.
    pub async fn close_recording(&self, grace: std::time::Duration) {
        self.0.markets.live.close_recording(grace).await;
    }
}

/// Public: the build, and whether each input-driven v2 detector of the live market sends today
/// (`detectors`: id -> `{state: ready | waiting | silent, date, why}`, `crate::readiness`), so a
/// deploy can be checked without a token. Reads only a snapshot behind its own lock, never the
/// core's, so the container healthcheck cannot wait on a busy pass.
///
/// A stalled live ingest (`crate::watchdog`: an item in apply, or a lanes hold waiting, past
/// `INGEST_WATCHDOG_SECS`) is `status: "stalled"` with HTTP 503 and the watchdog's report, so the
/// healthcheck fails at once rather than when the last tokio worker is parked (2026-12-08).
async fn health(State(state): State<AppState>) -> Response {
    let live = &state.markets().live;
    let stall = live.ingest_stall();
    let mut body = json!({
        "status": "ok",
        "version": VERSION,
        "commit": COMMIT,
        "detectors": live.detector_readiness(),
        // Refused quote requests (HTTP 403): spreads and tape marks go missing (crate::spread,
        // "health"); `warning` is set from 5 refusals in the last hour.
        "quotes": crate::spread::quote_health(crate::history::wall_now().0.div_euclid(1_000_000)),
        // From the trade that fired it to the push service, today's alerts (crate::alerts::delay).
        "alert_delay": crate::alerts::delay::health(crate::oplog::now_ms()),
    });
    match stall {
        None => Json(body).into_response(),
        Some(report) => {
            body["status"] = json!("stalled");
            body["ingest_stall"] = report;
            (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
        }
    }
}

async fn version() -> Json<serde_json::Value> {
    Json(json!({ "version": VERSION, "commit": COMMIT }))
}

async fn api_not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response()
}

/// Hashed Vite assets are immutable; everything else (index.html, API) must
/// revalidate so a deploy is picked up on the next load. A missing
/// /assets/* file falls back to index.html, which must NOT be cached as
/// immutable under that URL, hence the content-type check.
async fn cache_headers(req: Request, next: Next) -> Response {
    let hashed_asset = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    let is_html = res
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|ct| ct.as_bytes().starts_with(b"text/html"));
    let value = if hashed_asset && !is_html && res.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static(value));
    res
}

/// Content types for desktop update artifacts, set explicitly rather than
/// trusting mime_guess, which varies across versions for .msi and .sig.
async fn update_content_type(req: Request, next: Next) -> Response {
    let ext = req
        .uri()
        .path()
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    let mut res = next.run(req).await;
    let ct = match ext.as_deref() {
        Some("json") => "application/json",
        Some("exe") => "application/vnd.microsoft.portable-executable",
        Some("msi") => "application/x-msi",
        Some("sig") => "text/plain; charset=utf-8",
        _ => return res,
    };
    if res.status().is_success() {
        res.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    }
    res
}

/// The installed desktop app's page origins (Tauri 2: `http://tauri.localhost` on Windows,
/// `tauri://localhost` on macOS/Linux). Its page is not served from here, so its `/api` calls are
/// cross-origin and the webview needs these headers, including on the preflight that the
/// `Authorization` header triggers. Only these exact origins: a browser page elsewhere still
/// cannot read the API. The socket needs no CORS (the token travels in `hello`).
pub const DESKTOP_ORIGINS: [&str; 3] = [
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
];

fn desktop_cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(
            DESKTOP_ORIGINS.map(HeaderValue::from_static),
        ))
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
}

/// The file whose exclusive lock marks a `DATA_DIR` as in use by a running server.
pub const DATA_LOCK_FILE: &str = ".server.lock";

/// Takes the exclusive lock on `dir/.server.lock`, creating the directory and file as needed, and
/// returns the open file: the lock lasts as long as it does (the server keeps it for its whole
/// life; the OS releases it when the process exits, however it exits).
///
/// Why (2026-10-26): a second server started by mistake inside the live container wrote the same
/// day's live recordings as the running one for about two minutes, and seven symbols' recordings
/// came back with corrupt frames. With this lock a second server against the same data refuses to
/// start before it opens anything. Advisory (flock / LockFileEx): it binds servers, not the
/// archiver or evidence jobs, which write their own files.
pub fn lock_data_dir(dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(DATA_LOCK_FILE);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(std::io::Error::other(format!(
            "another stockwatcher server is using {} (lock held on {}); not starting a second one",
            dir.display(),
            path.display()
        ))),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// `static_dir` holds the built web app; `data_dir` is the persistent
/// volume, whose `updates/` subtree publish-updates.sh fills.
pub fn router(state: AppState, static_dir: &Path, data_dir: &Path) -> Router {
    let protected = Router::new()
        .route("/version", get(version))
        .route("/chart/{symbol}/snapshot", get(api::chart_snapshot))
        .route("/replay/state", get(api::replay_state))
        .route("/replay/alerts", get(api::replay_alerts))
        .route("/paper/trades", get(api::paper_trades))
        .route("/scorecard", get(api::scorecard))
        .route("/trade-check", get(api::trade_check))
        .route("/detection", get(api::detection_snapshot))
        .route("/detection/export", get(api::detection_snapshot))
        .route("/symbols", get(api::symbols))
        .route("/quotes", get(api::quotes))
        .route("/settings", get(api::settings))
        .route("/notices", get(api::notices))
        .route("/insights/ticker", get(api::insights_ticker))
        .route("/review", get(trade_review::get))
        .route("/review/import", post(trade_review::import_report))
        .route("/review/undo", post(trade_review::undo))
        .route("/review/trade", post(trade_review::review))
        .route("/review/rule", post(trade_review::rule))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_bearer,
        ));
    let api = Router::new()
        .route("/health", get(health))
        // Before anyone is signed in, so public; each limits itself (crate::signin).
        .route("/auth", get(signin::methods))
        .route("/auth/start", post(signin::start))
        .route("/auth/verify", post(signin::verify))
        .route("/auth/sign-out", post(signin::sign_out))
        .layer(axum::extract::DefaultBodyLimit::max(4 * 1024))
        .merge(protected)
        .fallback(api_not_found)
        // Outside the auth layer, so a preflight (which carries no token) is answered here.
        .layer(desktop_cors());

    // ServeDir rejects `..` and absolute-path components itself, so a
    // traversal attempt never leaves static_dir; it just gets the SPA shell.
    let spa = ServeDir::new(static_dir).fallback(ServeFile::new(static_dir.join("index.html")));

    // Public and read-only on purpose: the Tauri updater can't send the
    // access token. ServeDir only answers GET/HEAD, never lists a
    // directory, and a missing file is a plain 404 (not the SPA shell, which
    // the updater would try to parse as a manifest).
    let updates = Router::new()
        .fallback_service(
            ServeDir::new(data_dir.join("updates")).append_index_html_on_directories(false),
        )
        .layer(middleware::from_fn(update_content_type));

    Router::new()
        .nest("/api", api)
        .nest("/updates", updates)
        // nest() doesn't match the bare trailing slash; keep it off the SPA.
        .route("/updates/", get(api_not_found))
        .route("/ws", get(ws::upgrade))
        .fallback_service(spa)
        .layer(middleware::from_fn(cache_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
