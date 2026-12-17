//! Evidence harness for the 2026-12-17 ingest-watermark fix (manual, `#[ignore]`): a recorded
//! live day (`live-original/<date>`, every print with the reader's receive stamp) replayed
//! through three [`BGoodLive`]s fed the same prints in receive order, the whole market at once:
//!
//! - **truth**: ticked at each print's receive stamp (the rebuild's rule, no ingest lag);
//! - **old**: the ingest applies each print `L(minute)` late (the day's logged `socket_to_apply`
//!   p50 per minute, FIFO), and b-good ticks on a clock `κ` of that lag ahead of the data (the
//!   provider's clock jumping the queue; `κ` fitted so `late` matches the day's summary);
//! - **new**: the same, plus the ingest watermark (`set_fed`).
//!
//! Inputs, picks, tags (scored without quotes: the quotes are not what changed) and the day's
//! ToD file are written per run; every pick and tag gets the panel's outcome rule over the
//! truth bars (all prints, chart-engine verdicts).
//!
//! ```text
//! FR_DAY=2026-12-15 FR_FEED=<live-original/<date> dir> FR_ARCHIVE=<archive root copy>
//! FR_LAG=<tsv: utc minute epoch s, p50 ms> FR_KAPPA=0.5 FR_OUT=<dir>
//! cargo test -p stockwatcher-server --release flood_replay -- --ignored --nocapture
//! ```

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::io::Write as _;
use std::path::PathBuf;

use chrono::NaiveDate;
use market_archive::reader::SymbolReader;
use market_events::{MarketEvent, Trade, UnixNanos};

use super::logic::{self, BarAcc, NSLOT, QuoteAt, SLOT_NS};
use super::*;
use crate::ai::outcome::Outcome;
use crate::quotes::Counted;
use crate::rocket::{Notice, NoticeKind};

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k}"))
}

fn kind_of(n: &str) -> Option<NoticeKind> {
    let k = match n {
        "runners.new" => NoticeKind::New,
        "runners.burst" => NoticeKind::Burst,
        "runners.running" => NoticeKind::Running,
        "runners.run" => NoticeKind::Run,
        "runners.fast" => NoticeKind::Fast,
        "runners.shelf" => NoticeKind::Shelf,
        "runners.followup" => NoticeKind::FollowUp,
        "runners.pullback" => NoticeKind::Pullback,
        "runners.pullback_crossing" => NoticeKind::PullbackCrossing,
        "halt.bull" => NoticeKind::HaltBull,
        "shadow.n1" | "runners.n1" => NoticeKind::N1,
        "shadow.f1u" | "runners.f1u" => NoticeKind::F1u,
        _ => return None,
    };
    Some(k)
}

struct Run {
    name: String,
    kappa: f64,
    watermark: bool,
    clock_k: i64,
    b: BGoodLive,
    alerts_next: usize,
    picks: Vec<(String, i64, f32, i64)>,
    tags: Vec<(String, i64, i64, f32, bool, i64)>,
    clock: i64,
    tod: Option<TodDay>,
    /// The day's late prints; wall time of the print being applied; tick cost.
    late: usize,
    wall: i64,
    tick_ns: u128,
    tick_max_ns: u128,
    max_slots: i64,
}

impl Run {
    fn drain(&mut self) {
        for n in self.b.take_notices() {
            if let Some(NoticeDetail::BGood(d)) = &n.detail {
                self.picks
                    .push((n.symbol.clone(), n.at_ns, d.margin, self.wall));
            }
        }
        for r in self.b.take_tag_requests() {
            let c = score_tag(&r, QuoteAt::NO_DATA, QuoteAt::NO_DATA, self.b.now);
            self.tags.push((
                r.symbol.clone(),
                r.a_ns,
                r.t_ns,
                c.margin,
                c.tagged,
                self.b.now,
            ));
        }
    }
}

