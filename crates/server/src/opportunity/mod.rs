//! **Opportunities** (owner, 2026-12-26: "a short Opportunities list, separate from the alerts"):
//! the stocks an alert fired on that can also be traded at a reasonable cost, each with the price
//! to wait for, and a pretend trade for every one that reached it. The rule is `dip-1`
//! ([`market_providers::dip`]); the trade is the one the nightly scorecard judges every alert by
//! ([`market_providers::backtest`]). It is a list to look at: **nothing here rings, pushes or
//! places an order**.
//!
//! # What it is worth
//!
//! On the month before it was written the rule lost ([`dip::STUDY`]). The snapshot carries that
//! number, so no client can show the list without it, and each entry is written to the notices
//! ledger as kind `dip-1` so that the nightly scorecard keeps its record on new days.
//!
//! # How it runs
//!
//! [`Desk`] sits beside the market's core, never under its lock. Notices arrive by `try_send`
//! ([`Desk::offer`]); one task per market ([`spawn`]) checks each stock's last five minutes of
//! trading, then asks for its quote. While that answer is on its way the stock is already watched,
//! so a dip in that second is not missed. Prints reach the board only while something is waited
//! on ([`Desk::print`], one atomic load otherwise).
//!
//! Both markets run it, each on its own clock. A replay writes no ledger line, and a seek clears
//! the list (the stock may not have alerted yet at the new time); so does a restart.
//!
//! # Wire
//!
//! `opportunities.subscribe` → `opportunities.snapshot`, again on a change, at most every
//! [`TICK`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use market_providers::backtest::{Fill, Mark, Plan, Running, net_pct};
use market_providers::dip::{self, Dip, Step, Tradable, tradable};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::alerts::ledger::Ledger;
use crate::market::Market;
use crate::notices::typed_frame;
use crate::rocket::Notice;
use crate::spread::QuoteSource;

/// The welcome feature a client checks before sending `opportunities.subscribe`.
pub const FEATURE: &str = "opportunities.v1";

/// How often the list is looked at and, when it changed, sent.
pub const TICK: Duration = Duration::from_millis(500);
/// Notices waiting for the task: a busy open fires a few a second.
const INBOX: usize = 1_024;
/// How long an entry can still be taken: the tested trade must get in within this too.
const AT_ENTRY_NS: i64 = market_providers::backtest::ENTRY_MAX_WAIT_S * 1_000_000_000;
/// Stocks waited on that the snapshot lists, nearest to their buy price first.
const MAX_WAITING: usize = 12;
/// Pretend trades it lists, newest first. The day's totals count all of them.
const MAX_TRADES: usize = 12;

/// One stock waited on.
#[derive(Clone, Debug)]
struct Wait {
    dip: Dip,
    price: f64,
    /// `None` until its quote says it can be traded: watched, but not listed.
    spread_bp: Option<i32>,
    /// It touched its buy price before that answer came.
    touched: Option<(i64, f64)>,
}

/// One pretend trade: bought where the rule says, never by the owner's account.
#[derive(Clone, Debug)]
struct Trade {
    symbol: String,
    at_ns: i64,
    /// The price that touched the buy line.
    touch: f64,
    spread_bp: i32,
    run: Running,
    mark: Mark,
}

/// A touch, to be written down and priced at that moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub symbol: String,
    pub at_ns: i64,
    pub price: f64,
}

#[derive(Debug, Default)]
pub struct Board {
    waits: BTreeMap<String, Wait>,
    trades: Vec<Trade>,
    entries: Vec<Entry>,
    changed: bool,
}

impl Board {
    /// An alert on a stock with enough trading behind it.
    fn alert(&mut self, symbol: &str, at_ns: i64, price: f64, low: Option<f64>) {
        self.waits.entry(symbol.to_owned()).or_insert_with(|| Wait {
            dip: Dip::new(at_ns, price, low),
            price,
            spread_bp: None,
            touched: None,
        });
    }

