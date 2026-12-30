//! The past practice trades: every round trip a market's simulator finished, newest
//! [`KEPT`] kept (owner, 2026-12-26: "a table of the different trades placed in the past").
//!
//! The simulated account itself is flat again after every seek, day switch and restart, on purpose
//! (docs/architecture/chart-trading-sim.md): its orders cannot outlive the tape they were matched
//! on. Its *results* can, so they are kept here, outside the broker: nothing that resets the account
//! touches this log, only the owner's own `paper.trades.clear` empties it. A position still open at a reset never became a result and is not a trade.
//!
//! One log and one file per market (`DATA_DIR/paper-trades/replay.json`, `live.json`), so practice
//! on a recorded day never mixes with the live simulator. Alpaca paper trades are Alpaca's and are
//! not logged.
//!
//! A trade is recorded from the ingest path with the paper lock held, so that side only touches
//! memory; a thread of its own writes the file (whole, temp + fsync + rename: at [`KEPT`] trades it
//! is under 150 KB). A crash in the milliseconds between the two loses that one trade, never the
//! file. Clients read `GET /api/paper/trades` and read it again when `paper.state`'s `lastTradeId`
//! moves.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use paper_broker::Side;
use paper_broker::trades::RoundTrip;
use serde::{Deserialize, Serialize};

/// Trades kept per market, newest first to stay. Months of practice, and still one small file and
/// one small response.
pub const KEPT: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// 1, 2, 3, … and never reused: the order trades were made in, which is not the order of their
    /// market times (a replay goes back in time).
    id: u64,
    /// When it was really made, epoch ms (the trip's own times are the replayed day's); 0 in logs
    /// from before 2026-12-27.
    #[serde(default)]
    made_at: i64,
    #[serde(flatten)]
    trip: RoundTrip,
}

/// The file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Log {
    /// The newest id given out.
    last_id: u64,
    /// Oldest first, at most [`KEPT`].
    trades: VecDeque<Entry>,
}

#[derive(Default)]
struct Inner {
    log: Mutex<Log>,
    writer: Mutex<Option<Sender<()>>>,
}

/// Memory only until [`TradeLog::keep_in`].
#[derive(Clone, Default)]
pub struct TradeLog(Arc<Inner>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TradeWire<'a> {
    id: u64,
    symbol: &'a str,
    side: Side,
    qty: i64,
    opened_at: i64,
    closed_at: i64,
    /// Average prices and the result, in dollars.
    entry: f64,
    exit: f64,
    /// After the fee, which is beside it.
    result: f64,
    fee: f64,
    /// When it was really made, epoch ms: what "this week" means to the owner, whose replayed days
    /// are in any order. Absent when the log does not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    made_at: Option<i64>,
}

#[derive(Debug, Serialize)]
struct TotalsWire {
    trades: usize,
    wins: usize,
    losses: usize,
    result: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TradesWire<'a> {
    last_id: u64,
    /// Over exactly the trades listed, so the table always adds up.
    totals: TotalsWire,
    /// Newest first.
    trades: Vec<TradeWire<'a>>,
}

fn dollars(micros: i128) -> f64 {
    micros as f64 / 1e6
}

fn read(file: &Path) -> io::Result<Log> {
    match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Log::default()),
        Err(e) => Err(e),
    }
}

