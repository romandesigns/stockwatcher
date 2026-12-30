//! The owner's trade review (2026-12-30): "make use of the data for further tracking, evaluation
//! and learning". His real trades come from Robinhood's account activity report, his practice
//! trades from the simulators' own logs ([`crate::trade_log`]). Each finished trade can be reviewed
//! (setup, plan, checklist, habits, one lesson), the results show what earns and what costs, and a
//! lesson can become a rule that every later review asks about.
//!
//! Everything is worked out here (owner rule: Rust computes, clients only render): [`import`] reads
//! the report, [`pair`] matches the fills, [`view`] adds the results. Nothing here trades, connects to
//! a broker or leaves the server.
//!
//! # Did StockWatcher ring?
//!
//! Each trade is looked up in the notification ledger ([`crate::notices`]) of its day: the first
//! notice about that stock that was really SENT to the desk or the phones. A price alert the owner
//! set himself is not one. A day without a ledger (before 2026-10-26, or the server was down) says
//! nothing, which is not the same as "did not ring".
//!
//! # Routes (behind the token like the rest of `/api`)
//!
//! - `GET /api/review?acct=real|practice` → the whole view, see [`view`].
//! - `POST /api/review/import {text, save}` → what the file holds; with `save` it is added, and
//!   `undo` is the ticket for `POST /api/review/undo {ticket}` (the latest import only).
//! - `POST /api/review/trade {acct, id, review}` replaces one trade's review.
//! - `POST /api/review/rule {text}` adds a rule, `{id, on}` takes it off the checklist or back on.
//!
//! # Storage
//!
//! One file, `DATA_DIR/trade-review.json`, written whole (temp + fsync + rename) BEFORE a change is
//! applied or answered. Fills are kept, not trades: pairing runs again over all of them, so an older
//! report added later completes trades that looked unmatched. Every change bumps the synced settings
//! document [`NS`] `{rev}`, which reaches each open client at once; it then reads the view again.

pub mod import;
pub mod pair;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;

use crate::AppState;
use crate::market::Source;
use crate::settings::{Settings, SettingsOp};
use import::Fill;

/// The synced settings document that says the review changed.
pub const NS: &str = "tradeReview";
const FILE: &str = "trade-review.json";
/// Bounds on what one owner can type or upload.
const MAX_TEXT: usize = 500;
const MAX_RULE: usize = 140;
const MAX_RULES: usize = 60;
const MAX_FILLS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Acct {
    Real,
    Practice,
}

