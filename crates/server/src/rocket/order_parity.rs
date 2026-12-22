//! Differential replay of the precursor features: the same constructed prints applied in
//! EXECUTION order (the research's: sorted by `(event_ts, source_seq)`, each available at its
//! execution time) and in ARRIVAL order (the live tape's: sorted by `receive_ts`, each available
//! when it arrives), through a real [`RocketBoard`].
//!
//! # What this measures, and what it does not
//!
//! It measures how far the live features, scorer inputs, scores and an illustrative decision can
//! diverge from execution order on a handful of FIXED, CONSTRUCTED permutations. The prints and
//! their delays are invented. Nothing here says how often reordering happens on the live feed
//! (the historical study had no receive timestamps), whether either order predicts better, or
//! anything about live delivery. It changes no runtime code: no scorer, gate, threshold or feed.
//!
//! # How
//!
//! Every feature vector is captured by a recording scorer at the moment `RocketBoard::barrier`
//! hands it to `score`, so a snapshot is what the board saw when it processed that barrier; past
//! barriers are never recomputed for comparison (one check recomputes on purpose, to show such a
//! recomputation WOULD differ). Ticks fall 1 s after each 15 s slot boundary, as the quotes task's
//! do. Every field of [`Features`] is compared bit for bit (`NaN` equals `NaN`); each case lists
//! the fields it allows to differ, and any other difference fails the test.
//!
//! The decision check uses [`Upt3Stub`], a stub that scores `upt3` itself against a fixed 0.9.
//! It is ILLUSTRATIVE ONLY: it shows a `upt3` divergence can reach an alert through the board's
//! real threshold path. It is not a strategy, and no real R2 threshold crossing is required or
//! claimed. R0, R2 and the placeholder are evaluated on the captured snapshots (R2 by the
//! embedded pure-Rust evaluator, no LightGBM), and their scores are reported.
//!
//! Run (prints the per-barrier report):
//!
//! ```text
//! cargo test -p stockwatcher-server --lib rocket::order_parity -- --nocapture --test-threads=1
//! ```

use std::sync::{Arc, Mutex};

use super::features::{Barrier, FEATS, features, settle};
use super::r0::PrecursorsR0;
use super::r2::PrecursorsR2;
use super::*;
use crate::quotes::Counted;
use market_events::session::et;
use market_events::{Price, Trade};

const BOTH: Counted = Counted {
    ohlc: true,
    volume: true,
};
const S: i64 = 1_000_000_000;
const MS: i64 = 1_000_000;
const SYM: &str = "ORDR";
/// The illustrative stub's fixed threshold on `upt3`.
const STUB_THRESHOLD: f64 = 0.9;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 16).unwrap()
}

fn at(h: u32, m: u32, s: u32) -> i64 {
    et(day(), h, m, s, 0).unwrap().0
}

fn hms(ns: i64) -> String {
    let s = (ns - at(0, 0, 0)).div_euclid(S);
    let frac = (ns - at(0, 0, 0)).rem_euclid(S) / MS;
    format!("{:02}:{:02}:{:02}.{frac:03}", s / 3600, s / 60 % 60, s % 60)
}

/// One constructed print: when it executed, its tie-break, and when it arrived.
#[derive(Clone, Copy, Debug)]
struct Ev {
    exec: i64,
    seq: u64,
    price: f64,
    size: u64,
    recv: i64,
}

fn ev(exec: i64, seq: u64, price: f64, size: u64, recv: i64) -> Ev {
    Ev {
        exec,
        seq,
        price,
        size,
        recv,
    }
}

/// 30 minutes of one quiet print per slot at $2.00 (09:00–09:30), arriving 50 ms after it
/// executed: a unit symbol with a prior window and a tick rule still at zero (no price change).
fn warmup() -> Vec<Ev> {
    let mut out = Vec::new();
    let mut t = at(9, 0, 1);
    let mut seq = 1;
    while t < at(9, 30, 0) {
        out.push(ev(t, seq, 2.00, 100, t + 50 * MS));
        t += 15 * S;
        seq += 1;
    }
    out
}

fn with_warmup(evs: &[Ev]) -> Vec<Ev> {
    let mut v = warmup();
    v.extend_from_slice(evs);
    v
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Execution,
    Arrival,
}

