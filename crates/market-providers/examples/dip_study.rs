//! `dip-1` ([`market_providers::dip`]) over recorded days, against buying the same alerts at once.
//!
//! ```text
//! dip_study ALERTS.jsonl ARCHIVE_DIR > signals.jsonl      # then: swbacktest --signals …
//! ```
//!
//! `ALERTS.jsonl`: one line per alert with `day`, `symbol`, `at_ns`, `price`, `spread_bp` and
//! `dv5m` (dollars traded in the five minutes before). A dip has no recorded quote of its own, so
//! it is charged its last alert's spread. Setups written: `dip-1`, and `chase`, the alerts that
//! started the waits.

use std::collections::BTreeMap;
use std::path::Path;

use market_archive::reader::SymbolReader;
use market_events::MarketEvent;
use market_providers::dip::{BASE_NS, Dip, Step, Tradable, tradable};
use serde_json::{Value, json};

fn prints(path: &Path) -> Vec<(i64, f64)> {
    let mut v: Vec<(i64, f64)> = SymbolReader::open(path)
        .expect("tape")
        .filter_map(|r| match r.expect("record").event {
            MarketEvent::Trade(t)
                if !matches!(t.update.as_deref(), Some("canceled" | "incorrect"))
                    && t.effect().updates_ohlc =>
            {
                Some((t.event_ts.nanos(), t.price.to_f64()))
            }
            _ => None,
        })
        .collect();
    v.sort_by_key(|p| p.0);
    v
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut by: BTreeMap<(String, String), Vec<Value>> = BTreeMap::new();
    for l in std::fs::read_to_string(&a[1]).expect("alerts").lines() {
        let v: Value = serde_json::from_str(l).expect("json");
        let key = |k: &str| v[k].as_str().expect("text").to_owned();
        by.entry((key("day"), key("symbol"))).or_default().push(v);
    }
    let files: Vec<_> = by.into_iter().collect();
    let out = std::sync::Mutex::new(());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..12 {
            sc.spawn(|| {
                while let Some(((day, sym), alerts)) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let p = prints(&Path::new(&a[2]).join(day).join(format!("{sym}.swa")));
                    let lines = one(day, sym, alerts, &p);
                    let _one = out.lock().unwrap();
                    lines.iter().for_each(|l| println!("{l}"));
                }
            });
        }
    });
}

fn one(day: &str, sym: &str, alerts: &[Value], p: &[(i64, f64)]) -> Vec<Value> {
    let mut alerts: Vec<_> = alerts
        .iter()
        .map(|v| {
            let bp = v["spread_bp"].as_i64().map(|b| b as i32);
            (
                v["at_ns"].as_i64().unwrap(),
                v["price"].as_f64().unwrap(),
                bp,
                v["dv5m"].as_f64().unwrap_or(0.0),
            )
        })
        .collect();
    alerts.sort_by_key(|x| x.0);
    let line = |setup: &str, at: i64, bp: Option<i32>| json!({"day": day, "symbol": sym, "at_ns": at, "spread_bp": bp, "setup": setup});
    let (mut out, mut dip, mut spread) = (Vec::new(), None::<Dip>, None);
    let mut i = 0;
    for (k, &(at, price, bp, dollars)) in alerts.iter().enumerate() {
        if tradable(bp, dollars) == Tradable::Yes {
            match &mut dip {
                Some(d) => d.again(at),
                None => {
                    let from = p.partition_point(|x| x.0 < at - BASE_NS);
                    let to = p.partition_point(|x| x.0 <= at);
                    let low = p[from..to].iter().map(|x| x.1).reduce(f64::min);
                    dip = Some(Dip::new(at, price, low));
                    out.push(line("chase", at, bp));
                }
            }
            spread = bp;
        }
        i = i.max(p.partition_point(|x| x.0 <= at));
        let end = alerts.get(k + 1).map_or(i64::MAX, |n| n.0);
        while let Some(&(ns, price)) = p.get(i).filter(|x| x.0 <= end) {
            i += 1;
            let Some(d) = &mut dip else { continue };
            let step = if d.expired(ns) {
                Some(Step::Failed)
            } else {
                d.print(ns, price)
            };
            if step == Some(Step::Entry) {
                out.push(line("dip-1", ns, spread));
            }
            if step.is_some() {
                dip = None;
            }
        }
    }
    out
}
