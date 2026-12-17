//! A recorded day through the production-configured live market on the relay's own timeline
//! (`crate::relay_model`): the same prints and, per [`Rule`], the marks and clocks the relay put
//! between them and the moments the ingest got to them. What the market offers its alerts task is
//! written out with the (virtual) wall time it was offered at. Manual; the evidence for the
//! relay's clock fix (2026-12-17).
//!
//! ```text
//! RR_DAY=2026-12-07 RR_FEED=<dir of the day's .swa> RR_ROOT=<archive root: nothing of the day>
//! RR_RULE=rebuild|wall|held RR_FULL_US=75 RR_LATE_US=45 RR_OUT=<dir>
//! cargo test -p stockwatcher-server --release relay_replay -- --ignored --nocapture
//! ```
//!
//! `relay_merge` first puts the day's 13,000 files in receive order on disk (`RR_MERGED`), so a
//! replay needs no open decoder per symbol. Stocks that closed above $50 the day before are
//! outside every detector's $0.10-$25 band: they keep their place and cost in the queue, but
//! their prints are not applied.
//!
//! The rocket task's passes and the 1 Hz tick run at their virtual wall times between items (the
//! decision clock carried forward 2 s at most, as live); what they cost the ingest is part of the
//! fitted per-print cost. Ticks run without a client: frames are never an input to a detector.

use super::*;
use crate::relay_model::{Item, Relay, Rule, SEC};
use market_archive::reader::SymbolReader;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::io::Write as _;

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k}"))
}

fn wall(t: i64) {
    crate::observe::TEST_WALL_NS.store(t, Ordering::Relaxed);
}

fn clock_at(now: i64, events: u64) -> ClockState {
    ClockState {
        mode: ClockMode::Live,
        now: UnixNanos(now),
        speed: market_providers::Speed::Times(1),
        playing: true,
        day: None,
        start: None,
        end: None,
        finished: false,
        events,
    }
}

/// One event of the merged day: when it was read, its symbol's index, what the relay model needs
/// of it, and the event itself unless its stock is outside every detector's band.
struct Rec {
    r: i64,
    i: u32,
    ts: i64,
    size: u64,
    /// 1: a print with a session; 2: the chart counts it by its conditions.
    flags: u8,
    full: Option<MarketEvent>,
}

struct Part(zstd::Decoder<'static, std::io::BufReader<std::fs::File>>);

impl Iterator for Part {
    type Item = Rec;
    fn next(&mut self) -> Option<Rec> {
        use std::io::Read as _;
        let mut h = [0u8; 33];
        match self.0.read_exact(&mut h) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return None,
            Err(e) => panic!("{e}"),
        }
        let u8s = |a: usize| h[a..a + 8].try_into().unwrap();
        let u4s = |a: usize| u32::from_le_bytes(h[a..a + 4].try_into().unwrap());
        let len = u4s(28) as usize;
        let full = (len > 0).then(|| {
            let mut b = vec![0; len];
            self.0.read_exact(&mut b).unwrap();
            serde_json::from_slice(&b).unwrap()
        });
        Some(Rec {
            r: i64::from_le_bytes(u8s(0)),
            ts: i64::from_le_bytes(u8s(8)),
            size: u64::from_le_bytes(u8s(16)),
            i: u4s(24),
            flags: h[32],
            full,
        })
    }
}

fn merged(k: usize) -> std::path::PathBuf {
    std::path::Path::new(&env("RR_MERGED")).join(format!("part-{k:02}.zst"))
}