impl Acct {
    /// Reviews of both accounts share one map.
    fn key(self, id: &str) -> String {
        match self {
            Acct::Real => format!("r:{id}"),
            Acct::Practice => format!("p:{id}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Review {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// The plan, dollars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
    /// Rule id → whether it was true before buying.
    pub checks: BTreeMap<String, bool>,
    pub habits: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lesson: Option<String>,
    pub done: bool,
}

impl Review {
    /// What a client sent, within bounds; an empty text is no text.
    fn tidy(mut self) -> Self {
        let clip = |s: Option<String>, n: usize| {
            s.map(|s| s.trim().chars().take(n).collect::<String>())
                .filter(|s| !s.is_empty())
        };
        self.setup = clip(self.setup, 40);
        self.lesson = clip(self.lesson, MAX_TEXT);
        let price = |p: Option<f64>| p.filter(|p| p.is_finite() && *p > 0.0);
        self.stop = price(self.stop);
        self.target = price(self.target);
        self.habits = self
            .habits
            .into_iter()
            .filter_map(|h| clip(Some(h), 40))
            .take(20)
            .collect();
        self.checks = self
            .checks
            .into_iter()
            .filter(|(k, _)| k.len() <= 20)
            .take(MAX_RULES)
            .collect();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub text: String,
    pub on: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Book {
    rev: u64,
    /// The real account's, by symbol, days in order.
    fills: BTreeMap<String, Vec<Fill>>,
    reviews: BTreeMap<String, Review>,
    rules: Vec<Rule>,
    /// Ids are never reused: a review keeps answering the rule it was asked.
    last_rule: u64,
}

/// The owner's checklist as agreed on 2026-12-28 ("Checklist v2"), to start from.
const FIRST_RULES: [&str; 5] = [
    "Price is above the 9 EMA, and the 9 is above the 20",
    "MACD is above zero and rising",
    "Price is above VWAP",
    "Price is within 3% of the 9 EMA",
    "Price is above the high of the 9:30 one-minute candle",
];

impl Default for Book {
    fn default() -> Self {
        let rules = FIRST_RULES.iter().zip(1..).map(|(text, n)| Rule {
            id: format!("c{n}"),
            text: (*text).into(),
            on: true,
        });
        Self {
            rev: 0,
            fills: BTreeMap::new(),
            reviews: BTreeMap::new(),
            rules: rules.collect(),
            last_rule: FIRST_RULES.len() as u64,
        }
    }
}

/// The first notice sent about a stock on one day.
#[derive(Clone, Debug, PartialEq)]
pub struct Rang {
    /// Epoch ms.
    pub at: i64,
    /// Dollars.
    pub price: Option<f64>,
    /// The notice's plain name.
    pub kind: String,
}
type DayRang = Arc<HashMap<String, Rang>>;

/// A day's first sent notice per stock; `None` when the day has no ledger.
fn read_rang(dir: &Path, day: NaiveDate) -> Option<DayRang> {
    #[derive(Deserialize)]
    struct Line {
        kind: String,
        #[serde(default)]
        decision: Option<String>,
        #[serde(default)]
        symbol: Option<String>,
        #[serde(default)]
        decided_at: Option<i64>,
        #[serde(default)]
        price: Option<f64>,
        #[serde(default)]
        notice: Option<String>,
    }
    let text = std::fs::read_to_string(crate::notices::day_file(dir, day)).ok()?;
    let mut out: HashMap<String, Rang> = HashMap::new();
    // Read line by line, not through `notices::read_day`: that keeps the day's NEWEST items.
    for l in text.lines() {
        let Ok(l) = serde_json::from_str::<Line>(l) else {
            continue;
        };
        let (Some(symbol), Some(at)) = (l.symbol, l.decided_at) else {
            continue;
        };
        if l.kind != "decision" || l.decision.as_deref() != Some("sent") {
            continue;
        }
        if out.get(&symbol).is_some_and(|r| r.at <= at) {
            continue;
        }
        let kind = crate::notices::kind_label(l.notice.as_deref().unwrap_or("")).to_string();
        out.insert(
            symbol,
            Rang {
                at,
                price: l.price,
                kind,
            },
        );
    }
    Some(Arc::new(out))
}

struct Undo {
    ticket: u64,
    fills: BTreeMap<String, Vec<Fill>>,
}

#[derive(Default)]
struct Store {
    book: Book,
    undo: Option<Undo>,
}

struct Inner {
    file: Option<PathBuf>,
    state: Mutex<Store>,
    settings: Settings,
    /// Finished days only: their files no longer change.
    rang: StdMutex<HashMap<NaiveDate, Option<DayRang>>>,
}

#[derive(Clone)]
pub struct TradeReview(Arc<Inner>);

impl TradeReview {
    /// Memory only (tests, and a server that was given no directory).
    pub fn in_memory(settings: Settings) -> Self {
        Self::with(None, Book::default(), settings)
    }

    fn with(file: Option<PathBuf>, book: Book, settings: Settings) -> Self {
        Self(Arc::new(Inner {
            file,
            state: Mutex::new(Store { book, undo: None }),
            settings,
            rang: StdMutex::default(),
        }))
    }

    /// Loads `dir/trade-review.json`. An unreadable file is moved aside for a human, never written
    /// over: the owner's own words are in it.
    pub fn open(dir: &Path, settings: Settings) -> io::Result<Self> {
        let file = dir.join(FILE);
        let book = match std::fs::read(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Book::default(),
            Err(e) => return Err(e),
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(b) => b,
                Err(e) => {
                    let aside = file.with_extension(format!("corrupt-{}", crate::oplog::now_ms()));
                    tracing::error!(file = %file.display(), error = %e, aside = %aside.display(), "trade review unreadable; moved aside");
                    std::fs::rename(&file, aside)?;
                    Book::default()
                }
            },
        };
        Ok(Self::with(Some(file), book, settings))
    }

    /// Runs one change: written first, then applied and announced. A change that cannot be written
    /// did not happen.
    async fn change<T>(&self, f: impl FnOnce(&mut Book) -> T) -> io::Result<(T, u64)> {
        let mut state = self.0.state.lock().await;
        let mut next = state.book.clone();
        let out = f(&mut next);
        next.rev += 1;
        let rev = next.rev;
        if let Some(file) = self.0.file.clone() {
            let bytes = serde_json::to_vec(&next).expect("a trade review always serializes");
            tokio::task::spawn_blocking(move || {
                let dir = file.parent().expect("a file in DATA_DIR");
                crate::settings::write_atomic(dir, FILE, &bytes)
            })
            .await
            .unwrap_or_else(|e| Err(io::Error::other(e)))
            .inspect_err(|e| tracing::error!(error = %e, "trade review not saved"))?;
        }
        state.book = next;
        drop(state);
        // Only news for the other devices: failing to announce it loses nothing.
        let set = SettingsOp::Set {
            value: json!({ "rev": rev }),
            if_absent: false,
        };
        let _ = self
            .0
            .settings
            .apply(NS, &format!("srv-review-{rev}"), set)
            .await;
        Ok((out, rev))
    }

    fn rang_on(&self, dir: &Path, day: NaiveDate, today: NaiveDate) -> Option<DayRang> {
        if let Some(r) = self.0.rang.lock().expect("rang lock").get(&day) {
            return r.clone();
        }
        let r = read_rang(dir, day);
        // Today's file is still being written, and so may yesterday's last line be at midnight.
        if day < today.pred_opt().unwrap_or(today) {
            let mut cache = self.0.rang.lock().expect("rang lock");
            cache.insert(day, r.clone());
        }
        r
    }
}

fn answer(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": code, "message": message }))).into_response()
}
fn unsaved() -> Response {
    answer(
        StatusCode::INTERNAL_SERVER_ERROR,
        "not_saved",
        "That could not be saved.",
    )
}
fn refused(message: &str) -> Response {
    answer(StatusCode::BAD_REQUEST, "bad_request", message)
}

#[derive(Deserialize)]
pub struct AcctQuery {
    acct: Acct,
}

pub async fn get(State(app): State<AppState>, Query(q): Query<AcctQuery>) -> Response {
    let me = app.trade_review().clone();
    let (book, can_undo) = {
        let s = me.0.state.lock().await;
        (s.book.clone(), s.undo.as_ref().map(|u| u.ticket))
    };
    let practice = [
        ('r', app.market_for(Some(Source::Replay)).trades().trips()),
        ('l', app.market_for(Some(Source::Live)).trades().trips()),
    ];
    let dir = app.notices_dir().map(Path::to_path_buf);
    let today = crate::oplog::et_date_ms(crate::oplog::now_ms());
    // Pairs every fill and may read ledger files: off the async workers.
    let body = tokio::task::spawn_blocking(move || {
        let trades = match q.acct {
            Acct::Real => view::real(pair::pair(&book.fills)),
            Acct::Practice => view::practice(practice),
        };
        let rang = |day| dir.as_deref().and_then(|d| me.rang_on(d, day, today));
        view::view(q.acct, trades, &book.reviews, &book.rules, book.rev, rang)
    })
    .await;
    match body {
        Ok(mut v) => {
            v["undo"] = json!(can_undo);
            Json(v).into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "trade review failed");
            answer(
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed",
                "The trades could not be worked out.",
            )
        }
    }
}

#[derive(Deserialize)]
pub struct ImportBody {
    text: String,
    #[serde(default)]
    save: bool,
}

pub async fn import_report(State(app): State<AppState>, Json(b): Json<ImportBody>) -> Response {
    let me = app.trade_review().clone();
    let Ok(read) = tokio::task::spawn_blocking(move || import::read(&b.text)).await else {
        return refused("That file could not be read.");
    };
    let days = read.fills.iter().map(|(_, f)| f.day);
    let count = |w| read.fills.iter().filter(|(_, f)| f.way == w).count();
    let mut out = json!({
        "kind": read.kind,
        "buys": count(import::Way::Buy), "sells": count(import::Way::Sell),
        "from": days.clone().min(), "to": days.max(),
        "times": read.fills.iter().any(|(_, f)| f.at.is_some()),
        "other": read.other, "options": read.options, "bad": read.bad,
    });
    if !b.save || read.fills.is_empty() {
        return Json(out).into_response();
    }
    let before = me.0.state.lock().await.book.fills.clone();
    if before.values().map(Vec::len).sum::<usize>() + read.fills.len() > MAX_FILLS {
        return refused("That is more trades than this page keeps.");
    }
    let mut by: BTreeMap<String, Vec<Fill>> = BTreeMap::new();
    for (s, f) in read.fills {
        by.entry(s).or_default().push(f);
    }
    let saved = me
        .change(|book| {
            by.iter()
                .map(|(s, add)| pair::merge(book.fills.entry(s.clone()).or_default(), add))
                .sum::<usize>()
        })
        .await;
    let Ok((added, rev)) = saved else {
        return unsaved();
    };
    if added > 0 {
        let undo = Undo {
            ticket: rev,
            fills: before,
        };
        me.0.state.lock().await.undo = Some(undo);
        out["undo"] = json!(rev);
    }
    out["added"] = json!(added);
    Json(out).into_response()
}

#[derive(Deserialize)]
pub struct UndoBody {
    ticket: u64,
}

pub async fn undo(State(app): State<AppState>, Json(b): Json<UndoBody>) -> Response {
    let me = app.trade_review();
    let fills = {
        let mut s = me.0.state.lock().await;
        match s.undo.take_if(|u| u.ticket == b.ticket) {
            Some(u) => u.fills,
            None => return refused("That import can no longer be undone."),
        }
    };
    // Reviews stay: added again, the trades find theirs.
    match me.change(|book| book.fills = fills).await {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(_) => unsaved(),
    }
}

#[derive(Deserialize)]
pub struct TradeBody {
    acct: Acct,
    id: String,
    review: Review,
}

pub async fn review(State(app): State<AppState>, Json(b): Json<TradeBody>) -> Response {
    if b.id.is_empty() || b.id.len() > 40 {
        return refused("No such trade.");
    }
    let (key, review) = (b.acct.key(&b.id), b.review.tidy());
    let set = |book: &mut Book| {
        if review == Review::default() {
            book.reviews.remove(&key);
        } else {
            book.reviews.insert(key, review);
        }
    };
    match app.trade_review().change(set).await {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(_) => unsaved(),
    }
}

#[derive(Deserialize)]
pub struct RuleBody {
    id: Option<String>,
    text: Option<String>,
    on: Option<bool>,
}

pub async fn rule(State(app): State<AppState>, Json(b): Json<RuleBody>) -> Response {
    let text = b
        .text
        .map(|t| t.trim().chars().take(MAX_RULE).collect::<String>());
    let set = |book: &mut Book| -> Result<(), &'static str> {
        if let (Some(id), Some(on)) = (&b.id, b.on) {
            let r = book.rules.iter_mut().find(|r| r.id == *id);
            r.ok_or("No such rule.")?.on = on;
            return Ok(());
        }
        let text = text
            .filter(|t| !t.is_empty())
            .ok_or("Write the rule first.")?;
        // The same words again put that rule back on.
        if let Some(r) = book.rules.iter_mut().find(|r| r.text == text) {
            r.on = true;
            return Ok(());
        }
        if book.rules.len() >= MAX_RULES {
            return Err("That is more rules than a checklist can hold.");
        }
        book.last_rule += 1;
        book.rules.push(Rule {
            id: format!("c{}", book.last_rule),
            text,
            on: true,
        });
        Ok(())
    };
    match app.trade_review().change(set).await {
        Ok((Ok(()), _)) => Json(json!({ "ok": true })).into_response(),
        Ok((Err(why), _)) => refused(why),
        Err(_) => unsaved(),
    }
}

#[cfg(test)]
mod tests;