#[test]
#[ignore]
fn flood_replay() {
    let date: NaiveDate = env("FR_DAY").parse().unwrap();
    let feed = PathBuf::from(env("FR_FEED"));
    let root = PathBuf::from(env("FR_ARCHIVE"));
    let out = PathBuf::from(env("FR_OUT"));
    let kappas: Vec<f64> = env("FR_KAPPA")
        .split(',')
        .map(|k| k.parse().unwrap())
        .collect();
    std::fs::create_dir_all(&out).unwrap();
    let d = day_of(date).unwrap();
    // The lag per UTC minute (ms), FIFO-monotone over the day.
    let lag: HashMap<i64, i64> = std::fs::read_to_string(env("FR_LAG"))
        .unwrap()
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            Some((p.next()?.parse().ok()?, p.next()?.parse::<f64>().ok()?))
        })
        .map(|(m, ms): (i64, f64)| (m / 60, (ms * 1e6) as i64))
        .collect();
    let archive = market_archive::Archive::new(market_archive::ArchiveConfig {
        root: root.clone(),
        ..market_archive::ArchiveConfig::default()
    });
    let splits = archive
        .read_action_ledger()
        .map(|l| market_archive::splits_from_ledger(&l))
        .unwrap_or_default();
    let inputs = load_inputs(&archive, date, &splits);
    eprintln!(
        "inputs: raw {} tod {} missing {:?}",
        inputs.raw_dates,
        inputs.tod_sessions,
        inputs.missing()
    );
    // The day's B0-kind alerts (the alerts task's decisions), deduped as `record_alert` does.
    let mut alerts: Vec<Notice> = Vec::new();
    let mut seen = HashSet::new();
    let nf = root.join("notices").join(format!("{date}.jsonl"));
    for l in std::fs::read_to_string(nf).unwrap_or_default().lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        if v["kind"] != "decision" {
            continue;
        }
        let (Some(k), Some(sym), Some(at)) = (
            v["notice"].as_str().and_then(kind_of),
            v["symbol"].as_str(),
            v["at_ns"].as_i64(),
        ) else {
            continue;
        };
        if !seen.insert((k, sym.to_string(), at)) {
            continue;
        }
        let id = v["event_id"].as_str().unwrap_or_default().to_string();
        alerts.push(Notice {
            kind: k,
            alert_id: id,
            symbol: sym.to_string(),
            at_ns: at,
            price: v["price"].as_f64().unwrap_or(0.0),
            from_flag_pct: None,
            reasons: Vec::new(),
            since_start_min: None,
            exec_ns: None,
            detail: None,
            spread_bp: None,
            no_quote: false,
        });
    }
    alerts.sort_by_key(|n| n.at_ns);
    eprintln!("alerts: {}", alerts.len());
    let mut specs = vec![("truth".to_string(), -1.0, false)];
    for k in &kappas {
        specs.push((format!("old-k{k}"), *k, false));
        specs.push((format!("new-k{k}"), *k, true));
    }
    let mut runs: Vec<Run> = specs
        .into_iter()
        .map(|(name, kappa, watermark)| {
            let mut b = BGoodLive::new();
            b.tick(d.t0 - FACTS_LEAD_NS);
            b.set_inputs(inputs.clone());
            Run {
                name,
                kappa,
                watermark,
                clock_k: i64::MIN,
                b,
                alerts_next: 0,
                picks: Vec::new(),
                tags: Vec::new(),
                clock: i64::MIN,
                tod: None,
                late: 0,
                wall: 0,
                tick_ns: 0,
                tick_max_ns: 0,
                max_slots: 0,
            }
        })
        .collect();
    // Every symbol's recorded prints, merged by receive stamp.
    let files = rebuild::dir_files(&feed).unwrap();
    let mut readers: Vec<Box<dyn Iterator<Item = Trade>>> = Vec::new();
    for (sym, p) in &files {
        let sym = sym.clone();
        let r = SymbolReader::open(p).unwrap();
        readers.push(Box::new(r.filter_map(move |v| match v.ok()?.event {
            MarketEvent::Trade(t) if t.symbol == sym => Some(t),
            _ => None,
        })));
    }
    let at = |t: &Trade| t.receive_ts.map_or(t.event_ts.0, |r| r.0.max(t.event_ts.0));
    let mut heap = BinaryHeap::new();
    let mut head: Vec<Option<Trade>> = Vec::with_capacity(readers.len());
    for (i, r) in readers.iter_mut().enumerate() {
        let t = r.next();
        if let Some(t) = &t {
            heap.push(Reverse((at(t), i)));
        }
        head.push(t);
    }
    let mut engine = chart_engine::ChartEngine::default();
    let (mut a_prev, mut r_prev) = (i64::MIN, i64::MIN);
    let mut n = 0u64;
    let mut vols: Vec<(i64, i64)> = Vec::new();
    let mut pick_syms: HashSet<String> = HashSet::new();
    while let Some(Reverse((r, i))) = heap.pop() {
        let t = head[i].take().expect("head");
        if let Some(nx) = readers[i].next() {
            heap.push(Reverse((at(&nx), i)));
            head[i] = Some(nx);
        }
        engine.advance_clock(UnixNanos(r));
        let counted = match engine
            .apply_revising_with(&MarketEvent::Trade(t.clone()), false)
            .0
            .first()
        {
            Some(chart_engine::wire::ChartUpdate::Tape(row)) => Counted::from_tape(&row.counted),
            _ => continue,
        };
        let l = lag
            .get(&r.div_euclid(60 * logic::SEC))
            .copied()
            .unwrap_or(0);
        let a = (r + l).max(a_prev);
        for run in runs.iter_mut() {
            let (clock, f) = if run.kappa < 0.0 {
                (r, None)
            } else {
                run.clock_k = run.clock_k.max(r + ((a - r) as f64 * run.kappa) as i64);
                let c = run.clock_k;
                let lag = a_prev.saturating_sub(r_prev);
                let fed =
                    (run.watermark && a_prev != i64::MIN).then(|| fed_through(c, r_prev, lag));
                (c, fed)
            };
            run.clock = clock;
            while run.alerts_next < alerts.len() && alerts[run.alerts_next].at_ns <= clock {
                run.b.record_alert(&alerts[run.alerts_next]);
                run.alerts_next += 1;
            }
            run.b.set_fed(f);
            run.wall = if run.kappa < 0.0 { r } else { a };
            let before = run.b.decided;
            let t_tick = std::time::Instant::now();
            run.b.tick(clock);
            let el = t_tick.elapsed().as_nanos();
            run.tick_ns += el;
            run.tick_max_ns = run.tick_max_ns.max(el);
            run.max_slots = run.max_slots.max(run.b.decided - before);
            if let Some(td) = run.b.take_tod_day() {
                eprintln!("{}: day {:?} finished at clock {clock}", run.name, td.date);
                if td.date == Some(date) {
                    run.tod = Some(td);
                }
            }
            run.b.apply_trade(&t, counted);
            run.late = run.late.max(run.b.counts.late_prints);
            run.drain();
        }
        a_prev = a;
        r_prev = r;
        n += 1;
        if n.is_multiple_of(5_000_000) {
            eprintln!("{n} prints, at {}", r);
        }
        if a - r > 10 * logic::SEC {
            vols.push((r, a - r));
        }
    }
    eprintln!("{n} prints");
    let mut summary = String::new();
    for run in runs.iter_mut() {
        run.b.set_fed(None);
        run.b.tick(d.end - 1);
        run.drain();
        let late = run.late;
        eprintln!(
            "{}: tick total {} ms, max {} ms, most slots in one tick {}",
            run.name,
            run.tick_ns / 1_000_000,
            run.tick_max_ns / 1_000_000,
            run.max_slots
        );
        eprintln!("{}: {}", run.name, run.b.cost());
        let tod = match run.tod.take() {
            Some(t) => t,
            None => run.b.finish_now().unwrap_or_default(),
        };
        std::fs::write(out.join(format!("{}-tod.tsv", run.name)), tod.to_tsv()).unwrap();
        for p in &run.picks {
            pick_syms.insert(p.0.clone());
        }
        for t in &run.tags {
            pick_syms.insert(t.0.clone());
        }
        summary.push_str(&format!(
            "{} late={} picks={} tags={} tagged={}\n",
            run.name,
            late,
            run.picks.len(),
            run.tags.len(),
            run.tags.iter().filter(|t| t.4).count()
        ));
    }
    eprintln!("{summary}");
    // Truth bars of every picked or tagged stock, for the outcomes.
    let mut bars: HashMap<String, BTreeMap<i64, BarAcc>> = HashMap::new();
    for (sym, p) in &files {
        if !pick_syms.contains(sym) {
            continue;
        }
        let mut e = chart_engine::ChartEngine::default();
        let m = bars.entry(sym.clone()).or_default();
        for v in SymbolReader::open(p).unwrap() {
            let Ok(v) = v else { break };
            let MarketEvent::Trade(t) = v.event else {
                continue;
            };
            if t.symbol != *sym {
                continue;
            }
            e.advance_clock(UnixNanos(at(&t)));
            let c = match e
                .apply_revising_with(&MarketEvent::Trade(t.clone()), false)
                .0
                .first()
            {
                Some(chart_engine::wire::ChartUpdate::Tape(row)) => {
                    Counted::from_tape(&row.counted)
                }
                _ => continue,
            };
            if !(c.ohlc || c.volume) || t.event_ts.0 < d.t0 {
                continue;
            }
            let s = (t.event_ts.0 - d.t0) / SLOT_NS;
            if s < NSLOT {
                m.entry(s).or_default().add(
                    t.event_ts.0,
                    t.price.micros(),
                    t.size,
                    c.ohlc,
                    c.volume,
                );
            }
        }
    }
    let outcome = |sym: &str, s: i64| -> Outcome {
        let mut o = Outcome::new(s, d.t0);
        let empty = BTreeMap::new();
        let m = bars.get(sym).unwrap_or(&empty);
        let mut px = f32::NAN;
        for (_, b) in m.range(..=s) {
            if b.has_px {
                px = b.c as f32 / 1e6;
            }
        }
        for u in s + 1..NSLOT {
            let bar = m.get(&u).map(|b| b.bar());
            if let Some(b) = &bar
                && b.c_u > 0
            {
                px = b.c_u as f32 / 1e6;
            }
            if o.step(u, bar.as_ref(), px) {
                break;
            }
        }
        o.close_out();
        o
    };
    for run in &runs {
        let mut f = std::fs::File::create(out.join(format!("{}-picks.tsv", run.name))).unwrap();
        for (sym, ns, m, emitted) in &run.picks {
            let s = (ns - logic::SETTLE_NS - d.t0) / SLOT_NS - 1;
            let o = outcome(sym, s);
            writeln!(
                f,
                "{sym}\t{ns}\t{m}\t{emitted}\t{}\t{}",
                o.state.as_str(),
                o.ret
            )
            .unwrap();
        }
        let mut f = std::fs::File::create(out.join(format!("{}-tags.tsv", run.name))).unwrap();
        for (sym, a, tn, m, tagged, dec) in &run.tags {
            let s = logic::slot_for_ns(*tn, d.t0);
            let o = outcome(sym, s);
            writeln!(
                f,
                "{sym}\t{a}\t{tn}\t{m}\t{tagged}\t{dec}\t{}\t{}",
                o.state.as_str(),
                o.ret
            )
            .unwrap();
        }
    }
    let mut f = std::fs::File::create(out.join("lag.tsv")).unwrap();
    for (r, l) in vols.iter().step_by(1000) {
        writeln!(f, "{r}\t{l}").unwrap();
    }
    std::fs::write(out.join("summary.txt"), summary).unwrap();
}