fn trade(e: &Ev) -> Trade {
    let mut t = Trade::new(
        SYM,
        UnixNanos(e.exec),
        Price::from_micros((e.price * 1e6).round() as i64),
        e.size,
        e.seq,
    );
    t.receive_ts = Some(UnixNanos(e.recv));
    t
}

/// The prints in `order`, each with the time it becomes available to the board.
fn sequence(evs: &[Ev], order: Order) -> Vec<(i64, Ev)> {
    match order {
        Order::Execution => {
            let mut v = evs.to_vec();
            // The explicit reference tie-break: execution time, then the source sequence.
            v.sort_by_key(|e| (e.exec, e.seq));
            v.into_iter().map(|e| (e.exec, e)).collect()
        }
        Order::Arrival => {
            let mut v: Vec<(usize, Ev)> = evs.iter().copied().enumerate().collect();
            // Delivery order; equal receive times keep the listed order (stable).
            v.sort_by_key(|(i, e)| (e.recv, *i));
            v.into_iter().map(|(_, e)| (e.recv, e)).collect()
        }
    }
}

const END_H: (u32, u32, u32) = (9, 40, 1);

/// Plays the prints into a fresh board, ticking 1 s after every slot boundary from 09:00:16.
fn drive(evs: &[Ev], order: Order, scorer: Arc<dyn RocketScorer>, policy: Policy) -> RocketBoard {
    let seq = sequence(evs, order);
    let mut b = RocketBoard::new(true, scorer, policy);
    let mut i = 0;
    let mut t = at(9, 0, 16);
    let end = at(END_H.0, END_H.1, END_H.2);
    while t < end {
        while i < seq.len() && seq[i].0 < t {
            b.apply_trade(&trade(&seq[i].1), BOTH);
            i += 1;
        }
        b.tick(t, |_| None);
        t += 15 * S;
    }
    assert_eq!(i, seq.len(), "every print was applied before the end");
    b
}

/// ILLUSTRATIVE stub, not a strategy: scores `upt3` itself (fixed threshold
/// [`STUB_THRESHOLD`]) and records every feature vector exactly as the board passes it in.
struct Upt3Stub {
    seen: Arc<Mutex<Vec<Features>>>,
}

impl RocketScorer for Upt3Stub {
    fn id(&self) -> &str {
        "upt3-stub-illustrative"
    }
    fn version(&self) -> &str {
        "t1"
    }
    fn placeholder(&self) -> bool {
        true
    }
    fn score(&self, f: &Features) -> Option<f64> {
        self.seen.lock().unwrap().push(f.clone());
        Some(f.x[ix::UPT3])
    }
}

fn stub_policy() -> Policy {
    Policy {
        budget: 10,
        threshold: Some(Threshold::Fixed(STUB_THRESHOLD)),
        ..Policy::default()
    }
}

struct Run {
    snaps: Vec<Features>,
    /// The stub's alerts: (barrier, score).
    alerts: Vec<(i64, f64)>,
    board: RocketBoard,
}

fn record(evs: &[Ev], order: Order) -> Run {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let board = drive(
        evs,
        order,
        Arc::new(Upt3Stub { seen: seen.clone() }),
        stub_policy(),
    );
    let snaps = seen.lock().unwrap().clone();
    let alerts = board
        .alerts()
        .iter()
        .filter(|a| &*a.symbol == SYM)
        .map(|a| (a.at_ns, a.score))
        .collect();
    Run {
        snaps,
        alerts,
        board,
    }
}

/// R0's own board decisions (its frozen threshold), for the negative control.
fn r0_alerts(evs: &[Ev], order: Order) -> Vec<(i64, u64)> {
    let b = drive(evs, order, Arc::new(PrecursorsR0), Policy::default());
    b.alerts()
        .iter()
        .map(|a| (a.at_ns, a.score.to_bits()))
        .collect()
}

fn same_f(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn same_o(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => same_f(x, y),
        (None, None) => true,
        _ => false,
    }
}