impl TradeLog {
    /// Loads `file` and keeps it up to date from here on. An unreadable file is moved aside
    /// (`*.corrupt`, for a human), never written over: past trades are not worth refusing to
    /// start for, and not worth destroying either.
    pub fn keep_in(&self, file: PathBuf) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let log = match read(&file) {
            Ok(log) => log,
            Err(e) => {
                tracing::warn!(file = %file.display(), error = %e, "past trades unreadable; starting a new log");
                std::fs::rename(&file, file.with_extension("corrupt"))?;
                Log::default()
            }
        };
        *self.0.log.lock().expect("trade log lock") = log;
        let (tx, rx) = channel::<()>();
        let me = self.clone();
        std::thread::Builder::new()
            .name("trade-log".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    // Several trades closed meanwhile: one write holds them all.
                    while rx.try_recv().is_ok() {}
                    if let Err(e) = me.save(&file) {
                        // Still in memory; the next trade's write includes it.
                        tracing::error!(file = %file.display(), error = %e, "past trades not saved");
                    }
                }
            })?;
        *self.0.writer.lock().expect("trade log writer") = Some(tx);
        Ok(())
    }

    fn save(&self, file: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(&*self.0.log.lock().expect("trade log lock"))?;
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return Err(io::Error::other("no such file name"));
        };
        crate::settings::write_atomic(dir, &name.to_string_lossy(), &bytes)
    }

    /// Adds finished round trips. Memory only; the file follows from its own thread.
    pub fn record(&self, trips: Vec<RoundTrip>) {
        if trips.is_empty() {
            return;
        }
        let made_at = crate::observe::wall_now().div_euclid(1_000_000);
        {
            let mut log = self.0.log.lock().expect("trade log lock");
            for trip in trips {
                log.last_id += 1;
                let id = log.last_id;
                log.trades.push_back(Entry { id, made_at, trip });
            }
            while log.trades.len() > KEPT {
                log.trades.pop_front();
            }
        }
        self.save_soon();
    }

    /// Forgets every past trade (`paper.trades.clear`, owner, 2026-12-27: "reset these values").
    /// Takes an id of its own, so `lastTradeId` moves and every client reads the empty list, and
    /// no later trade reuses one a client has seen.
    pub fn clear(&self) {
        self.forget(|_| true);
    }

    /// Forgets the trades closed on the trading day `now` (epoch ms, the market's clock) is in, so
    /// a day practised badly can be done over without losing the others (owner, 2026-12-27).
    pub fn clear_day(&self, now: i64) {
        let day = paper_broker::trading_day(now);
        self.forget(|t| paper_broker::trading_day(t.closed_at) == day);
    }

    fn forget(&self, gone: impl Fn(&RoundTrip) -> bool) {
        {
            let mut log = self.0.log.lock().expect("trade log lock");
            log.trades.retain(|e| !gone(&e.trip));
            log.last_id += 1;
        }
        self.save_soon();
    }

    fn save_soon(&self) {
        if let Some(tx) = &*self.0.writer.lock().expect("trade log writer") {
            let _ = tx.send(());
        }
    }

    pub fn last_id(&self) -> u64 {
        self.0.log.lock().expect("trade log lock").last_id
    }

    /// Every kept trade as `(id, made at, trip)`, oldest first, for the trade review.
    pub fn trips(&self) -> Vec<(u64, i64, RoundTrip)> {
        let log = self.0.log.lock().expect("trade log lock");
        log.trades
            .iter()
            .map(|e| (e.id, e.made_at, e.trip.clone()))
            .collect()
    }

    /// The body of `GET /api/paper/trades`.
    pub fn json(&self) -> serde_json::Value {
        let log = self.0.log.lock().expect("trade log lock");
        let results = || log.trades.iter().map(|e| e.trip.result_micros());
        let trades = log.trades.iter().rev().map(|e| {
            let t = &e.trip;
            let avg = |micros: i64| dollars(micros.into()) / t.qty.max(1) as f64;
            TradeWire {
                id: e.id,
                symbol: &t.symbol,
                side: t.side,
                qty: t.qty,
                opened_at: t.opened_at,
                closed_at: t.closed_at,
                entry: avg(t.entry_micros),
                exit: avg(t.exit_micros),
                result: dollars(t.result_micros().into()),
                fee: dollars(t.fee_micros.into()),
                made_at: (e.made_at > 0).then_some(e.made_at),
            }
        });
        serde_json::to_value(TradesWire {
            last_id: log.last_id,
            totals: TotalsWire {
                trades: log.trades.len(),
                wins: results().filter(|r| *r > 0).count(),
                losses: results().filter(|r| *r < 0).count(),
                result: dollars(results().map(i128::from).sum()),
            },
            trades: trades.collect(),
        })
        .expect("trades serialize")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trip(symbol: &str, side: Side, entry: i64, exit: i64) -> RoundTrip {
        RoundTrip {
            symbol: symbol.into(),
            side,
            qty: 100,
            opened_at: 1_000,
            closed_at: 2_000,
            entry_micros: entry * 1_000_000,
            exit_micros: exit * 1_000_000,
            fee_micros: 0,
        }
    }

    #[test]
    fn clearing_a_day_keeps_the_others_and_moves_the_id() {
        let day = 86_400_000;
        let at = |closed_at| RoundTrip {
            closed_at,
            fee_micros: 1_000_000,
            ..trip("A", Side::Buy, 200, 250)
        };
        let log = TradeLog::default();
        log.record(vec![at(10 * day), at(11 * day), at(11 * day + 60_000)]);
        log.clear_day(11 * day + 3_600_000);
        let j = log.json();
        assert_eq!(
            (j["totals"]["trades"].clone(), j["lastId"].clone()),
            (1.into(), 4.into())
        );
        assert_eq!(j["trades"][0]["closedAt"], 10 * day);
        // The result is after the fee.
        assert_eq!(
            (&j["trades"][0]["fee"], &j["trades"][0]["result"]),
            (&1.0.into(), &49.0.into())
        );
    }

    #[test]
    fn trades_and_totals_are_listed_newest_first() {
        let log = TradeLog::default();
        log.record(vec![trip("A", Side::Buy, 200, 250)]);
        log.record(vec![
            trip("B", Side::Sell, 200, 230),
            trip("C", Side::Buy, 200, 200),
        ]);
        let j = log.json();
        assert_eq!(j["lastId"], 3);
        assert_eq!(j["trades"][0]["symbol"], "C");
        assert_eq!(j["trades"][1]["result"], -30.0);
        assert_eq!(j["trades"][2]["entry"], 2.0);
        assert_eq!(j["trades"][2]["exit"], 2.5);
        // When it was really made, not the replayed day.
        assert!(j["trades"][0]["madeAt"].as_i64().unwrap() > 1_700_000_000_000);
        assert_eq!(
            j["totals"],
            serde_json::json!({"trades": 3, "wins": 1, "losses": 1, "result": 20.0})
        );
    }

    #[test]
    fn the_file_is_read_back_and_ids_go_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("paper-trades").join("replay.json");
        let log = TradeLog::default();
        log.keep_in(file.clone()).unwrap();
        log.record(vec![trip("A", Side::Buy, 200, 250)]);
        // The writer thread's own save, waited for.
        for _ in 0..500 {
            if file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let again = TradeLog::default();
        again.keep_in(file).unwrap();
        assert_eq!(again.json(), log.json());
        again.record(vec![trip("B", Side::Buy, 200, 250)]);
        assert_eq!(again.last_id(), 2);
    }

    #[test]
    fn a_cleared_log_is_empty_moves_the_id_and_stays_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("replay.json");
        let log = TradeLog::default();
        log.keep_in(file.clone()).unwrap();
        log.record(vec![trip("A", Side::Buy, 200, 250)]);
        log.clear();
        let j = log.json();
        assert_eq!(
            (&j["lastId"], &j["trades"]),
            (&2.into(), &serde_json::json!([]))
        );
        assert_eq!(j["totals"]["result"], 0.0);
        // The writer thread's own save, waited for. Calling `save` here would race it for the one
        // temp file they share, and lose on a slow machine.
        for _ in 0..500 {
            if read(&file).is_ok_and(|saved| saved.last_id == 2) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let again = TradeLog::default();
        again.keep_in(file).unwrap();
        assert_eq!(again.json(), j);
        again.record(vec![trip("B", Side::Buy, 200, 250)]);
        assert_eq!(again.last_id(), 3);
    }

    #[test]
    fn only_the_newest_trades_are_kept() {
        let log = TradeLog::default();
        log.record(vec![trip("A", Side::Buy, 1, 2); KEPT + 5]);
        let j = log.json();
        assert_eq!(j["trades"].as_array().unwrap().len(), KEPT);
        assert_eq!(j["trades"][KEPT - 1]["id"], 6);
        assert_eq!(j["totals"]["trades"], KEPT);
    }

    #[test]
    fn a_broken_file_is_set_aside_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("replay.json");
        std::fs::write(&file, "{\"last_id\": 4, \"tra").unwrap();
        let log = TradeLog::default();
        log.keep_in(file.clone()).unwrap();
        assert_eq!(log.last_id(), 0);
        assert!(file.with_extension("corrupt").exists());
    }
}
