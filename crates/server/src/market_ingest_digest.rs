//! The ingest bench's output digest (`BENCH_DIGEST=<dir>`): everything the market emits while it
//! plays a recorded window, captured so two runs (single-threaded vs `BENCH_LANES=1`) can be
//! compared item by item. `tools/latency/compare-digests.py` does the comparison.
//!
//! Captured:
//!
//! - every broadcast frame, on a thread of its own so the channel never lags. Chart frames (the
//!   charts of the window's busiest symbols, `BENCH_WATCH`, default 40) and quotes updates go
//!   into SHA-256 per kind and per 60 s of feed time; every other kind (Runners, movers, Top
//!   Gainers by session, Halt watcher, Ross, Detection, favorites, symbols, HOD, pending,
//!   prewatch, toasts, clock) is also written out whole, one line per frame (`frames.tsv`);
//! - every input the market offers the alerts task (price inputs: hashed; Runners notices and
//!   b-good tags: written out, `alerts.tsv`);
//! - the final snapshots of every board and of each watched chart (`snapshots.tsv`).
//!
//! Every subscription a client could hold is held, so every publish step does its work.

use super::*;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Default)]
struct Kind {
    n: u64,
    h: Sha256,
}

/// What the frame thread hands back.
#[derive(Default)]
struct Frames {
    kinds: BTreeMap<&'static str, Kind>,
    lagged: u64,
}

fn kind_of(k: &OutKind) -> (&'static str, String, bool) {
    // (kind, text, written out whole)
    match k {
        OutKind::Chart { json, .. } => ("chart", json.clone(), false),
        OutKind::Indicator { json, .. } => ("indicator", json.clone(), false),
        OutKind::Levels { json, .. } => ("levels", json.clone(), false),
        OutKind::Zones { json, .. } => ("zones", json.clone(), false),
        OutKind::Clock(f) => ("clock", f.clone(), true),
        OutKind::Resync => ("resync", String::new(), true),
        OutKind::Paper(f) => ("paper", f.clone(), true),
        OutKind::Quotes(f) => ("quotes", f.clone(), false),
        OutKind::Loaded(f) => ("loaded", f.clone(), true),
        OutKind::Pressure(f) => ("pressure", f.clone(), true),
        OutKind::Ross(f) => ("ross", f.clone(), true),
        OutKind::Rocket(f) => ("rocket", f.clone(), true),
        OutKind::RunnersEvent(f) => ("runners_event", f.clone(), true),
        OutKind::Practice(f) => ("practice", f.clone(), true),
        OutKind::Favorites(f) => ("favorites", f.clone(), true),
        OutKind::Movers(f) => ("movers", f.clone(), true),
        OutKind::Symbols(f) => ("symbols", f.clone(), true),
        OutKind::Hod(f) => ("hod", f.clone(), true),
        OutKind::Ai(f) => ("ai", f.clone(), true),
        OutKind::Pending(f) => ("pending", f.clone(), true),
        OutKind::Opportunities(f) => ("opportunities", f.clone(), true),
        OutKind::Prewatch(f) => ("prewatch", f.clone(), true),
        OutKind::MoversSession { kind, frame } => (
            match kind {
                SessionKind::Overnight => "movers_session_overnight",
                SessionKind::Pre => "movers_session_pre",
                SessionKind::Regular => "movers_session_regular",
                SessionKind::After => "movers_session_after",
            },
            frame.clone(),
            true,
        ),
        OutKind::Detection { frame, .. } => ("detection", frame.clone(), true),
    }
}

pub(super) struct Digest {
    dir: std::path::PathBuf,
    _guards: Vec<Box<dyn std::any::Any + Send>>,
    watched: Vec<String>,
    frames: Option<std::thread::JoinHandle<Frames>>,
    inputs: tokio::sync::mpsc::Receiver<crate::alerts::eval::Input>,
    runners: tokio::sync::mpsc::Receiver<crate::rocket::Notice>,
    tags: tokio::sync::mpsc::Receiver<crate::bgood::TagRequest>,
    input_n: u64,
    input_h: Sha256,
    alerts: std::io::BufWriter<std::fs::File>,
}