/// `RR_FEED` in receive order into `RR_MERGED`, 1,000 symbols a file (module docs); `RR_CLOSES`:
/// the archive's `daily-closes.json`.
#[test]
#[ignore = "manual: a recorded day; see the module docs"]
fn relay_merge() {
    let day = env("RR_DAY");
    let closes: BTreeMap<String, HashMap<String, f64>> =
        serde_json::from_slice(&std::fs::read(env("RR_CLOSES")).unwrap()).unwrap();
    let (last, closes) = closes
        .range(..day.clone())
        .next_back()
        .expect("closes before the day");
    let files = crate::bgood::rebuild::dir_files(std::path::Path::new(&env("RR_FEED"))).unwrap();
    let recv = |e: &MarketEvent| market_providers::recorder::receive_time(e).0;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let total = AtomicI64::new(0);
    std::thread::scope(|sc| {
        for _ in 0..3 {
            sc.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(chunk) = files.chunks(1000).nth(k) else {
                        return;
                    };
                    let mut readers: Vec<SymbolReader> = chunk
                        .iter()
                        .map(|(_, p)| SymbolReader::open(p).unwrap())
                        .collect();
                    let keep: Vec<bool> = chunk
                        .iter()
                        .map(|(s, _)| closes.get(s).is_none_or(|c| *c <= 50.0))
                        .collect();
                    let mut head: Vec<Option<MarketEvent>> = readers
                        .iter_mut()
                        .map(|r| r.next().map(|e| e.unwrap().event))
                        .collect();
                    let mut heap: BinaryHeap<_> = head
                        .iter()
                        .enumerate()
                        .filter_map(|(i, e)| e.as_ref().map(|e| Reverse((recv(e), i))))
                        .collect();
                    let f = std::fs::File::create(merged(k)).unwrap();
                    let mut f = zstd::Encoder::new(f, 6).unwrap();
                    while let Some(Reverse((r, i))) = heap.pop() {
                        let e = head[i].take().expect("head");
                        if let Some(nx) = readers[i].next() {
                            let nx = nx.unwrap().event;
                            heap.push(Reverse((recv(&nx), i)));
                            head[i] = Some(nx);
                        }
                        let (ts, size, flags) = match &e {
                            MarketEvent::Trade(t) => {
                                let eff = t.effect();
                                let c = eff.updates_volume || eff.updates_ohlc;
                                let f = u8::from(t.session.is_some()) | u8::from(c) << 1;
                                (t.event_ts.0, t.size, f)
                            }
                            _ => (r, 0, 0),
                        };
                        let body = match keep[i] {
                            true => serde_json::to_vec(&e).unwrap(),
                            false => Vec::new(),
                        };
                        f.write_all(&r.to_le_bytes()).unwrap();
                        f.write_all(&ts.to_le_bytes()).unwrap();
                        f.write_all(&size.to_le_bytes()).unwrap();
                        f.write_all(&((k * 1000 + i) as u32).to_le_bytes()).unwrap();
                        f.write_all(&(body.len() as u32).to_le_bytes()).unwrap();
                        f.write_all(&[flags]).unwrap();
                        f.write_all(&body).unwrap();
                        total.fetch_add(1, Ordering::Relaxed);
                    }
                    f.finish().unwrap();
                }
            });
        }
    });
    println!(
        "{day}: {} events of {} symbols, closes of {last}",
        total.load(Ordering::Relaxed),
        files.len()
    );
}

struct Play {
    market: Market,
    /// The last clock item and when it was applied.
    told: i64,
    told_at: i64,
    decided: i64,
    next_tick: i64,
    tick_n: u64,
    runners: tokio::sync::mpsc::Receiver<crate::rocket::Notice>,
    inputs: tokio::sync::mpsc::Receiver<crate::alerts::eval::Input>,
    tags: tokio::sync::mpsc::Receiver<crate::bgood::TagRequest>,
    hold: crate::mp5_gate::Mp5Hold,
    out: std::io::BufWriter<std::fs::File>,
    passes: std::io::BufWriter<std::fs::File>,
    n_inputs: u64,
}

impl Play {
    fn write(&mut self, n: &crate::rocket::Notice, at: i64, mp5: Option<(i64, bool)>) {
        let sent = crate::alerts::DeskKinds::default().wants(n)
            && !crate::alerts::detectors::Switches::parse(None).holds(n.kind);
        let gate = mp5.map(|(a_ns, dup)| {
            let (v, _) = self.market.mp5_verdict(&n.symbol, n.price, a_ns);
            json!({"a_ns": a_ns, "dup": dup, "pass": v.why.pass(), "why": format!("{:?}", v.why)})
        });
        let detail = n.detail.as_ref().map(|d| format!("{d:?}"));
        writeln!(
            self.out,
            "{}",
            json!({"kind": n.kind.as_str(), "id": n.alert_id, "symbol": n.symbol, "at_ns": n.at_ns,
                   "exec_ns": n.exec_ns, "price": n.price, "sent": sent, "mp5": gate,
                   "offered_ns": at, "detail": detail})
        )
        .expect("notices");
    }

