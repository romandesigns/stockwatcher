//! ec-1: the frozen model against the training side's own numbers, and the live wrapper around
//! [`super::logic`] (once an hour, late prints, a day not watched whole, a replay's rebuild).

use super::*;
use crate::n1_live::Facts;
use market_events::Price;
use market_events::session::et;

const BOTH: Counted = Counted {
    ohlc: true,
    volume: true,
};

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 18).unwrap()
}

fn at(h: u32, m: u32, s: u32) -> i64 {
    et(day(), h, m, s, 0).unwrap().0
}

fn tr(sym: &str, ts: i64, px: f64, size: u64) -> Trade {
    let mut t = Trade::new(
        sym,
        UnixNanos(ts),
        Price::from_micros((px * 1e6) as i64),
        size,
        1,
    );
    t.session = market_events::session::classify(UnixNanos(ts));
    t
}

#[test]
fn the_embedded_model_is_the_frozen_one() {
    assert!(model().model_sha256.starts_with(VERSION));
    assert_eq!(model().features, logic::FEATS);
}

/// 200 rows scored by the training library (`export.py`).
#[test]
fn margins_match_the_training_library() {
    let mut n = 0;
    for line in include_str!("parity.csv").lines().filter(|l| !l.is_empty()) {
        let v: Vec<f32> = line.split(',').map(|x| x.parse().unwrap()).collect();
        assert_eq!(v.len(), logic::NF + 1);
        let m = model().margin(&v[..logic::NF]);
        assert!((m - v[logic::NF]).abs() < 1e-4, "{m} vs {}", v[logic::NF]);
        n += 1;
    }
    assert_eq!(n, 200);
}

/// A quiet stock that starts climbing hard at 07:35: prints every 2 s until `end`.
fn climb(sym: &str, end: i64) -> Vec<Trade> {
    let (mut out, mut t) = (Vec::new(), at(6, 0, 0));
    while t < end {
        let up = ((t - at(7, 35, 0)) as f64 / 60e9).max(0.0);
        let quiet = up == 0.0;
        out.push(tr(
            sym,
            t,
            0.6 * (1.0 + 0.03 * up),
            if quiet { 100 } else { 2_000 },
        ));
        t += if quiet { 20 } else { 2 } * SEC;
    }
    out
}

fn run(n: &mut EarlyClimb, prints: &[Trade], from: i64, to: i64) -> Vec<Notice> {
    let (mut out, mut k, mut now) = (Vec::new(), 0, from);
    while now <= to {
        while k < prints.len() && prints[k].event_ts.0 < now {
            n.apply_trade(&prints[k], BOTH);
            k += 1;
        }
        n.tick(now);
        out.extend(n.take_notices());
        now += SEC;
    }
    out
}

fn table() -> Arc<FactsTable> {
    Arc::new(FactsTable {
        date: Some(day()),
        facts: ["CLMB", "ETFX"]
            .map(|s| {
                (
                    s.to_string(),
                    Facts {
                        c1: Some(0.57),
                        dadv20: None,
                        adv20: Some(200_000.0),
                    },
                )
            })
            .into(),
        types: [("ETFX".to_string(), SecType::Excluded)].into(),
        ..Default::default()
    })
}

fn started(ns: i64) -> EarlyClimb {
    let mut n = EarlyClimb::new();
    n.tick(ns);
    assert_eq!(n.take_facts_request(), Some(day()));
    n.set_facts(table());
    n
}

#[test]
fn a_climb_fires_early_and_once_an_hour() {
    let mut n = started(at(4, 0, 0));
    let got = run(
        &mut n,
        &climb("CLMB", at(7, 55, 0)),
        at(6, 0, 0),
        at(7, 55, 0),
    );
    // Flat, then a hard climb: fb-1's pattern too, and it has its own notice.
    let (got, other): (Vec<_>, Vec<_>) = got
        .into_iter()
        .partition(|n| n.kind == NoticeKind::EarlyClimb);
    assert!(
        other.len() == 1 && other[0].kind == NoticeKind::FlatBurst,
        "{other:?}"
    );
    assert_eq!(got.len(), 1, "{got:?}");
    let x = &got[0];
    assert_eq!(
        (x.kind, x.symbol.as_str()),
        (NoticeKind::EarlyClimb, "CLMB")
    );
    let Some(NoticeDetail::EarlyClimb(d)) = &x.detail else {
        panic!()
    };
    assert!((0.05..0.20).contains(&d.gain), "{d:?}");
    assert!(
        d.emitted_ns - x.at_ns <= 2 * SEC,
        "decided right after its bar"
    );
    assert!(model().passes(-((1.0 / d.prob as f64 - 1.0).ln()) as f32 + 1e-4));
}