    /// The quote of the alert at `at_ns` came: `yes` = it can be traded at that spread.
    fn priced(&mut self, symbol: &str, at_ns: i64, yes: Option<i32>) {
        let Some(w) = self.waits.get_mut(symbol) else {
            return;
        };
        match yes {
            Some(bp) => {
                w.dip.again(at_ns);
                w.spread_bp = Some(bp);
                self.changed = true;
                if let Some((ns, price)) = w.touched {
                    self.enter(symbol, ns, price, bp);
                }
            }
            // An earlier alert's yes stands; one that never had one is dropped.
            None if w.spread_bp.is_none() && at_ns == w.dip.alert_ns => {
                self.waits.remove(symbol);
            }
            None => {}
        }
    }

    fn enter(&mut self, symbol: &str, at_ns: i64, price: f64, spread_bp: i32) {
        self.waits.remove(symbol);
        self.trades.push(Trade {
            symbol: symbol.to_owned(),
            at_ns,
            touch: price,
            spread_bp,
            run: Running::new(at_ns, Plan::default()),
            mark: Mark::Waiting,
        });
        self.entries.push(Entry {
            symbol: symbol.to_owned(),
            at_ns,
            price,
        });
        self.changed = true;
    }

    /// The spread at the touch itself, once known: what the trade is charged.
    fn charged(&mut self, e: &Entry, bp: i32) {
        if let Some(t) = self
            .trades
            .iter_mut()
            .find(|t| t.symbol == e.symbol && t.at_ns == e.at_ns)
        {
            t.spread_bp = bp;
            self.changed = true;
        }
    }

    pub fn print(&mut self, symbol: &str, price: f64, ns: i64) {
        for t in self.trades.iter_mut().filter(|t| t.symbol == symbol) {
            if matches!(t.mark, Mark::Waiting | Mark::Open { .. }) {
                t.mark = t.run.print(ns, price);
                self.changed = true;
            }
        }
        let Some(w) = self.waits.get_mut(symbol) else {
            return;
        };
        if w.touched.is_some() {
            return;
        }
        let step = if w.dip.expired(ns) {
            Some(Step::Failed)
        } else {
            w.dip.print(ns, price)
        };
        w.price = price;
        self.changed |= w.spread_bp.is_some();
        match (step, w.spread_bp) {
            (Some(Step::Entry), Some(bp)) => self.enter(symbol, ns, price, bp),
            (Some(Step::Entry), None) => w.touched = Some((ns, price)),
            (Some(Step::Failed), _) => {
                self.waits.remove(symbol);
            }
            (None, _) => {}
        }
    }

    /// What ends without a print.
    fn tick(&mut self, now: i64) {
        let n = self.waits.len();
        self.waits.retain(|_, w| !w.dip.expired(now));
        self.changed |= self.waits.len() != n;
        for t in &mut self.trades {
            if matches!(t.mark, Mark::Waiting | Mark::Open { .. }) {
                let mark = t.run.at(now);
                self.changed |= mark != t.mark;
                t.mark = mark;
            }
            // Leaving "at the entry" is a change too, though nothing about the trade moved.
            let left = now - t.at_ns - AT_ENTRY_NS;
            self.changed |= (0..2 * TICK.as_nanos() as i64).contains(&left);
        }
    }

    /// Something still needs the prints.
    fn active(&self) -> bool {
        !self.waits.is_empty()
            || self
                .trades
                .iter()
                .any(|t| matches!(t.mark, Mark::Waiting | Mark::Open { .. }))
    }

