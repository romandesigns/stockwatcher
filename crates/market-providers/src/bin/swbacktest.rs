//! `swbacktest`: runs any strategy's signals through the house backtest
//! ([`market_providers::backtest`]), the same entry, exit, cost and verdict the scorecard uses.
//!
//! ```text
//! swbacktest --archive DIR --signals FILE.jsonl [--trades OUT.jsonl]
//!            [--delay-s 5] [--target 10] [--stop 5] [--window-min 30]
//! ```
//!
//! A signal is one JSON line: `{"symbol": "PMAX", "at_ns": 1797950135000000000, "spread_bp": 87,
//! "setup": "my-rule"}`. `setup` (default `all`) groups the report; `day` (`YYYY-MM-DD`, default the
//! ET date of `at_ns`) names the archive day. Without `spread_bp` a trade is counted as `no_quote`
//! and has no result: the command never invents a cost.
//!
//! The archive is a folder of `<day>/<symbol>.swa`: the server's, or a research tape. The report
//! goes to stdout as JSON; `--trades` writes one line per signal so a result can be checked.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::America::New_York;
use market_archive::reader::SymbolReader;
use market_events::MarketEvent;
use market_providers::backtest::{self, DayResult, Fill, Plan};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
struct Signal {
    symbol: String,
    at_ns: i64,
    spread_bp: Option<f64>,
    setup: Option<String>,
    day: Option<NaiveDate>,
}

impl Signal {
    fn day(&self) -> NaiveDate {
        self.day.unwrap_or_else(|| {
            DateTime::<Utc>::from_timestamp_nanos(self.at_ns)
                .with_timezone(&New_York)
                .date_naive()
        })
    }
}

/// The prints that move the price, in time order. An unreadable or missing file is an error, not
/// an empty day: silence would count its signals as halts.
fn prints(path: &Path) -> Result<Vec<(i64, f64)>, String> {
    let at = |e: String| format!("{}: {e}", path.display());
    let reader = SymbolReader::open(path).map_err(|e| at(e.to_string()))?;
    let mut out = Vec::new();
    for rec in reader {
        if let MarketEvent::Trade(t) = rec.map_err(|e| at(e.to_string()))?.event
            && !matches!(t.update.as_deref(), Some("canceled" | "incorrect"))
            && t.effect().updates_ohlc
        {
            out.push((t.event_ts.nanos(), t.price.to_f64()));
        }
    }
    out.sort_by_key(|p| p.0);
    Ok(out)
}

struct Args {
    archive: PathBuf,
    signals: PathBuf,
    trades: Option<PathBuf>,
    plan: Plan,
}

fn args() -> Result<Args, String> {
    let mut m: HashMap<String, String> = HashMap::new();
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let v = it.next().ok_or(format!("{k} needs a value"))?;
        m.insert(k, v);
    }
    fn num<T: std::str::FromStr>(
        m: &mut HashMap<String, String>,
        k: &str,
        d: T,
    ) -> Result<T, String> {
        m.remove(k).map_or(Ok(d), |v| {
            v.parse().map_err(|_| format!("{k}: not a number"))
        })
    }
    let d = Plan::default();
    let plan = Plan {
        delay_s: num(&mut m, "--delay-s", d.delay_s)?,
        target_pct: num(&mut m, "--target", d.target_pct)?,
        stop_pct: num(&mut m, "--stop", d.stop_pct)?,
        window_min: num(&mut m, "--window-min", d.window_min)?,
    };
    if plan.delay_s < 0 || plan.window_min <= 0 || !(plan.target_pct > 0.0 && plan.stop_pct > 0.0) {
        return Err("the plan's numbers must be above zero".into());
    }
    let mut path = |k: &str| m.remove(k).map(PathBuf::from);
    let out = Args {
        archive: path("--archive").ok_or("--archive is needed")?,
        signals: path("--signals").ok_or("--signals is needed")?,
        trades: path("--trades"),
        plan,
    };
    match m.keys().next() {
        Some(k) => Err(format!("unknown option {k}")),
        None => Ok(out),
    }
}

fn run() -> Result<(), String> {
    let a = args()?;
    let text = std::fs::read_to_string(&a.signals).map_err(|e| e.to_string())?;
    let signals: Vec<Signal> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("signal line {}: {e}", i + 1)))
        .collect::<Result<_, _>>()?;
    let mut by_file: BTreeMap<(NaiveDate, &str), Vec<usize>> = BTreeMap::new();
    for (i, s) in signals.iter().enumerate() {
        if !market_archive::valid_symbol(&s.symbol) {
            return Err(format!("not a symbol: {:?}", s.symbol));
        }
        by_file.entry((s.day(), &s.symbol)).or_default().push(i);
    }
    // One symbol-day per worker at a time, so memory stays at a few files' prints.
    let files: Vec<_> = by_file.into_iter().collect();
    let next = AtomicUsize::new(0);
    let fills: Mutex<Vec<Option<Fill>>> = Mutex::new(vec![None; signals.len()]);
    let missing: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(1, 12));
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| {
                while let Some(((day, symbol), idx)) =
                    files.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let path = a
                        .archive
                        .join(day.to_string())
                        .join(format!("{symbol}.swa"));
                    match prints(&path) {
                        Ok(p) => {
                            let done: Vec<_> = idx
                                .iter()
                                .map(|&i| (i, backtest::simulate(&p, signals[i].at_ns, &a.plan)))
                                .collect();
                            let mut f = fills.lock().unwrap();
                            for (i, x) in done {
                                f[i] = x;
                            }
                        }
                        Err(e) => missing.lock().unwrap().push(e),
                    }
                }
            });
        }
    });
    let (fills, mut missing) = (fills.into_inner().unwrap(), missing.into_inner().unwrap());
    if !missing.is_empty() {
        missing.sort();
        return Err(format!(
            "{} symbol-days have no readable tape, so the result would be partial. First: {}",
            missing.len(),
            missing[0]
        ));
    }
    let mut setups: BTreeMap<&str, BTreeMap<NaiveDate, DayResult>> = BTreeMap::new();
    for (s, f) in signals.iter().zip(&fills) {
        setups
            .entry(s.setup.as_deref().unwrap_or("all"))
            .or_default()
            .entry(s.day())
            .or_default()
            .add(f.as_ref(), s.spread_bp);
    }
    if let Some(p) = &a.trades {
        let mut w = std::io::BufWriter::new(std::fs::File::create(p).map_err(|e| e.to_string())?);
        for (s, f) in signals.iter().zip(&fills) {
            let net = f
                .zip(s.spread_bp)
                .map(|(f, bp)| backtest::net_pct(f.gross_pct, bp));
            let line = serde_json::json!({
                "symbol": s.symbol, "at_ns": s.at_ns, "setup": s.setup, "spread_bp": s.spread_bp,
                "trade": f, "net_pct": net,
            });
            writeln!(w, "{line}").map_err(|e| e.to_string())?;
        }
        w.flush().map_err(|e| e.to_string())?;
    }
    let setups: BTreeMap<_, _> = setups
        .iter()
        .map(|(k, d)| (*k, backtest::evidence(d)))
        .collect();
    let report = serde_json::json!({
        "plan": a.plan, "house_plan": a.plan == Plan::default(),
        "forward_from": backtest::FORWARD_FROM, "signals": signals.len(), "setups": setups,
    });
    println!("{report:#}");
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("swbacktest: {e}");
        std::process::exit(1);
    }
}