#[test]
fn a_fund_never_fires() {
    let mut n = started(at(4, 0, 0));
    let p = climb("ETFX", at(7, 55, 0));
    assert!(run(&mut n, &p, at(6, 0, 0), at(7, 55, 0)).is_empty());
}

#[test]
fn a_day_not_watched_from_four_sends_nothing() {
    let mut n = started(at(5, 0, 0));
    assert!(!n.complete());
    let p = climb("CLMB", at(7, 55, 0));
    assert!(run(&mut n, &p, at(6, 0, 0), at(7, 55, 0)).is_empty());
    assert_eq!(n.fires, 1, "it is computed, only not sent");
}

/// A replay's seek feeds the day without a tick: the climb it jumped over is not news.
#[test]
fn a_fire_the_replay_jumped_over_is_not_sent() {
    let mut n = started(at(4, 0, 0));
    for t in climb("CLMB", at(7, 55, 0)) {
        n.apply_trade(&t, BOTH);
    }
    n.tick(at(8, 30, 0));
    assert!(n.take_notices().is_empty());
    assert_eq!(n.fires, 1);
}

/// The day's table takes seconds to read; bars wait for it instead of being scored without it.
#[test]
fn bars_wait_for_the_days_facts() {
    let mut n = EarlyClimb::new();
    n.tick(at(4, 0, 0));
    for t in climb("CLMB", at(7, 55, 0)) {
        n.apply_trade(&t, BOTH);
    }
    n.tick(at(7, 55, 2));
    assert_eq!((n.fires, n.queue.len()), (0, 1), "nothing decided yet");
    n.set_facts(table());
    n.tick(at(7, 55, 3));
    assert_eq!((n.fires, n.queue.len()), (1, 0));
}

/// A board built by a seek starts with the table the market kept: no second read, no wait.
#[test]
fn a_table_given_before_the_first_print_is_used_and_not_asked_again() {
    let mut n = EarlyClimb::new();
    n.set_facts(table());
    n.tick(at(4, 0, 0));
    assert_eq!(n.take_facts_request(), None);
    assert!(n.facts.is_some());
    // Another day's table is dropped and the right one asked for.
    let mut n = EarlyClimb::new();
    n.set_facts(Arc::new(FactsTable {
        date: day().pred_opt(),
        ..Default::default()
    }));
    n.tick(at(4, 0, 0));
    assert_eq!(n.take_facts_request(), Some(day()));
}

#[test]
fn a_late_print_never_changes_a_decided_bar() {
    let mut s = logic::Sym::default();
    let t4 = at(4, 0, 0) / SEC;
    let t = at(9, 0, 0);
    s.apply(t, 2.0, 100.0, true, true);
    assert!(s.pending());
    s.decide(t / SEC + 15, t4, None, |_, _| {});
    assert!(!s.pending());
    s.apply(t + SEC, 9.0, 100.0, true, true);
    s.apply(t - 60 * SEC, 9.0, 100.0, true, true);
    assert!(!s.pending(), "both belong to bars already decided");
}