    fn drain(&mut self, at: i64) {
        while let Ok(n) = self.runners.try_recv() {
            if !self.hold.observe(&n, at) {
                self.write(&n, at, None);
            }
        }
        for ((n, a_ns), dup) in self.hold.release(at) {
            self.write(&n, at, Some((a_ns, dup)));
        }
        while let Ok(t) = self.tags.try_recv() {
            writeln!(
                self.out,
                "{}",
                json!({"kind": "bgood1.request", "symbol": t.symbol, "offered_ns": at,
                       "detail": format!("{t:?}")})
            )
            .expect("notices");
        }
        while self.inputs.try_recv().is_ok() {
            self.n_inputs += 1;
        }
    }

    fn decide(&mut self, at: i64) {
        let m = &self.market.0;
        m.bench_since_ns
            .store((at - self.told_at).max(0), Ordering::Relaxed);
        let Some((due, _)) = self.market.rocket_schedule() else {
            return;
        };
        if due != self.decided && self.market.decide_rocket() {
            self.decided = due;
            writeln!(self.passes, "{at}\t{due}").expect("passes");
            self.drain(at);
        }
    }

    /// The background tasks' passes due by `to`; the wall is then there.
    fn background(&mut self, to: i64) {
        self.passes_due(to);
        wall(to);
    }

    fn passes_due(&mut self, to: i64) {
        const CARRY: i64 = 2 * SEC;
        loop {
            let settle = ROCKET_SETTLE.as_nanos() as i64;
            // The instant the decision clock makes the next second due.
            let need = (self.decided + 2) * SEC + settle - self.told;
            let pass = if self.told == i64::MIN || need > CARRY {
                i64::MAX
            } else {
                self.told_at + need.max(0)
            };
            if pass.min(self.next_tick) > to {
                // A print two seconds on proves a second over too (`rocket_schedule`).
                return;
            }
            wall(pass.min(self.next_tick));
            if pass <= self.next_tick {
                let before = self.decided;
                self.decide(pass);
                if self.decided == before {
                    // Refused (the board is not up yet): on to the next second.
                    self.decided = before + 1;
                }
                continue;
            }
            let at = self.next_tick;
            self.next_tick += SEC;
            let m = self.market.clone();
            m.publish_quotes();
            m.flush_chart_zones();
            m.publish_pressure();
            m.drain_context();
            m.publish_context();
            m.publish_favorites();
            m.publish_movers();
            m.publish_symbols(self.tick_n);
            self.tick_n += 1;
            m.publish_detection();
            self.drain(at);
            if self.told != i64::MIN {
                self.decide(at);
            }
        }
    }

