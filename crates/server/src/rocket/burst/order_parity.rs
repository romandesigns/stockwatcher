//! Differential replay of the burst detector: the same constructed prints applied in EXECUTION
//! order (sorted by `(event_ts, source_seq)`, each available at its execution time) and in
//! ARRIVAL order (sorted by `receive_ts`, each available when it arrives), through a real
//! [`BurstDetector`] with the default policy and the embedded `v3_5` model.
//!
//! # What this measures, and what it does not
//!
//! How far the gate passes, the 34 features (`nsw15` = `x[16]`, the sweep-second count, in
//! particular), the model's rounded inputs, its score and the alerts can diverge between the two
//! orders on a few FIXED, CONSTRUCTED tapes. The prints and delays are invented: nothing here
//! says how often this happens live, whether either order predicts better, or which
//! configuration is deployed (`BURST_ALERTS`, `BURST_ALERTS_PER_DAY`, `BURST_THRESHOLD`). No real
//! alert flip is required or claimed. No runtime code changes.
//!
//! # Semantics exercised (module docs, "Differences from the research")
//!
//! - Within a second, the tick direction (`upv`/`dnv`), the second's first/last volume price
//!   (`first`/`last_v`), new highs (`nh`), the up-tick run and the last price follow ARRIVAL
//!   order; `sweep()` reads the first four.
//! - A print stamped in an already-finished second is counted in the OPEN second
//!   (`k.max(self.fin)`), never in its own; a finished second is never revised.
//! - The reference tie-break for equal execution times is `source_seq`. The research's own
//!   harness sorted by `event_ts` alone (a stable sort keeping its load order), so the tie-break is
//!   this test's declared reference, not a proven research order.
//!
//! Snapshots are the detector's own capture ([`BurstDetector::capture`]): every gate pass as
//! `check` computed it at `w + 1 s`, never recomputed.
//!
//! ```text
//! cargo test -p stockwatcher-server --lib rocket::burst::order_parity -- --nocapture --test-threads=1
//! ```

use super::*;
use market_events::session::et;
use market_events::{Price, Trade};

const BOTH: Counted = Counted {
    ohlc: true,
    volume: true,
};
const MS: i64 = 1_000_000;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 21).unwrap()
}

fn at(h: u32, m: u32, s: u32) -> i64 {
    et(day(), h, m, s, 0).unwrap().0
}

fn hms(ns: i64) -> String {
    let s = (ns - at(0, 0, 0)).div_euclid(SEC);
    let ms = (ns - at(0, 0, 0)).rem_euclid(SEC) / MS;
    format!("{:02}:{:02}:{:02}.{ms:03}", s / 3600, s / 60 % 60, s % 60)
}

fn pc(_: &str) -> Option<f64> {
    Some(1.0)
}

#[derive(Clone, Debug)]
struct Ev {
    exec: i64,
    seq: u64,
    price: f64,
    size: u64,
    ex: &'static str,
    recv: i64,
}

fn ev(exec: i64, seq: u64, price: f64, size: u64, ex: &'static str, recv: i64) -> Ev {
    Ev {
        exec,
        seq,
        price,
        size,
        ex,
        recv,
    }
}

fn trade(e: &Ev) -> Trade {
    let mut t = Trade::new(
        "BRST",
        UnixNanos(e.exec),
        Price::from_micros((e.price * 1e6).round() as i64),
        e.size,
        e.seq,
    );
    t.exchange = e.ex.into();
    t.receive_ts = Some(UnixNanos(e.recv));
    t
}

/// The burst's first second: 05:30:00 ET, after a 30-minute quiet base.
fn b0() -> i64 {
    at(5, 30, 0)
}