/// Every field of [`Features`] that differs, by name (`x` by the research names).
fn diff(a: &Features, b: &Features) -> Vec<&'static str> {
    assert_eq!(a.symbol, b.symbol);
    assert_eq!(a.at_ns, b.at_ns);
    assert_eq!(a.slot, b.slot);
    let mut d = Vec::new();
    for (i, name) in FEATS.iter().enumerate() {
        if !same_f(a.x[i], b.x[i]) {
            d.push(*name);
        }
    }
    let scalars: [(&'static str, f64, f64); 9] = [
        ("price", a.price, b.price),
        ("ret30", a.ret30, b.ret30),
        ("bar_volume", a.bar_volume, b.bar_volume),
        ("bar_trades", a.bar_trades, b.bar_trades),
        ("vol3", a.vol3, b.vol3),
        ("vol3_prior", a.vol3_prior, b.vol3_prior),
        ("day_high", a.day_high, b.day_high),
        ("vwap_level", a.vwap, b.vwap),
        (
            "minutes_in_session",
            a.minutes_in_session,
            b.minutes_in_session,
        ),
    ];
    for (n, x, y) in scalars {
        if !same_f(x, y) {
            d.push(n);
        }
    }
    if !same_o(a.prev_close, b.prev_close) {
        d.push("prev_close");
    }
    if a.session != b.session {
        d.push("session");
    }
    d
}

/// One barrier of the comparison.
struct Row {
    at_ns: i64,
    diffs: Vec<&'static str>,
    upt3: (f64, f64),
    price: (f64, f64),
    r0: (Option<f64>, Option<f64>),
    r2: (Option<f64>, Option<f64>),
    b2: (Option<f64>, Option<f64>),
    reasons_differ: bool,
}

fn compare(name: &str, exec: &Run, arr: &Run) -> Vec<Row> {
    let ex: Vec<i64> = exec.snaps.iter().map(|f| f.at_ns).collect();
    let ar: Vec<i64> = arr.snaps.iter().map(|f| f.at_ns).collect();
    assert_eq!(ex, ar, "{name}: both orders scored the same barriers");
    let r2 = PrecursorsR2::new();
    let rows: Vec<Row> = exec
        .snaps
        .iter()
        .zip(arr.snaps.iter())
        .map(|(a, b)| Row {
            at_ns: a.at_ns,
            diffs: diff(a, b),
            upt3: (a.x[ix::UPT3], b.x[ix::UPT3]),
            price: (a.price, b.price),
            r0: (PrecursorsR0.score(a), PrecursorsR0.score(b)),
            r2: (r2.score(a), r2.score(b)),
            b2: (PlaceholderB2.score(a), PlaceholderB2.score(b)),
            reasons_differ: standard_reasons(a) != standard_reasons(b),
        })
        .collect();
    let f = |o: Option<f64>| o.map_or("-".to_string(), |v| format!("{v:.6}"));
    eprintln!("\n== {name}: {} barriers scored", rows.len());
    eprintln!(
        "   stub alerts  exec {:?}",
        exec.alerts.iter().map(|a| hms(a.0)).collect::<Vec<_>>()
    );
    eprintln!(
        "   stub alerts  arr  {:?}",
        arr.alerts.iter().map(|a| hms(a.0)).collect::<Vec<_>>()
    );
    for r in rows
        .iter()
        .filter(|r| !r.diffs.is_empty() || !same_o(r.r2.0, r.r2.1))
    {
        eprintln!(
            "   {} upt3 {:.4}/{:.4} price {:.4}/{:.4} r2 {}/{} r0 {}/{} b2 {}/{} reasons_differ={} diffs={:?}",
            hms(r.at_ns),
            r.upt3.0,
            r.upt3.1,
            r.price.0,
            r.price.1,
            f(r.r2.0),
            f(r.r2.1),
            f(r.r0.0),
            f(r.r0.1),
            f(r.b2.0),
            f(r.b2.1),
            r.reasons_differ,
            r.diffs
        );
    }
    // Scores are functions of the snapshot: equal snapshots give equal scores, always.
    for r in &rows {
        if r.diffs.is_empty() {
            assert!(same_o(r.r0.0, r.r0.1) && same_o(r.r2.0, r.r2.1) && same_o(r.b2.0, r.b2.1));
            assert!(!r.reasons_differ);
        }
    }
    rows
}