    fn clock(&mut self, at: i64, told: i64, events: u64) {
        self.market.apply(FeedItem::Clock(clock_at(told, events)));
        self.told = told;
        self.told_at = at;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual: a recorded day; see the module docs"]
async fn relay_replay() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or("warn".into()),
        ))
        .with_ansi(false)
        .try_init();
    let day: NaiveDate = env("RR_DAY").parse().unwrap();
    let et = |h, m, s| market_events::session::et(day, h, m, s, 0).unwrap().0;
    let rule = match env("RR_RULE").as_str() {
        "rebuild" => Rule::Rebuild,
        "wall" => Rule::Wall,
        "held" => Rule::Held,
        r => panic!("{r}"),
    };
    let us = |k: &str| (env(k).parse::<f64>().unwrap() * 1e3) as i64;
    let (full_ns, late_ns) = (us("RR_FULL_US"), us("RR_LATE_US"));
    let to = std::env::var("RR_TO").map_or(et(20, 0, 0), |t| {
        let (h, m) = t.split_once(':').unwrap();
        et(h.parse().unwrap(), m.parse().unwrap(), 0)
    });
    let out = std::path::PathBuf::from(env("RR_OUT"));
    std::fs::create_dir_all(&out).unwrap();

    let start = et(3, 29, 0);
    wall(start);
    crate::context::BENCH_UNTIMED_BUDGET.store(true, Ordering::Relaxed);
    let mut cfg = MarketConfig {
        stock_context: true,
        detection_panel: true,
        meta_check: Duration::ZERO,
        evidence_check: Duration::ZERO,
        ..MarketConfig::default()
    };
    cfg.provider.archive.root = env("RR_ROOT").into();
    let archive = Archive::new(cfg.provider.archive.clone());
    let market = Market::build(
        ClockMode::Live,
        Some(ProviderInfo {
            mode: ClockMode::Live,
            label: "relay replay".into(),
            day: None,
            symbols: Vec::new(),
            fixture: false,
        }),
        ProviderStatus {
            state: "running",
            detail: None,
        },
        None,
        cfg.band,
        ArchiveMeta {
            assets: load_assets(&archive),
            closes: Arc::new(load_closes(&archive)),
            days: None,
            files: Some(MetaFiles::new(archive.clone())),
            follow_latest: false,
        },
    );
    market.configure_features(&cfg, ClockMode::Live, &archive, None);
    market.bench_freeze_clock();
    let (sink, inputs, runners, tags) = crate::alerts::AlertSink::for_bench(1 << 22);
    market.attach_alerts(sink);
    if std::env::var("RR_LANES").is_ok_and(|v| v != "0") {
        market.enable_ingest_lanes();
    }
    let file = |n: &str| std::io::BufWriter::new(std::fs::File::create(out.join(n)).unwrap());
    let start = et(3, 29, 0);
    let mut p = Play {
        market: market.clone(),
        told: i64::MIN,
        told_at: start,
        decided: start / SEC - 2,
        next_tick: start + SEC / 4,
        tick_n: 0,
        runners,
        inputs,
        tags,
        hold: crate::mp5_gate::Mp5Hold::default(),
        out: file("notices.jsonl"),
        passes: file("passes.tsv"),
        n_inputs: 0,
    };
    let ready = |m: &Market| format!("{:?}", m.detector_readiness());

    let mut parts: Vec<Part> = (0..)
        .map(merged)
        .take_while(|p| p.exists())
        .map(|p| Part(zstd::Decoder::new(std::fs::File::open(p).unwrap()).unwrap()))
        .collect();
    let mut head: Vec<Option<Rec>> = parts.iter_mut().map(|p| p.next()).collect();
    let mut heap: BinaryHeap<_> = head
        .iter()
        .enumerate()
        .filter_map(|(k, x)| x.as_ref().map(|x| Reverse((x.r, x.i, k))))
        .collect();
    let mut relay = Relay::new(rule, et(4, 0, 0));
    relay.stalls = std::env::var("RR_STALL_S")
        .map(|s| crate::relay_model::stalls(&s, et(4, 0, 0)))
        .unwrap_or_default();
    let mut wm: HashMap<u32, i64> = HashMap::new();
    let mut clock = i64::MIN;
    let mut items = Vec::new();
    let mut n = 0u64;
    // Before the first print: the clock second by second from 03:29, with the waits a live server
    // has for the day's inputs (asked for at 03:30) and the previous day's history.
    // A live server has had the previous day since it happened: its history is in before any print.
    let t = std::time::Instant::now();
    loop {
        let left = market.0.core().unloaded.len();
        if left == 0 || t.elapsed() > Duration::from_secs(1800) {
            eprintln!("history {:.0}s, {left} unloaded", t.elapsed().as_secs_f64());
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    // The prints of the night before 04:00 reach the market in their own second, unqueued.
    for s in start / SEC..et(4, 0, 0) / SEC {
        while let Some(Reverse((r, i, k))) = heap.peek().copied()
            && r < s * SEC
        {
            heap.pop();
            let e = head[k].take().expect("head");
            if let Some(nx) = parts[k].next() {
                heap.push(Reverse((nx.r, nx.i, k)));
                head[k] = Some(nx);
            }
            let t = r.div_euclid(SEC) * SEC;
            if t > clock {
                clock = t;
                market.apply(FeedItem::Advance(UnixNanos(t)));
            }
            if e.flags & 1 != 0 {
                let w = wm.entry(i).or_insert(i64::MIN);
                *w = (*w).max(e.ts);
            }
            if let Some(e) = e.full {
                market.apply(FeedItem::Event(e));
            }
            n += 1;
        }
        clock = clock.max(s * SEC);
        market.apply(FeedItem::Advance(UnixNanos(s * SEC)));
        p.background(s * SEC);
        p.clock(s * SEC, s * SEC, 0);
        if s == et(3, 31, 0) / SEC {
            // Live asks for the wall clock's day; here that is the replayed one.
            let m = market.clone();
            tokio::task::spawn_blocking(move || {
                m.load_evidence(Some(day));
                m.deliver_evidence();
                m.refresh_readiness();
            })
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_secs(90)).await;
        }
    }
    std::fs::write(out.join("readiness-0400.txt"), ready(&market)).unwrap();
    // Per 5-minute bucket of execution time: prints and shares the chart counts by their
    // conditions, and those the engine refused as late.
    let mut late_by: BTreeMap<i64, [u64; 4]> = BTreeMap::new();
    // Measured here: the ingest's own time on a print taken and on one refused, in and out of a
    // backlog.
    let mut cost = [[0u128, 0]; 4];
    let play = std::time::Instant::now();
    while let Some(Reverse((r, i, k))) = heap.pop() {
        let e = head[k].take().expect("head");
        if let Some(nx) = parts[k].next() {
            heap.push(Reverse((nx.r, nx.i, k)));
            head[k] = Some(nx);
        }
        if r >= to {
            break;
        }
        relay.next(r, &mut items);
        let mut e = Some(e);
        for &(at, it) in &items {
            let a = relay.start(at);
            p.background(a);
            match it {
                Item::Advance(t) => {
                    clock = clock.max(t);
                    market.apply(FeedItem::Advance(UnixNanos(t)));
                }
                Item::Clock(t) => p.clock(a, t, n),
                Item::Event => {
                    let e = e.take().expect("one event an item list");
                    let mut late = false;
                    if e.flags & 1 != 0 {
                        let w = wm.entry(i).or_insert(i64::MIN);
                        let now = (*w).max(clock);
                        late = now != i64::MIN
                            && now >= (e.ts.div_euclid(10 * SEC) + 1) * 10 * SEC + 2 * SEC;
                        if !late {
                            *w = (*w).max(e.ts);
                        }
                        // Of the stocks applied only: what the detectors lost.
                        if e.flags & 2 != 0 && e.full.is_some() {
                            let b = late_by
                                .entry((e.ts - et(4, 0, 0)).div_euclid(300 * SEC))
                                .or_default();
                            b[0] += 1;
                            b[1] += e.size;
                            if late {
                                b[2] += 1;
                                b[3] += e.size;
                            }
                        }
                    }
                    if let Some(e) = e.full {
                        let t0 = std::time::Instant::now();
                        market.apply(FeedItem::Event(e));
                        let c = &mut cost[usize::from(late) + 2 * usize::from(a - r > 3 * SEC)];
                        c[0] += t0.elapsed().as_nanos();
                        c[1] += 1;
                    }
                    relay.spent(a, if late { late_ns } else { full_ns });
                    n += 1;
                    if n.is_multiple_of(4_000_000) {
                        eprintln!(
                            "{n} events, read {} ET, lag {:.1}s, {:.0}s",
                            chrono::DateTime::from_timestamp(r / SEC, 0)
                                .unwrap()
                                .with_timezone(&New_York)
                                .format("%H:%M:%S"),
                            (a - r) as f64 / 1e9,
                            play.elapsed().as_secs_f64()
                        );
                    }
                }
            }
        }
    }
    std::fs::write(out.join("readiness-end.txt"), ready(&market)).unwrap();
    // To 20:00:30, where the day's files are written.
    let mut s = (relay.free / SEC).max(to / SEC);
    while s <= to / SEC + 30 {
        market.apply(FeedItem::Advance(UnixNanos(s * SEC)));
        p.background(s * SEC);
        p.clock(s * SEC, s * SEC, n);
        s += 1;
    }
    tokio::time::sleep(Duration::from_secs(10)).await;
    p.drain(i64::MAX / 2);
    p.out.flush().unwrap();
    p.passes.flush().unwrap();
    let mut f = file("late.tsv");
    for (b, v) in &late_by {
        writeln!(f, "{b}\t{}\t{}\t{}\t{}", v[0], v[1], v[2], v[3]).unwrap();
    }
    f.flush().unwrap();
    let mean = |c: [u128; 2]| c[0] as f64 / c[1].max(1) as f64 / 1e3;
    let summary = format!(
        "{day} {rule:?} full={full_ns} late={late_ns}: {n} events in {:.0}s; inputs {}; own cost us: taken {:.1} ({}) refused {:.1} ({}) | in a backlog: taken {:.1} ({}) refused {:.1} ({})\n{}\n",
        play.elapsed().as_secs_f64(),
        p.n_inputs,
        mean(cost[0]),
        cost[0][1],
        mean(cost[1]),
        cost[1][1],
        mean(cost[2]),
        cost[2][1],
        mean(cost[3]),
        cost[3][1],
        market.0.latency.apply.take(),
    );
    std::fs::write(out.join("summary.txt"), &summary).unwrap();
    eprintln!("{summary}");
}