    pub fn snapshot(&self, now: i64) -> Value {
        let plan = Plan::default();
        let mut waiting: Vec<(f64, Value)> = self
            .waits
            .iter()
            .filter_map(|(s, w)| {
                let (bp, buy) = (w.spread_bp?, w.dip.buy()?);
                let away = (w.price / buy - 1.0) * 100.0;
                Some((
                    away,
                    json!({
                        "symbol": s, "at": ms(w.dip.last_alert_ns), "price": w.price,
                        "buy": tick(buy), "awayPct": round(away, 1),
                        // 0 at the high, 1 at the buy price.
                        "near": round(((w.dip.high - w.price) / (w.dip.high - buy)).clamp(0.0, 1.0), 2),
                        "upPct": round((w.dip.high / w.dip.base - 1.0) * 100.0, 1),
                        "spreadBp": bp,
                    }),
                ))
            })
            .collect();
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        waiting.truncate(MAX_WAITING);
        let done: Vec<f64> = self.trades.iter().filter_map(Trade::net).collect();
        json!({
            "now": ms(now),
            "rule": {
                "id": dip::ID, "targetPct": plan.target_pct, "stopPct": plan.stop_pct,
                "windowMin": plan.window_min, "maxSpreadBp": dip::MAX_SPREAD_BP,
                "minDollars5m": dip::MIN_DOLLARS_5M,
            },
            "study": {
                "from": dip::STUDY.from, "to": dip::STUDY.to, "trades": dip::STUDY.trades,
                "wins": dip::STUDY.wins, "netPct": dip::STUDY.net_pct,
                "lowPct": dip::STUDY.low_pct, "highPct": dip::STUDY.high_pct,
            },
            "waiting": waiting.into_iter().map(|w| w.1).collect::<Vec<_>>(),
            "trades": self.trades.iter().rev().take(MAX_TRADES).map(|t| t.wire(now, &plan)).collect::<Vec<_>>(),
            "today": {
                "trades": done.len(),
                "wins": done.iter().filter(|n| **n > 0.0).count(),
                "netPct": (!done.is_empty())
                    .then(|| round(done.iter().sum::<f64>() / done.len() as f64, 2)),
            },
        })
    }
}

impl Board {
    /// The list as sent: `type` first, as the clients' frame routing expects.
    fn frame(&self, now: i64) -> String {
        typed_frame("opportunities.snapshot", self.snapshot(now))
    }
}

impl Trade {
    /// The result after its spread, once it has one.
    fn net(&self) -> Option<f64> {
        match &self.mark {
            Mark::Done(f) => Some(self.after_costs(f)),
            _ => None,
        }
    }

    fn after_costs(&self, f: &Fill) -> f64 {
        net_pct(f.gross_pct, f64::from(self.spread_bp))
    }

    fn wire(&self, now: i64, plan: &Plan) -> Value {
        let entry = match &self.mark {
            Mark::Open { entry, .. } => *entry,
            Mark::Done(f) => f.entry,
            _ => self.touch,
        };
        let (state, price, net, how) = match &self.mark {
            Mark::NoEntry => ("missed", self.touch, None, None),
            Mark::Done(f) => ("done", f.exit, self.net(), Some(json!(f.how))),
            m => {
                let price = match m {
                    Mark::Open { price, .. } => *price,
                    _ => self.touch,
                };
                let state = if now <= self.at_ns + AT_ENTRY_NS {
                    "entry"
                } else {
                    "running"
                };
                let made = net_pct((price / entry - 1.0) * 100.0, f64::from(self.spread_bp));
                (state, price, Some(made), None)
            }
        };
        json!({
            "symbol": self.symbol, "at": ms(self.at_ns), "state": state, "buy": tick(entry),
            "price": price, "stop": tick(entry * (1.0 - plan.stop_pct / 100.0)),
            "target": tick(entry * (1.0 + plan.target_pct / 100.0)),
            "spreadBp": self.spread_bp, "netPct": net.map(|n| round(n, 2)), "how": how,
        })
    }
}

fn ms(ns: i64) -> i64 {
    ns.div_euclid(1_000_000)
}

fn round(x: f64, dp: i32) -> f64 {
    let m = 10f64.powi(dp);
    (x * m).round() / m
}

/// A computed price on the grid it could trade at.
fn tick(p: f64) -> f64 {
    round(p, if p >= 1.0 { 2 } else { 4 })
}

/// One notice the task still has to look at.
struct Ask {
    symbol: String,
    at_ns: i64,
    price: f64,
    /// [`Desk::clear`]s so far: an answer from before a seek is about another moment.
    era: u64,
}

/// One market's list (module docs, "How it runs").
#[derive(Default)]
pub struct Desk {
    board: Mutex<Board>,
    active: AtomicBool,
    era: AtomicU64,
    inbox: OnceLock<mpsc::Sender<Ask>>,
    pub(crate) subs: AtomicUsize,
}