/// Where the live day's missing prints go: the chart engine's own late rule, with its clock
/// `κ` of the logged ingest lag ahead of the print being applied (`FR_KAPPA`, as above; 0 = the
/// rebuild). Prints volume-counted per flood bucket, to set against the live file's.
#[test]
#[ignore]
fn engine_clock_ahead() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let date: NaiveDate = env("FR_DAY").parse().unwrap();
    let d = day_of(date).unwrap();
    let lag: HashMap<i64, i64> = std::fs::read_to_string(env("FR_LAG"))
        .unwrap()
        .lines()
        .filter_map(|l| {
            let (m, ms) = l.split_once('\t')?;
            Some((
                m.parse::<i64>().ok()? / 60,
                (ms.parse::<f64>().ok()? * 1e6) as i64,
            ))
        })
        .collect();
    let files = rebuild::dir_files(&PathBuf::from(env("FR_FEED"))).unwrap();
    for k in env("FR_KAPPA")
        .split(',')
        .map(|k| k.parse::<f64>().unwrap())
    {
        let (next, total) = (AtomicUsize::new(0), Mutex::new([[0u64; 2]; 193]));
        std::thread::scope(|sc| {
            for _ in 0..12 {
                sc.spawn(|| {
                    let mut sum = [[0u64; 2]; 193];
                    while let Some((sym, p)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let mut e = chart_engine::ChartEngine::default();
                        for v in SymbolReader::open(p).unwrap() {
                            let MarketEvent::Trade(t) = v.unwrap().event else {
                                continue;
                            };
                            let r = t.receive_ts.map_or(t.event_ts.0, |r| r.0.max(t.event_ts.0));
                            let l = lag
                                .get(&r.div_euclid(60 * logic::SEC))
                                .copied()
                                .unwrap_or(0);
                            e.advance_clock(UnixNanos(r + (l as f64 * k) as i64));
                            let (ts, size) = (t.event_ts.0, t.size);
                            if t.symbol != *sym || ts < d.t0 || ts >= d.end {
                                continue;
                            }
                            if let Some(chart_engine::wire::ChartUpdate::Tape(row)) = e
                                .apply_revising_with(&MarketEvent::Trade(t), false)
                                .0
                                .first()
                                && Counted::from_tape(&row.counted).volume
                            {
                                let b = ((ts - d.t0) / (20 * SLOT_NS)).min(192) as usize;
                                sum[b][0] += 1;
                                sum[b][1] += size;
                            }
                        }
                    }
                    let mut g = total.lock().unwrap();
                    for (a, b) in g.iter_mut().zip(sum) {
                        a[0] += b[0];
                        a[1] += b[1];
                    }
                });
            }
        });
        let g = total.lock().unwrap();
        for b in [65, 66, 67, 142, 143, 144, 145] {
            println!(
                "kappa {k} bucket {b}: prints {} shares {}",
                g[b][0], g[b][1]
            );
        }
    }
}