#[test]
fn quiet_holds_ec_1_after_a_ring_and_keeps_the_other_streams_whole() {
    let mk = |k, s: &str, t: i64| {
        let mut n = Notice::test(k, s);
        n.at_ns = t * SEC;
        n
    };
    let mut q = Quiet::default();
    let mut all = vec![
        mk(NoticeKind::EarlyClimb, "AAA", 1_000),
        mk(NoticeKind::New, "AAA", 990),
        mk(NoticeKind::SignalsCrossing, "BBB", 990),
        mk(NoticeKind::EarlyClimb, "BBB", 1_000),
        mk(NoticeKind::Breakout, "CCC", 990),
        mk(NoticeKind::EarlyClimb, "CCC", 1_000),
    ];
    let early = Quiet::take(&mut all);
    assert_eq!((early.len(), all.len()), (3, 3));
    let rings = |n: &Notice| n.kind != NoticeKind::Breakout;
    let out = q.admit(&all, early, rings);
    let names: Vec<_> = out.iter().map(|n| n.symbol.as_str()).collect();
    assert_eq!(names, ["BBB", "CCC"], "AAA rang; the others' may be held");
    let later = |t| vec![mk(NoticeKind::EarlyClimb, "AAA", t)];
    assert_eq!(q.admit(&[], later(990 + 3_600), rings).len(), 0);
    assert_eq!(q.admit(&[], later(990 + 3_601), rings).len(), 1);
    assert_eq!(q.admit(&[], later(900), rings).len(), 1, "sought backwards");
}

/// wk-1 through the wrapper: flat from 04:00 to 07:00, then +8 % in an hour on building volume.
fn waking(sym: &str) -> Vec<Trade> {
    (0..240)
        .map(|m| {
            let up = (m as f64 - 180.0).max(0.0) / 60.0;
            let px = if up > 0.0 {
                2.02 * (1.0 + 0.08 * up)
            } else {
                2.0
            };
            let size = if up > 0.0 {
                1_000 + (4_000.0 * up) as u64
            } else {
                400
            };
            tr(sym, at(4, 0, 30) + m * 60 * SEC, px, size)
        })
        .collect()
}

#[test]
fn a_flat_stock_that_wakes_up_gives_one_notice() {
    let mut e = EarlyClimb::new();
    e.tick(at(4, 0, 0));
    e.set_facts(Arc::new(FactsTable {
        date: Some(day()),
        ..FactsTable::default()
    }));
    let mut out = Vec::new();
    for t in waking("WAKE") {
        e.apply_trade(&t, BOTH);
        e.tick(t.event_ts.0 + 35 * SEC);
        out.extend(e.take_notices());
    }
    let w: Vec<_> = out
        .iter()
        .filter(|n| n.kind == NoticeKind::Waking)
        .collect();
    assert_eq!(w.len(), 1, "{out:?}");
    assert!(w[0].at_ns > at(7, 20, 0) && w[0].at_ns < at(8, 0, 0));
}

#[test]
fn waking_up_is_silent_after_an_early_climb_but_never_silences_one() {
    let n = |kind, h, m| Notice {
        kind,
        at_ns: at(h, m, 0),
        ..Notice::test(kind, "AAA")
    };
    let mut q = Quiet::default();
    let (early, wake) = (NoticeKind::EarlyClimb, NoticeKind::Waking);
    assert_eq!(q.admit(&[], vec![n(wake, 9, 0)], |_| true).len(), 1);
    assert_eq!(q.admit(&[], vec![n(early, 9, 10)], |_| true).len(), 1);
    assert_eq!(q.admit(&[], vec![n(wake, 9, 30)], |_| true).len(), 0);
    assert_eq!(q.admit(&[], vec![n(wake, 10, 30)], |_| true).len(), 1);
    let burst = NoticeKind::FlatBurst;
    // An early burst waits for a quiet hour like the others, but holds nothing after it.
    let thin = NoticeKind::ThinBurst;
    assert_eq!(q.admit(&[], vec![n(thin, 10, 35)], |_| true).len(), 0);
    let mut r = Quiet::default();
    assert_eq!(r.admit(&[], vec![n(thin, 9, 0)], |_| true).len(), 1);
    assert_eq!(r.admit(&[], vec![n(burst, 9, 2)], |_| true).len(), 1);
    // A flag passes and leaves no trace.
    let flag = NoticeKind::Flag;
    assert_eq!(q.admit(&[], vec![n(flag, 10, 31)], |_| true).len(), 1);
    assert_eq!(q.admit(&[], vec![n(burst, 10, 40)], |_| true).len(), 0);
    assert_eq!(q.admit(&[], vec![n(burst, 11, 40)], |_| true).len(), 1);
    assert_eq!(q.admit(&[], vec![n(early, 11, 50)], |_| true).len(), 1);
}