fn assert_allowed(name: &str, rows: &[Row], allowed: &[&str]) {
    for r in rows {
        let extra: Vec<_> = r.diffs.iter().filter(|d| !allowed.contains(d)).collect();
        assert!(
            extra.is_empty(),
            "{name} {}: unexpected differences {extra:?} (all: {:?})",
            hms(r.at_ns),
            r.diffs
        );
    }
}

fn row(rows: &[Row], at_ns: i64) -> &Row {
    rows.iter()
        .find(|r| r.at_ns == at_ns)
        .unwrap_or_else(|| panic!("no barrier at {}", hms(at_ns)))
}

/// The barrier (end) of the slot holding `t`.
fn barrier_of(t: i64) -> i64 {
    let t0 = at(4, 0, 0);
    t0 + ((t - t0).div_euclid(15 * S) + 1) * 15 * S
}

// ---------------------------------------------------------------------------------------------
// The constructed cases. Slot S0 = [09:30:00, 09:30:15), barrier 09:30:15, ticked 09:30:16.
// ---------------------------------------------------------------------------------------------

/// Case C's prints: e1 and L execute in S0, e2 in S1, z1 in S2, z2 in S3. L arrives LATE (after
/// S0's barrier was processed, before S1's). `l_recv` = None leaves L out (the causal control).
fn case_c(l_recv: Option<i64>, prompt: bool) -> Vec<Ev> {
    let d = |t: i64| t + 100 * MS;
    let mut v = vec![ev(at(9, 30, 5), 1001, 2.20, 1000, d(at(9, 30, 5)))];
    let l_exec = at(9, 30, 10);
    if let Some(r) = l_recv {
        v.push(ev(
            l_exec,
            1002,
            2.10,
            1000,
            if prompt { d(l_exec) } else { r },
        ));
    }
    v.push(ev(at(9, 30, 20), 1003, 2.30, 1000, d(at(9, 30, 20))));
    v.push(ev(at(9, 30, 35), 1004, 2.20, 1000, d(at(9, 30, 35))));
    v.push(ev(at(9, 30, 50), 1005, 2.20, 1000, d(at(9, 30, 50))));
    with_warmup(&v)
}

const L_RECV: (u32, u32, u32) = (9, 30, 25);

/// (a) In order: arrival order equals execution order (every print arrives 100 ms after it
/// executed, before the next one executes). Every snapshot, score and decision is bit-identical.
#[test]
fn in_order_arrival_is_bit_identical_to_execution_order() {
    let evs = case_c(Some(0), true);
    let e = record(&evs, Order::Execution);
    let a = record(&evs, Order::Arrival);
    let rows = compare("(a) in order", &e, &a);
    assert!(rows.len() > 100, "the warm-up makes every barrier a unit");
    assert_allowed("(a) in order", &rows, &[]);
    assert_eq!(e.alerts.len(), a.alerts.len());
    for (x, y) in e.alerts.iter().zip(&a.alerts) {
        assert_eq!(x.0, y.0);
        assert_eq!(x.1.to_bits(), y.1.to_bits());
    }
    assert_eq!(
        r0_alerts(&evs, Order::Execution),
        r0_alerts(&evs, Order::Arrival)
    );
}