/// Outcomes of alerts (`RS_IN`: `symbol\tns` lines; `RS_OUT`), by the contest's v1 rule on the
/// day's own prints as a rebuild counts them: entry at the first print that sets a price at
/// least 2 s after `ns`, plus the price tier's slippage; HIT when +10 % of it trades before
/// -5 %, within 30 minutes and by 20:00.
#[test]
#[ignore = "manual: a recorded day; see the module docs"]
fn relay_score() {
    use chart_engine::ChartEngine;
    let day: NaiveDate = env("RR_DAY").parse().unwrap();
    let end = market_events::session::et(day, 20, 0, 0, 0).unwrap().0;
    let feed = std::path::PathBuf::from(env("RR_FEED"));
    let mut want: BTreeMap<String, std::collections::BTreeSet<i64>> = BTreeMap::new();
    for l in std::fs::read_to_string(env("RS_IN")).unwrap().lines() {
        let (s, t) = l.split_once('\t').unwrap();
        want.entry(s.into()).or_default().insert(t.parse().unwrap());
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(env("RS_OUT")).unwrap());
    for (sym, times) in want {
        let Ok(r) = SymbolReader::open(&feed.join(format!("{sym}.swa"))) else {
            eprintln!("{sym}: no recording");
            continue;
        };
        let mut e = ChartEngine::default();
        let mut px: Vec<(i64, f64)> = Vec::new();
        for v in r {
            let MarketEvent::Trade(t) = v.unwrap().event else {
                continue;
            };
            let at = t.receive_ts.map_or(t.event_ts.0, |r| r.0.max(t.event_ts.0));
            e.advance_clock(UnixNanos(at.div_euclid(SEC) * SEC));
            let (ts, p) = (t.event_ts.0, t.price.to_f64());
            if let Some(ChartUpdate::Tape(row)) = e
                .apply_revising_with(&MarketEvent::Trade(t), false)
                .0
                .first()
                && Counted::from_tape(&row.counted).ohlc
                && ts < end
            {
                px.push((ts, p));
            }
        }
        px.sort_by_key(|x| x.0);
        for t in times {
            let i = px.partition_point(|x| x.0 < t + 2 * SEC);
            let Some(&(t0, p0)) = px.get(i) else {
                writeln!(f, "{sym}\t{t}\tNO_ENTRY\t0\t0").unwrap();
                continue;
            };
            let slip = match p0 {
                p if p < 1.0 => 0.015,
                p if p < 5.0 => 0.0075,
                _ => 0.004,
            };
            let entry = p0 * (1.0 + slip);
            let (mut out, mut last) = ("TIME", p0);
            for &(u, p) in px[i..].iter().take_while(|x| x.0 <= t0 + 1800 * SEC) {
                let _ = u;
                last = p;
                if p >= entry * 1.10 {
                    (out, last) = ("HIT", entry * 1.10);
                    break;
                }
                if p <= entry * 0.95 {
                    (out, last) = ("STOP", entry * 0.95);
                    break;
                }
            }
            let ret = last * (1.0 - slip) / entry - 1.0;
            writeln!(f, "{sym}\t{t}\t{out}\t{ret:.5}\t{p0}").unwrap();
        }
    }
}