/// 30 minutes of one quiet $1.00 × 100 print every 15 s from 05:00 (venue V), then a burst:
/// three prints a second for four seconds (05:30:00–05:30:03), rising by a cent each, 5,000
/// shares, venues Q/P/N in turn. In execution order every burst second is a sweep second
/// (≥ 3 trades, ≥ 2 venues, last > first, all up-volume). Every print arrives 50 ms after it
/// executed.
fn tape() -> Vec<Ev> {
    let mut v: Vec<Ev> = (0..120)
        .map(|k| {
            let t = at(5, 0, 0) + k * 15 * SEC;
            ev(t, 1 + k as u64, 1.00, 100, "V", t + 50 * MS)
        })
        .collect();
    let ex = ["Q", "P", "N"];
    for s in 0..4 {
        for j in 0..3 {
            let n = s * 3 + j;
            let t = b0() + s * SEC + (100 + 300 * j) * MS;
            v.push(ev(
                t,
                1000 + n as u64,
                1.02 + 0.01 * n as f64,
                5_000,
                ex[j as usize],
                t + 50 * MS,
            ));
        }
    }
    v
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    Execution,
    Arrival,
}

fn sequence(evs: &[Ev], order: Order) -> Vec<(i64, Ev)> {
    match order {
        Order::Execution => {
            let mut v = evs.to_vec();
            v.sort_by_key(|e| (e.exec, e.seq));
            v.into_iter().map(|e| (e.exec, e)).collect()
        }
        Order::Arrival => {
            let mut v: Vec<(usize, Ev)> = evs.iter().cloned().enumerate().collect();
            v.sort_by_key(|(i, e)| (e.recv, *i));
            v.into_iter().map(|(_, e)| (e.recv, e)).collect()
        }
    }
}

struct Run {
    /// Every gate pass, as `check` computed it (the detector's capture).
    passes: Vec<Pass>,
    /// The alerts: (alert time, score).
    alerts: Vec<(i64, f64)>,
}