/// (b) Two prints of ONE slot swapped in delivery: e1 ($2.05, 09:30:03) arrives after e2 ($2.10,
/// 09:30:08), both before the barrier. The slot is never "late" (`features.rs` only flags a print
/// whose slot is older than the newest), yet the tick rule sees $2.00 → $2.10 ↑, $2.10 → $2.05 ↓
/// instead of ↑ ↑ (upt3 0.5 against 1.0), and the bar's close is the LAST ARRIVAL ($2.05, not
/// $2.10), which moves every price-derived feature too.
#[test]
fn an_intra_slot_swap_changes_upt3_and_the_close() {
    let ms = |t: i64, m: i64| t + m * MS;
    let evs = with_warmup(&[
        ev(at(9, 30, 3), 1001, 2.05, 1000, ms(at(9, 30, 9), 0)),
        ev(at(9, 30, 8), 1002, 2.10, 1000, ms(at(9, 30, 8), 100)),
    ]);
    let e = record(&evs, Order::Execution);
    let a = record(&evs, Order::Arrival);
    let rows = compare("(b) intra-slot swap", &e, &a);
    let r = row(&rows, at(9, 30, 15));
    assert_eq!(r.upt3, (1.0, 0.5));
    assert_eq!(r.price, (2.10f32 as f64, 2.05f32 as f64));
    // The close drives price/logp/ret*/ret30/dhi/vwap; nothing volume-, range- or count-based
    // differs (same prints, same slot, same high and low).
    assert_allowed(
        "(b) intra-slot swap",
        &rows,
        &[
            "upt3",
            "price",
            "logp",
            "ret1",
            "ret3",
            "ret5",
            "ret15",
            "ret30",
            "dhi",
            "vwap",
            "vwap_level",
        ],
    );
    // Illustrative decision: the stub alerts at S0 in execution order only.
    assert_eq!(
        e.alerts.iter().map(|x| x.0).collect::<Vec<_>>(),
        vec![at(9, 30, 15)]
    );
    assert!(a.alerts.is_empty());
}

/// (c) A print from an EARLIER slot arriving after that slot's barrier (L: executed 09:30:10 in
/// S0, delivered 09:30:25) changes later barriers through three channels:
///
/// - availability: S0's barrier saw e1 only in arrival order, e1 and L in execution order;
/// - L's own classification (against the print that arrived before it, not the one executed
///   before it);
/// - the forward leak: L becomes the tick reference, so z1 ($2.20, S2, not late itself) is ↑
///   against L's $2.10 instead of ↓ against e2's $2.30, and z2 (zero tick) inherits that ↑.
#[test]
fn a_late_print_leaks_into_later_slots_but_never_revises_a_processed_barrier() {
    let l_recv = at(L_RECV.0, L_RECV.1, L_RECV.2);
    let evs = case_c(Some(l_recv), false);
    let e = record(&evs, Order::Execution);
    let a = record(&evs, Order::Arrival);
    let rows = compare("(c) cross-slot late print", &e, &a);

    // Causality, against the no-late control: in arrival order, every barrier processed before
    // L arrived is bit-identical to a run in which L never arrives.
    let control = record(&case_c(None, false), Order::Arrival);
    let before: Vec<&Features> = a.snaps.iter().filter(|f| f.at_ns + S <= l_recv).collect();
    assert!(
        before.iter().any(|f| f.at_ns == at(9, 30, 15)),
        "S0 was processed before L arrived"
    );
    for f in &before {
        let c = control
            .snaps
            .iter()
            .find(|c| c.at_ns == f.at_ns)
            .expect("the control scored it");
        assert!(diff(f, c).is_empty(), "{}: {:?}", hms(f.at_ns), diff(f, c));
    }
    // The test has teeth: the tape's S0 bar now holds L (its close is L's $2.10, the last
    // arrival), so anything recomputed from the final tape would not be what S0's barrier saw
    // ($2.20). `features` itself refuses a barrier older than the symbol's last traded slot, so
    // a past barrier cannot even be recomputed through it.
    let mut board = a.board;
    let (t0, ord) = board.tape.day(day());
    let s0 = (at(9, 30, 0) - t0).div_euclid(features::BAR_NS);
    let bar = Barrier::new(t0, ord, s0);
    let i = *board.tape.index.get(SYM).unwrap();
    settle(&mut board.tape.syms[i], &bar);
    assert!(features(&board.tape.syms[i], &bar, || None).is_none());
    let snap = a.snaps.iter().find(|f| f.at_ns == at(9, 30, 15)).unwrap();
    assert_eq!(snap.price, 2.20f32 as f64, "S0's barrier saw e1's close");
    assert_eq!(
        features::exact_bar_close(board.tape.sym(SYM).unwrap(), features::key_of(ord, s0)),
        Some(2_100_000),
        "the tape's S0 bar now closes at L, which arrived after the barrier"
    );

    // S0 (availability): execution order has L, arrival order not yet.
    let r0 = row(&rows, at(9, 30, 15));
    assert_eq!(r0.upt3, (0.5, 1.0));
    assert!(r0.diffs.contains(&"bar_volume") && r0.diffs.contains(&"vr1"));
    // S2 and S3: the forward leak. Same prints on both sides by then, yet z1/z2 flip.
    let s2 = row(&rows, barrier_of(at(9, 30, 35)));
    assert!(
        s2.upt3.1 > s2.upt3.0,
        "z1 classified up after L: {:?}",
        s2.upt3
    );
    let s3 = row(&rows, barrier_of(at(9, 30, 50)));
    assert!(
        s3.upt3.1 > s3.upt3.0,
        "z2 (zero tick) inherits L's direction: {:?}",
        s3.upt3
    );
    for r in rows.iter().filter(|r| r.at_ns > l_recv) {
        // After L arrived both sides hold the same prints: only the tick rule (and anything
        // derived from it) may differ.
        assert!(
            r.diffs.iter().all(|d| *d == "upt3"),
            "{}: {:?}",
            hms(r.at_ns),
            r.diffs
        );
    }
    // 12 slots after z2's slot the window no longer holds a differently classified print.
    let quiet = barrier_of(at(9, 30, 50)) + 12 * 15 * S;
    assert!(
        rows.iter()
            .filter(|r| r.at_ns >= quiet)
            .all(|r| r.diffs.is_empty())
    );
    assert_allowed(
        "(c) cross-slot late print",
        &rows,
        &[
            "upt3",
            "price",
            "logp",
            "ret1",
            "ret3",
            "ret5",
            "ret15",
            "ret30",
            "dhi",
            "vwap",
            "vwap_level",
            "vr1",
            "vr3",
            "vr5",
            "tr3",
            "dv5",
            "bar_volume",
            "bar_trades",
            "vol3",
        ],
    );
    // R0's own decisions: it does not read upt3; report and compare its board alerts.
    let r0e = r0_alerts(&evs, Order::Execution);
    let r0a = r0_alerts(&evs, Order::Arrival);
    eprintln!("   R0 board alerts exec {} arr {}", r0e.len(), r0a.len());
}