impl Digest {
    /// Subscribes to everything and starts the frame thread. `events`: the window, to pick the
    /// busiest symbols' charts to watch.
    pub(super) fn start(
        market: &Market,
        dir: std::path::PathBuf,
        events: &[(i64, u32, u32, MarketEvent)],
    ) -> Digest {
        std::fs::create_dir_all(&dir).expect("digest dir");
        let watch_n: usize = env("BENCH_WATCH")
            .and_then(|v| v.parse().ok())
            .unwrap_or(40);
        let mut counts: HashMap<&str, u64> = HashMap::new();
        for (_, _, _, e) in events {
            if let MarketEvent::Trade(t) = e {
                *counts.entry(t.symbol.as_str()).or_default() += 1;
            }
        }
        let mut by: Vec<(&str, u64)> = counts.into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let watched: Vec<String> = by
            .iter()
            .take(watch_n)
            .map(|(s, _)| s.to_string())
            .collect();
        let mut guards: Vec<Box<dyn std::any::Any + Send>> = vec![
            Box::new(market.quotes_subscribe()),
            Box::new(market.pressure_subscribe()),
            Box::new(market.rocket_subscribe()),
            Box::new(market.movers_subscribe()),
            Box::new(market.detection_subscribe()),
            Box::new(market.ross_subscribe()),
            Box::new(market.favorites_subscribe()),
            Box::new(market.symbols_subscribe()),
            Box::new(market.hod_subscribe()),
            Box::new(market.pending_subscribe()),
            Box::new(market.prewatch_subscribe()),
        ];
        for k in SessionKind::ALL {
            guards.push(Box::new(market.movers_session_subscribe(k)));
        }
        for s in &watched {
            guards.push(Box::new(market.chart_watch(s)));
        }
        market.set_favorites(watched.iter().take(8).cloned().collect());
        let (sink, inputs, runners, tags) = crate::alerts::AlertSink::for_bench(1 << 22);
        market.attach_alerts(sink);
        let mut rx = market.subscribe();
        let path = dir.join("frames.tsv");
        let frames = std::thread::Builder::new()
            .name("bench-digest".into())
            .spawn(move || {
                let mut out = std::io::BufWriter::new(std::fs::File::create(path).expect("frames"));
                let mut f = Frames::default();
                loop {
                    match rx.blocking_recv() {
                        Ok(o) if o.seq == u64::MAX => break,
                        Ok(o) => {
                            let (k, text, whole) = kind_of(&o.kind);
                            let e = f.kinds.entry(k).or_default();
                            e.n += 1;
                            e.h.update(o.seq.to_le_bytes());
                            e.h.update(text.as_bytes());
                            e.h.update([0]);
                            if whole {
                                writeln!(out, "{}\t{k}\t{text}", o.seq).expect("frames");
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => f.lagged += n,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                f
            })
            .expect("digest thread");
        let alerts =
            std::io::BufWriter::new(std::fs::File::create(dir.join("alerts.tsv")).expect("alerts"));
        eprintln!(
            "bench: digest into {} ({} charts watched)",
            dir.display(),
            watched.len()
        );
        Digest {
            dir,
            _guards: guards,
            watched,
            frames: Some(frames),
            inputs,
            runners,
            tags,
            input_n: 0,
            input_h: Sha256::new(),
            alerts,
        }
    }

    /// Takes what the alerts side was offered so far (once a played second, so the channels
    /// never fill).
    pub(super) fn drain_alerts(&mut self) {
        while let Ok(i) = self.inputs.try_recv() {
            self.input_n += 1;
            self.input_h.update(format!("{i:?}\n").as_bytes());
        }
        while let Ok(n) = self.runners.try_recv() {
            writeln!(self.alerts, "runner\t{n:?}").expect("alerts");
        }
        while let Ok(t) = self.tags.try_recv() {
            writeln!(self.alerts, "tag\t{t:?}").expect("alerts");
        }
    }

    /// The final snapshots, then the summary (`digest.json`).
    pub(super) fn finish(mut self, market: &Market) {
        self.drain_alerts();
        let mut snaps: Vec<(String, String)> = vec![
            ("rocket".into(), market.rocket_snapshot().1),
            ("movers".into(), market.movers_snapshot().1),
            ("pressure".into(), market.pressure_snapshot().1),
            ("quotes".into(), market.quotes_snapshot().1),
            ("ross".into(), market.ross_snapshot().1),
            ("detection".into(), market.detection_snapshot().2),
            ("favorites".into(), market.favorites_snapshot().1),
            ("symbols".into(), market.symbols_snapshot().1),
            ("hod".into(), market.hod_snapshot()),
            ("pending".into(), market.pending_snapshot()),
            ("prewatch".into(), market.prewatch_snapshot()),
        ];
        for k in SessionKind::ALL {
            snaps.push((
                format!("movers_session_{k:?}"),
                market.movers_session_snapshot(k).1,
            ));
        }
        for s in &self.watched {
            for tf in [Timeframe::S10, Timeframe::M1, Timeframe::M5] {
                if let Ok(o) = market.snapshot(s, tf, market.default_bin()) {
                    snaps.push((
                        format!("chart {s} {tf:?}"),
                        format!("{}\n{}", o.json, o.tape.join("\n")),
                    ));
                }
            }
            snaps.push((format!("context {s}"), market.context_decision(s)));
        }
        let mut sf = std::io::BufWriter::new(
            std::fs::File::create(self.dir.join("snapshots.tsv")).expect("snaps"),
        );
        let mut sh = BTreeMap::new();
        for (k, v) in &snaps {
            writeln!(sf, "{k}\t{}", v.replace('\n', "\\n")).expect("snaps");
            let mut h = Sha256::new();
            h.update(v.as_bytes());
            sh.insert(k.clone(), hex(h));
        }
        drop(sf);
        self.alerts.flush().expect("alerts");
        // The frame thread stops at a sentinel sent behind everything else.
        let _ = market.0.tx.send(Arc::new(Outbound {
            seq: u64::MAX,
            kind: OutKind::Resync,
        }));
        let frames = self
            .frames
            .take()
            .expect("frame thread")
            .join()
            .expect("frame thread");
        let kinds: BTreeMap<&str, Value> = frames
            .kinds
            .into_iter()
            .map(|(k, v)| (k, json!({"n": v.n, "sha256": hex(v.h)})))
            .collect();
        let summary = json!({
            "lanes": market.ingest_lanes(),
            "frames_lagged": frames.lagged,
            "frames": kinds,
            "alert_inputs": {"n": self.input_n, "sha256": hex(self.input_h)},
            "snapshots": sh,
        });
        std::fs::write(
            self.dir.join("digest.json"),
            serde_json::to_string_pretty(&summary).expect("json"),
        )
        .expect("digest.json");
    }
}