impl Desk {
    fn board(&self) -> std::sync::MutexGuard<'_, Board> {
        self.board.lock().expect("opportunity board lock")
    }

    pub fn enabled(&self) -> bool {
        self.inbox.get().is_some()
    }

    /// Notices as the market offers them. Never waits: a full inbox drops them, and the next
    /// alert on the stock brings it back.
    pub fn offer(&self, notices: &[Notice]) {
        let Some(tx) = self.inbox.get() else { return };
        for n in notices {
            let _ = tx.try_send(Ask {
                symbol: n.symbol.clone(),
                at_ns: n.at_ns,
                price: n.price,
                era: self.era.load(Ordering::Relaxed),
            });
        }
    }

    /// One print that moves the price. An atomic load when nothing is waited on.
    pub fn print(&self, symbol: &str, price: f64, ns: i64) {
        if self.active.load(Ordering::Relaxed) {
            self.board().print(symbol, price, ns);
        }
    }

    /// Time went elsewhere: everything on the list belongs to the moment before.
    pub fn clear(&self) {
        let mut b = self.board();
        self.era.fetch_add(1, Ordering::Relaxed);
        *b = Board {
            changed: true,
            ..Board::default()
        };
        self.active.store(false, Ordering::Relaxed);
    }

    pub fn snapshot_frame(&self, now: i64) -> String {
        self.board().frame(now)
    }

    /// Runs `f` on the board unless time went elsewhere since `era`.
    fn at_era(&self, era: u64, f: impl FnOnce(&mut Board)) {
        let mut b = self.board();
        if self.era.load(Ordering::Relaxed) == era {
            f(&mut b);
            self.active.store(b.active(), Ordering::Relaxed);
        }
    }
}

/// Starts `market`'s list. `ledger`: the live market's, for the nightly record.
pub fn spawn(market: &Market, quotes: QuoteSource, ledger: Option<Ledger>) {
    let (tx, mut rx) = mpsc::channel(INBOX);
    let desk = market.opportunities();
    if desk.inbox.set(tx).is_err() {
        return;
    }
    let weak = market.downgrade();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                ask = rx.recv() => {
                    let (Some(ask), Some(market)) = (ask, weak.upgrade()) else { return };
                    look(market, &quotes, ask);
                }
                _ = tick.tick() => {
                    let Some(market) = weak.upgrade() else { return };
                    pass(market, &quotes, ledger.as_ref());
                }
            }
        }
    });
}

/// One alert: enough trading behind it, then its quote.
fn look(market: Market, quotes: &QuoteSource, ask: Ask) {
    if ask.price.is_nan() || ask.price <= 0.0 || market.is_fund(&ask.symbol) {
        return;
    }
    let (dollars, low) = market.dip_facts(&ask.symbol, ask.at_ns);
    // Too thin whatever its quote says: no request spent on it.
    if tradable(Some(0), dollars) != Tradable::Yes {
        return;
    }
    market.opportunities().at_era(ask.era, |b| {
        b.alert(&ask.symbol, ask.at_ns, ask.price, low);
    });
    let quotes = quotes.clone();
    tokio::spawn(async move {
        let bp = quotes.spread_at(&ask.symbol, ask.at_ns).await.bp();
        let yes = bp.filter(|_| tradable(bp, dollars) == Tradable::Yes);
        market
            .opportunities()
            .at_era(ask.era, |b| b.priced(&ask.symbol, ask.at_ns, yes));
    });
}

/// The half-second pass: ends what time ends, prices new entries, sends a changed list.
fn pass(market: Market, quotes: &QuoteSource, ledger: Option<&Ledger>) {
    let now = market.clock_ns();
    let desk = market.opportunities();
    let (entries, frame, era) = {
        let mut b = desk.board();
        b.tick(now);
        desk.active.store(b.active(), Ordering::Relaxed);
        let send = std::mem::take(&mut b.changed) && desk.subs.load(Ordering::Relaxed) > 0;
        (
            std::mem::take(&mut b.entries),
            send.then(|| b.frame(now)),
            desk.era.load(Ordering::Relaxed),
        )
    };
    for e in entries {
        let (quotes, ledger, market) = (quotes.clone(), ledger.cloned(), market.clone());
        tokio::spawn(async move {
            let bp = quotes.spread_at(&e.symbol, e.at_ns).await.bp();
            if let Some(bp) = bp {
                market.opportunities().at_era(era, |b| b.charged(&e, bp));
            }
            if let Some(l) = ledger {
                l.listed(dip::ID, &e.symbol, e.at_ns, e.price, bp);
            }
        });
    }
    if let Some(frame) = frame {
        market.opportunities_publish(frame);
    }
}

#[cfg(test)]
mod tests;