/// (d) Equal execution times. The reference order is `(event_ts, source_seq)`; arrival delivers
/// the higher sequence first. With equal prices the order cannot matter; with different prices
/// it changes both the tick rule and the close, by construction (execution order itself is only
/// defined here by the tie-break).
#[test]
fn equal_timestamps_follow_the_source_seq_tie_break() {
    let t = at(9, 30, 5);
    let same = with_warmup(&[
        ev(t, 1001, 2.10, 1000, t + 200 * MS),
        ev(t, 1002, 2.10, 500, t + 100 * MS),
    ]);
    let e = record(&same, Order::Execution);
    let a = record(&same, Order::Arrival);
    let rows = compare("(d1) equal ts, equal price", &e, &a);
    assert_allowed("(d1) equal ts, equal price", &rows, &[]);

    let differ = with_warmup(&[
        ev(t, 1001, 2.10, 1000, t + 200 * MS),
        ev(t, 1002, 2.05, 1000, t + 100 * MS),
    ]);
    // The reference really is ordered by source_seq, whatever the listed order.
    let seq = sequence(&differ, Order::Execution);
    assert_eq!(
        seq.iter()
            .rev()
            .take(2)
            .map(|x| x.1.seq)
            .collect::<Vec<_>>(),
        vec![1002, 1001]
    );
    let e = record(&differ, Order::Execution);
    let a = record(&differ, Order::Arrival);
    let rows = compare("(d2) equal ts, different price", &e, &a);
    let r = row(&rows, at(9, 30, 15));
    // Execution: $2.10 ↑ then $2.05 ↓ (0.5), close $2.05. Arrival: $2.05 ↑ then $2.10 ↑ (1.0),
    // close $2.10.
    assert_eq!(r.upt3, (0.5, 1.0));
    assert_eq!(r.price, (2.05f32 as f64, 2.10f32 as f64));
    assert_allowed(
        "(d2) equal ts, different price",
        &rows,
        &[
            "upt3",
            "price",
            "logp",
            "ret1",
            "ret3",
            "ret5",
            "ret15",
            "ret30",
            "dhi",
            "vwap",
            "vwap_level",
        ],
    );
}
