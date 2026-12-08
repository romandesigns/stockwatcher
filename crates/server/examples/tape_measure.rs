//! RESEARCH ONLY (Layer 2 measurement, 2026-12-08): runs the live tape mark
//! (`stockwatcher_server::tape::score`) over archived alerts, so what was measured is exactly what
//! the screen shows. Never touches a live server or the network.
//!
//! usage: cargo run --release -p stockwatcher-server --example tape_measure -- \
//!            WINDOWS_JSONL ARCHIVE_ROOT OUT_CSV
//!
//! WINDOWS_JSONL: one alert per line, `{"split","day","sym","ns","at_ns","q":[[t,bp,ap,bs,as],..]}`
//! with the NBBO of the 60 s up to `at_ns` as the live request would return it (newest
//! `tape::QUOTE_PAGE`; prices in micro-dollars), written by the measurement's extractor from
//! quotes-5y. The prints come from `ARCHIVE_ROOT/<day>/<SYM>.swa`: every trade that may set a last
//! sale (`Trade::effect().updates_ohlc`) in the 90 s up to `at_ns`, newest `tape::TRADE_PAGE`, as
//! the live request returns them. OUT_CSV: one row per alert, empty fields where there is no mark.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use market_archive::reader::SymbolReader;
use market_events::MarketEvent;
use serde::Deserialize;
use stockwatcher_server::tape::{self, BookQuote, Print};

#[derive(Deserialize)]
struct Win {
    split: String,
    day: String,
    sym: String,
    ns: i64,
    at_ns: i64,
    q: Vec<[i64; 5]>,
}

fn prints_of(root: &Path, day: &str, sym: &str) -> Option<Vec<Print>> {
    let path = root.join(day).join(format!("{sym}.swa"));
    let r = SymbolReader::open(&path).ok()?;
    let mut out = Vec::new();
    for ev in r {
        let Ok(ev) = ev else { break };
        if let MarketEvent::Trade(t) = ev.event
            && t.effect().updates_ohlc
        {
            out.push(Print {
                at_ns: t.event_ts.0,
                price: t.price.to_f64(),
                size: t.size,
            });
        }
    }
    out.sort_by_key(|p| p.at_ns);
    Some(out)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [wins, root, out] = &args[..] else {
        eprintln!("usage: tape_measure WINDOWS_JSONL ARCHIVE_ROOT OUT_CSV");
        std::process::exit(2);
    };
    let root = Path::new(root);
    // Group by symbol-day so each archive file is read once.
    let mut groups: BTreeMap<(String, String), Vec<Win>> = BTreeMap::new();
    for line in BufReader::new(std::fs::File::open(wins).expect("windows")).lines() {
        let line = line.expect("read");
        if line.trim().is_empty() {
            continue;
        }
        let w: Win = serde_json::from_str(&line).expect("window line");
        groups
            .entry((w.day.clone(), w.sym.clone()))
            .or_default()
            .push(w);
    }
    let mut o = BufWriter::new(std::fs::File::create(out).expect("out"));
    writeln!(
        o,
        "split,day,sym,ns,quotes,prints,strength,leans,at_ask,at_bid,book,rate,rate_x,speed,trades"
    )
    .unwrap();
    let (mut n, mut marked, mut no_file) = (0usize, 0usize, 0usize);
    let back = tape::WINDOW_NS + tape::PRIOR_NS;
    for ((day, sym), ws) in &groups {
        let prints = prints_of(root, day, sym);
        if prints.is_none() {
            no_file += ws.len();
        }
        for w in ws {
            n += 1;
            let quotes: Vec<BookQuote> =
                w.q.iter()
                    .map(|r| BookQuote {
                        at_ns: r[0],
                        bid: r[1] as f64 / 1e6,
                        ask: r[2] as f64 / 1e6,
                        bid_size: r[3] as f64,
                        ask_size: r[4] as f64,
                    })
                    .collect();
            // The live trades page: the newest TRADE_PAGE prints of the 90 s up to the alert.
            let win: Vec<Print> = prints
                .as_deref()
                .map(|p| {
                    let lo = p.partition_point(|x| x.at_ns < w.at_ns - back);
                    let hi = p.partition_point(|x| x.at_ns <= w.at_ns);
                    let lo = lo.max(hi.saturating_sub(tape::TRADE_PAGE as usize));
                    p[lo..hi].to_vec()
                })
                .unwrap_or_default();
            let m = prints
                .as_ref()
                .and_then(|_| tape::score(&quotes, &win, w.at_ns));
            let f = |x: Option<f64>| x.map(|v| format!("{v}")).unwrap_or_default();
            match &m {
                Some(m) => {
                    marked += 1;
                    writeln!(
                        o,
                        "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                        w.split,
                        w.day,
                        w.sym,
                        w.ns,
                        quotes.len(),
                        win.len(),
                        serde_json::to_value(m.strength).unwrap().as_str().unwrap(),
                        m.leans,
                        m.at_ask,
                        m.at_bid,
                        f(m.book),
                        m.rate,
                        m.rate_x,
                        m.speed,
                        m.trades
                    )
                    .unwrap();
                }
                None => writeln!(
                    o,
                    "{},{},{},{},{},{},,,,,,,,,",
                    w.split,
                    w.day,
                    w.sym,
                    w.ns,
                    quotes.len(),
                    win.len()
                )
                .unwrap(),
            }
        }
    }
    o.flush().unwrap();
    eprintln!("alerts {n}, marked {marked}, no archive file {no_file}");
}