/// Every 5 s boundary `w` from 05:00 to 05:31, checked at `w + 1 s` with the prints available
/// by then (as `burst::tests::drive`, with the availability time of `order`).
fn run(evs: &[Ev], order: Order) -> Run {
    let seq = sequence(evs, order);
    let mut d = BurstDetector::new(BurstPolicy::default());
    d.capture();
    let mut alerts = Vec::new();
    let mut i = 0;
    let mut w = at(5, 0, 0);
    while w <= at(5, 31, 0) {
        let now = w + SETTLE_NS;
        while i < seq.len() && seq[i].0 <= now {
            d.apply_trade(&trade(&seq[i].1), BOTH);
            i += 1;
        }
        for a in d.tick(now, &pc) {
            alerts.push((a.at_ns, a.pass.score));
        }
        w += 5 * SEC;
    }
    assert_eq!(i, seq.len(), "every print applied");
    Run {
        passes: d.take_captured(),
        alerts,
    }
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// Every differing field of two passes at the same boundary: `x.<feat>`, `in.<feat>` (the
/// model's rounded input), and the pass's own fields.
fn diff(a: &Pass, b: &Pass) -> Vec<String> {
    assert_eq!(a.t_ns, b.t_ns);
    let mut d = Vec::new();
    for (i, name) in FEATS.iter().enumerate() {
        if !same(a.x[i], b.x[i]) {
            d.push(format!("x.{name}"));
        }
    }
    for (i, name) in FEATS.iter().enumerate() {
        if !same(a.input[i], b.input[i]) {
            d.push(format!("in.{name}"));
        }
    }
    for (n, x, y) in [
        ("score", a.score, b.score),
        ("last", a.last, b.last),
        ("rate_x", a.rate_x, b.rate_x),
        ("ep_ref", a.ep_ref, b.ep_ref),
        ("new_highs", a.new_highs, b.new_highs),
        ("sweeps", a.sweeps, b.sweeps),
        ("buy15", a.buy15, b.buy15),
        ("blk15", a.blk15, b.blk15),
    ] {
        if !same(x, y) {
            d.push(n.to_string());
        }
    }
    if a.ep_start_ns != b.ep_start_ns {
        d.push("ep_start_ns".into());
    }
    d
}

/// A boundary passed in both runs: its time, differences, and (score, last) on each side.
type BothRow = (i64, Vec<String>, (f64, f64), (f64, f64));

struct Cmp {
    /// Boundaries passed in both, with their differences.
    rows: Vec<BothRow>,
    only_exec: Vec<i64>,
    only_arr: Vec<i64>,
}

fn compare(name: &str, e: &Run, a: &Run) -> Cmp {
    let theta = BurstPolicy::default().threshold;
    let mut rows = Vec::new();
    let mut only_exec = Vec::new();
    for p in &e.passes {
        match a.passes.iter().find(|q| q.t_ns == p.t_ns) {
            Some(q) => rows.push((p.t_ns, diff(p, q), (p.x[16], q.x[16]), (p.score, q.score))),
            None => only_exec.push(p.t_ns),
        }
    }
    let only_arr: Vec<i64> = a
        .passes
        .iter()
        .filter(|q| !e.passes.iter().any(|p| p.t_ns == q.t_ns))
        .map(|q| q.t_ns)
        .collect();
    eprintln!(
        "\n== {name}: gate passes exec {} arr {} (θ = {theta})",
        e.passes.len(),
        a.passes.len()
    );
    eprintln!(
        "   alerts exec {:?}",
        e.alerts.iter().map(|x| (hms(x.0), x.1)).collect::<Vec<_>>()
    );
    eprintln!(
        "   alerts arr  {:?}",
        a.alerts.iter().map(|x| (hms(x.0), x.1)).collect::<Vec<_>>()
    );
    if !only_exec.is_empty() || !only_arr.is_empty() {
        eprintln!(
            "   passes only in exec {:?}, only in arr {:?}",
            only_exec.iter().map(|t| hms(*t)).collect::<Vec<_>>(),
            only_arr.iter().map(|t| hms(*t)).collect::<Vec<_>>()
        );
    }
    for (t, d, sw, sc) in &rows {
        eprintln!(
            "   w {} nsw15 {}/{} score {:.6}/{:.6} (≥θ {}/{}) diffs={d:?}",
            hms(*t),
            sw.0,
            sw.1,
            sc.0,
            sc.1,
            sc.0 >= theta,
            sc.1 >= theta
        );
    }
    Cmp {
        rows,
        only_exec,
        only_arr,
    }
}

fn row(c: &Cmp, t: i64) -> &BothRow {
    c.rows
        .iter()
        .find(|r| r.0 == t)
        .unwrap_or_else(|| panic!("no pass at {} in both", hms(t)))
}

/// Every difference must be in `allowed` (names as [`diff`] spells them).
fn assert_allowed(name: &str, c: &Cmp, allowed: &[&str]) {
    for (t, d, _, _) in &c.rows {
        let extra: Vec<&String> = d
            .iter()
            .filter(|x| !allowed.contains(&x.as_str()))
            .collect();
        assert!(
            extra.is_empty(),
            "{name} {}: unexpected {extra:?} (all {d:?})",
            hms(*t)
        );
    }
}

/// (a) Arrival order equals execution order: every pass, input, score and alert is bit-identical.
#[test]
fn in_order_arrival_is_bit_identical() {
    let evs = tape();
    let (e, a) = (run(&evs, Order::Execution), run(&evs, Order::Arrival));
    let c = compare("(a) in order", &e, &a);
    assert!(!c.rows.is_empty(), "the burst passes the gate");
    assert!(c.only_exec.is_empty() && c.only_arr.is_empty());
    assert_allowed("(a) in order", &c, &[]);
    assert_eq!(e.alerts.len(), a.alerts.len());
    for (x, y) in e.alerts.iter().zip(&a.alerts) {
        assert_eq!((x.0, x.1.to_bits()), (y.0, y.1.to_bits()));
    }
    // The tape is the one this file claims: four sweep seconds in the 05:30:05 window.
    assert_eq!(row(&c, b0() + 5 * SEC).2.0, 4.0);
}

/// (b) The three prints of ONE second (05:30:01) delivered in reverse, all inside that second.
/// Nothing is late, yet the second's direction ($1.07 ↑ against the previous $1.04, then $1.06 ↓,
/// $1.05 ↓, instead of $1.05/$1.06/$1.07 all ↑), first/last price ($1.07 → $1.05: last < first)
/// and new highs change, so it is no longer a sweep second: `nsw15` 4 → 3.
#[test]
fn an_intra_second_reversal_unsweeps_the_second() {
    let mut evs = tape();
    let s1 = b0() + SEC;
    for e in evs.iter_mut().filter(|e| e.exec >= s1 && e.exec < s1 + SEC) {
        // 05:30:01.1 / .4 / .7 arrive at .95 / .90 / .85: reversed, all before 05:30:02.
        e.recv = s1 + 950 * MS - (e.exec - s1 - 100 * MS) / 6;
    }
    let (e, a) = (run(&evs, Order::Execution), run(&evs, Order::Arrival));
    let c = compare("(b) intra-second reversal", &e, &a);
    let r = row(&c, b0() + 5 * SEC);
    assert_eq!(r.2, (4.0, 3.0), "nsw15");
    assert!(r.1.iter().any(|d| d == "x.nsw15") && r.1.iter().any(|d| d == "in.nsw15"));
    // Observed: the reversal also moves the up-tick run, the new-high count and the buy shares
    // (all arrival-order state), so `nsw15` is not the only input that changed.
    assert_allowed(
        "(b) intra-second reversal",
        &c,
        &[
            "x.buy5",
            "x.buy15",
            "x.upr",
            "x.nhd15",
            "x.nsw15",
            "in.buy5",
            "in.buy15",
            "in.upr",
            "in.nhd15",
            "in.nsw15",
            "score",
            "new_highs",
            "sweeps",
            "buy15",
        ],
    );
    // Ablation, to separate `nsw15` from the rest: the execution-order input with ONLY its
    // `nsw15` replaced by the arrival-order value, scored by the embedded model.
    let w = b0() + 5 * SEC;
    let pe = e.passes.iter().find(|p| p.t_ns == w).unwrap();
    let pa = a.passes.iter().find(|p| p.t_ns == w).unwrap();
    let m = BurstModel::frozen();
    let mut only = pe.input;
    only[16] = pa.input[16];
    let (base, swapped) = (m.predict(&pe.input), m.predict(&only));
    assert_eq!(
        base.to_bits(),
        pe.score.to_bits(),
        "the captured score is the model's"
    );
    eprintln!(
        "   ablation at {}: exec score {base:.6}, exec with arrival nsw15 only {swapped:.6} \
         (Δ {:+.6}); full arrival score {:.6} (Δ {:+.6})",
        hms(w),
        swapped - base,
        pa.score,
        pa.score - base
    );
}

/// (c) A print executed at 05:30:02.5 ($1.00, 20,000, venue V: a down-tick inside the burst,
/// big enough to take its second under 2/3 up-volume)
/// delivered at 05:30:07, after the 05:30:05 boundary was checked (05:30:06).
///
/// - Availability: the 05:30:05 check saw it in execution order only.
/// - Relocation: arrival order counts it in the OPEN second when it arrives (05:30:07), not its
///   own (05:30:02), so later windows hold it in a different second.
/// - Causality: every check made before it arrived is bit-identical to a run without it.
#[test]
fn a_late_print_moves_to_the_open_second_and_never_revises_a_check() {
    let l_recv = b0() + 7 * SEC;
    let late = ev(b0() + 2 * SEC + 500 * MS, 2000, 1.00, 20_000, "V", l_recv);
    let mut evs = tape();
    evs.push(late);
    let (e, a) = (run(&evs, Order::Execution), run(&evs, Order::Arrival));
    let c = compare("(c) late print", &e, &a);

    // The no-late control: arrival order, the print never arrives.
    let control = run(&tape(), Order::Arrival);
    let before: Vec<&Pass> = a
        .passes
        .iter()
        .filter(|p| p.t_ns + SETTLE_NS < l_recv)
        .collect();
    assert!(
        before.iter().any(|p| p.t_ns == b0() + 5 * SEC),
        "05:30:05 checked before"
    );
    for p in &before {
        let q = control
            .passes
            .iter()
            .find(|q| q.t_ns == p.t_ns)
            .expect("the control passed it too");
        assert!(diff(p, q).is_empty(), "{}: {:?}", hms(p.t_ns), diff(p, q));
    }
    // Availability at 05:30:05: the down-tick second is no sweep in execution order only.
    let r = row(&c, b0() + 5 * SEC);
    assert!(r.2.0 < r.2.1, "nsw15 exec {} < arr {}", r.2.0, r.2.1);
    // After it arrived, checks that see it may still differ (it sits in another second).
    assert!(
        c.rows
            .iter()
            .filter(|r| r.0 + SETTLE_NS > l_recv)
            .any(|r| !r.1.is_empty())
            || !c.only_exec.is_empty()
            || !c.only_arr.is_empty(),
        "the relocation shows after arrival"
    );
    // Observed: the later boundaries pass the GATE in execution order only. In arrival order the
    // relocated $1.00 print is also the last price (the last print to arrive), so the 15 s
    // return falls below the gate's ln 1.015.
    assert_eq!(c.only_exec, vec![b0() + 10 * SEC, b0() + 15 * SEC]);
    assert!(c.only_arr.is_empty());
}

/// (d) Equal execution times, reference order by `source_seq`, delivered in reverse. Equal
/// prices: identical. Different prices: the second's direction, first/last and last price
/// change by construction.
#[test]
fn equal_execution_times_follow_the_declared_tie_break() {
    let t = b0() + SEC + 400 * MS; // the middle print of 05:30:01
    let mut same_px = tape();
    let m = same_px.iter_mut().find(|e| e.exec == t).unwrap();
    m.recv = t + 200 * MS;
    let p = m.price;
    same_px.push(ev(t, 1004 + 100, p, 1_000, "Q", t + 100 * MS));
    let (e, a) = (
        run(&same_px, Order::Execution),
        run(&same_px, Order::Arrival),
    );
    let c = compare("(d1) equal time, equal price", &e, &a);
    assert_allowed("(d1) equal time, equal price", &c, &[]);

    let mut diff_px = tape();
    let m = diff_px.iter_mut().find(|e| e.exec == t).unwrap();
    m.recv = t + 200 * MS;
    // Same time as the $1.06 print, a higher seq, $1.01: in the reference order it comes after
    // $1.06 (a down-tick, then $1.07 ticks up); delivered before $1.06, it is the down-tick and
    // $1.06 ticks up instead.
    diff_px.push(ev(t, 1004 + 100, 1.01, 5_000, "Q", t + 100 * MS));
    let seq = sequence(&diff_px, Order::Execution);
    let pos = |s: u64| seq.iter().position(|x| x.1.seq == s).unwrap();
    assert!(
        pos(1004) < pos(1104),
        "reference order is (event_ts, source_seq)"
    );
    let (e, a) = (
        run(&diff_px, Order::Execution),
        run(&diff_px, Order::Arrival),
    );
    let c = compare("(d2) equal time, different price", &e, &a);
    // Observed: the second keeps its sweep (first/last unchanged, up share still >= 2/3); only
    // the up-tick run differs, and the model's score does not move on this tape.
    assert_allowed("(d2) equal time, different price", &c, &["x.upr", "in.upr"]);
    assert!(c.rows.iter().any(|r| !r.1.is_empty()));
}
