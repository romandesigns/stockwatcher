//! Synthetic semantic regression, not a full research-engine or production parity claim.
//! R20 and B15 are explicitly defined test-only references; no external data or file discovery.
use std::collections::BTreeMap;

use chrono::NaiveDate;
use market_events::{Price, Trade, UnixNanos, session::et};
use serde::Deserialize;
use serde_json::Value;
use stockwatcher_server::hod::logic::{Facts, Inputs, Policy, SEC, Sym, cat_bit, evaluate, minute};
use stockwatcher_server::hod::{HodScanner, Table};
use stockwatcher_server::quotes::Counted;

const SYMBOL: &str = "SYNTH_HOD";
const SLOT: i64 = 15 * SEC;

#[derive(Clone, Deserialize)]
struct PrintDef {
    at: String,
    price_micros: i64,
    size: u64,
}

#[derive(Deserialize)]
struct Grid {
    first: String,
    last: String,
    step_seconds: i64,
    price_micros: i64,
    size: u64,
}

#[derive(Deserialize)]
struct WindowCase {
    #[serde(flatten)]
    print: PrintDef,
    rust_low_micros: i64,
    r20_low_micros: i64,
    rust_sq5: bool,
    r20_sq5: bool,
}

#[derive(Deserialize)]
struct CooldownCase {
    #[serde(flatten)]
    print: PrintDef,
    rust_accepts: bool,
    b15_accepts: bool,
}

#[derive(Deserialize)]
struct Fixture {
    synthetic: bool,
    provenance: String,
    day: NaiveDate,
    seed: Vec<PrintDef>,
    flat_grid: Grid,
    renewed_hod_cases: Vec<WindowCase>,
    midbar_prints: Vec<PrintDef>,
    cooldown_first: PrintDef,
    cooldown_renewals: Vec<CooldownCase>,
}

impl Fixture {
    fn load() -> Self {
        let f: Self =
            serde_json::from_str(include_str!("fixtures/hod_timing_synthetic.json")).unwrap();
        assert!(f.synthetic);
        assert!(f.provenance.starts_with("Authored deterministic"));
        f
    }

    fn at(&self, time: &str) -> i64 {
        let parts: Vec<u32> = time.split(':').map(|n| n.parse().unwrap()).collect();
        assert_eq!(parts.len(), 3);
        et(self.day, parts[0], parts[1], parts[2], 0).unwrap().0
    }

    fn t0(&self) -> i64 {
        self.at("04:00:00")
    }

    fn trade(&self, p: &PrintDef) -> Trade {
        Trade::new(
            SYMBOL,
            UnixNanos(self.at(&p.at)),
            Price::from_micros(p.price_micros),
            p.size,
            0,
        )
    }

    fn prefix(&self, before: i64) -> Vec<Trade> {
        let mut prints: Vec<_> = self.seed.iter().map(|p| self.trade(p)).collect();
        let grid = &self.flat_grid;
        assert_eq!(grid.step_seconds, 15);
        let mut at = self.at(&grid.first);
        while at <= self.at(&grid.last) {
            prints.push(Trade::new(
                SYMBOL,
                UnixNanos(at),
                Price::from_micros(grid.price_micros),
                grid.size,
                0,
            ));
            at += grid.step_seconds * SEC;
        }
        prints.retain(|p| p.event_ts.0 < before);
        prints.sort_by_key(|p| p.event_ts);
        for (i, p) in prints.iter_mut().enumerate() {
            p.source_seq = i as u64 + 1;
        }
        prints
    }
}

fn px(t: &Trade) -> f64 {
    t.price.to_f64()
}

/// R20: current 15-second slot j plus j-19..j-1, using only available prints.
/// Missing slots (including early-span left padding) are +inf, as in hod.py's Lo/trail_min.
/// A single finite observed slot suffices. No forward fill or bar-end lookahead.
fn research_r20_low(prints: &[Trade], at: i64) -> Option<f64> {
    let j = at.div_euclid(SLOT);
    let mut lows = BTreeMap::<i64, f64>::new();
    for p in prints.iter().filter(|p| p.event_ts.0 <= at) {
        let slot = p.event_ts.0.div_euclid(SLOT);
        if (j - 19..=j).contains(&slot) {
            lows.entry(slot)
                .and_modify(|low| *low = low.min(px(p)))
                .or_insert(px(p));
        }
    }
    let low = lows.values().copied().fold(f64::INFINITY, f64::min);
    low.is_finite().then_some(low)
}

#[derive(Clone, Debug, PartialEq)]
struct Candidate {
    event_ns: i64,
    decided_ns: i64,
    price: f64,
}

/// B15: finalized [start,end) bars, strict high > prior bars' HOD, candidate available at end.
/// Category gate held true; 60-second cooldown from accepted bar-end candidates. Suppressed
/// bars still raise the HOD. This is a declared candidate/cooldown reference, not research code.
fn research_b15_candidates(prints: &[Trade], as_of: i64, cooldown: i64) -> Vec<Candidate> {
    let mut highs = BTreeMap::<i64, f64>::new();
    for p in prints.iter().filter(|p| p.event_ts.0 <= as_of) {
        let slot = p.event_ts.0.div_euclid(SLOT);
        highs
            .entry(slot)
            .and_modify(|high| *high = high.max(px(p)))
            .or_insert(px(p));
    }
    let (mut prior_high, mut last) = (None::<f64>, None::<i64>);
    let mut candidates = Vec::new();
    for (slot, high) in highs {
        let end = (slot + 1) * SLOT;
        if end > as_of {
            continue;
        }
        if prior_high.is_some_and(|h| high > h) && last.is_none_or(|t| end - t >= cooldown) {
            candidates.push(Candidate {
                event_ns: end,
                decided_ns: end,
                price: high,
            });
            last = Some(end);
        }
        prior_high = Some(prior_high.map_or(high, |h| h.max(high)));
    }
    candidates
}

fn scanner(f: &Fixture) -> HodScanner {
    let mut s = HodScanner::new();
    s.enable();
    // Fixed synthetic facts keep lf_hrv true for timing tests; no archive/table loader runs.
    s.set_table(Table {
        date: Some(f.day),
        facts: [(
            SYMBOL.to_owned(),
            Facts {
                c1: Some(9.0),
                vol_base: Some(100.0),
                ..Facts::default()
            },
        )]
        .into(),
        ..Table::default()
    });
    assert_eq!(s.policy(), &Policy::shipped());
    assert_eq!(s.policy().cooldown_secs, 60);
    s
}

fn apply(s: &mut HodScanner, t: &Trade) {
    s.apply_trade(
        t,
        Counted {
            ohlc: true,
            volume: true,
        },
    );
}

fn decide(s: &mut HodScanner, now: i64) -> Vec<Candidate> {
    s.tick(now, |_| Inputs {
        float: Some(1_000_000),
        ..Inputs::default()
    });
    // Drain the in-memory ledger only. Never call load_table, append_ledger, Market or a provider.
    s.take_ledger()
        .into_iter()
        .map(|(_, line)| {
            let r: Value = serde_json::from_str(&line).unwrap();
            assert!(r["cats"].as_array().unwrap().iter().any(|c| c == "lf_hrv"));
            Candidate {
                event_ns: r["ns"].as_i64().unwrap(),
                decided_ns: r["decided_ns"].as_i64().unwrap(),
                price: r["price"].as_f64().unwrap(),
            }
        })
        .collect()
}

fn seed_scanner(f: &Fixture, before: i64) -> (HodScanner, Vec<Trade>) {
    let mut s = scanner(f);
    let prints = f.prefix(before);
    for t in &prints {
        apply(&mut s, t);
        decide(&mut s, t.event_ts.0);
    }
    (s, prints)
}

#[test]
fn renewed_hod_separates_clock_minutes_from_twenty_trailing_slots() {
    let f = Fixture::load();
    let policy = Policy::shipped();
    let category = policy.categories.iter().find(|c| c.id == "sq_5_5").unwrap();
    assert_eq!((category.minutes, category.pct), (Some(5), Some(0.05)));
    for case in &f.renewed_hod_cases {
        let candidate = f.trade(&case.print);
        let mut prints = f.prefix(candidate.event_ts.0);
        let mut state = Sym::default();
        for t in &prints {
            state.apply(
                f.t0(),
                t.event_ts.0,
                px(t),
                t.size,
                true,
                true,
                true,
                policy.cooldown_secs * SEC,
            );
            state.pending = None; // No row emitted: isolate windows from the cooldown below.
        }
        assert!(state.apply(
            f.t0(),
            candidate.event_ts.0,
            px(&candidate),
            candidate.size,
            true,
            true,
            true,
            policy.cooldown_secs * SEC
        ));
        let (ns, high) = state.pending.take().unwrap();
        assert_eq!((ns, high), (candidate.event_ts.0, px(&candidate)));
        let rust_low = state.low_within(minute(f.t0(), ns), 5).unwrap();
        prints.push(candidate);
        let r20_low = research_r20_low(&prints, ns).expect("fixture has a finite trailing low");
        assert_eq!(rust_low, Price::from_micros(case.rust_low_micros).to_f64());
        assert_eq!(r20_low, Price::from_micros(case.r20_low_micros).to_f64());
        // No float/history tags; volume is above base. The 7.37% move cannot pass sq_10_10.
        let row = evaluate(
            &policy,
            SYMBOL,
            &state,
            f.t0(),
            ns,
            high,
            &Facts {
                c1: Some(9.0),
                vol_base: Some(1000.0),
                ..Facts::default()
            },
            &Inputs::default(),
        );
        let rust_sq5 = row.is_some_and(|r| r.cats == cat_bit("sq_5_5"));
        let r20_sq5 = high >= (1.0 + category.pct.unwrap()) * r20_low;
        assert_eq!(rust_sq5, case.rust_sq5, "Rust {}", case.print.at);
        assert_eq!(r20_sq5, case.r20_sq5, "R20 {}", case.print.at);
        println!(
            "{} Rust low={rust_low:.2} sq5={rust_sq5}; R20 low={r20_low:.2} sq5={r20_sq5}",
            case.print.at
        );
    }
}

#[test]
fn midbar_print_price_is_not_the_completed_bar_high_or_its_available_time() {
    let f = Fixture::load();
    let (mut s, mut prints) = seed_scanner(&f, f.at("10:05:01"));
    let mut live = Vec::new();
    for p in &f.midbar_prints {
        let t = f.trade(p);
        apply(&mut s, &t);
        live.extend(decide(&mut s, t.event_ts.0 + SEC));
        prints.push(t);
    }
    assert_eq!(
        live,
        vec![Candidate {
            event_ns: f.at("10:05:01"),
            decided_ns: f.at("10:05:02"),
            price: 10.20
        }]
    );
    let before_close = research_b15_candidates(&prints, f.at("10:05:14"), 60 * SEC);
    assert!(!before_close.iter().any(|c| c.event_ns >= f.at("10:05:00")));
    let bars: Vec<_> = research_b15_candidates(&prints, f.at("10:05:15"), 60 * SEC)
        .into_iter()
        .filter(|c| c.event_ns >= f.at("10:05:00"))
        .collect();
    assert_eq!(
        bars,
        vec![Candidate {
            event_ns: f.at("10:05:15"),
            decided_ns: f.at("10:05:15"),
            price: 10.40
        }]
    );
    assert_ne!(live[0].price, bars[0].price);
    assert_ne!(live[0].event_ns, bars[0].event_ns);
}

#[test]
fn deferred_tick_replaces_pending_high_but_does_not_turn_event_time_into_bar_end() {
    let f = Fixture::load();
    let (mut s, mut prints) = seed_scanner(&f, f.at("10:05:01"));
    for p in f.midbar_prints.iter().take(2) {
        let t = f.trade(p);
        apply(&mut s, &t);
        prints.push(t);
    }
    let live = decide(&mut s, f.at("10:05:09"));
    assert_eq!(
        live,
        vec![Candidate {
            event_ns: f.at("10:05:08"),
            decided_ns: f.at("10:05:09"),
            price: 10.40
        }]
    );
    let close = f.trade(f.midbar_prints.last().unwrap());
    apply(&mut s, &close);
    prints.push(close);
    assert!(decide(&mut s, f.at("10:05:15")).is_empty());
    let bars = research_b15_candidates(&prints, f.at("10:05:15"), 60 * SEC);
    let bar = bars.last().unwrap();
    assert_eq!(
        bar.price, live[0].price,
        "price parity under this chosen batching schedule only"
    );
    assert_eq!(bar.event_ns - live[0].event_ns, 7 * SEC);
    assert_ne!(bar.decided_ns, live[0].decided_ns);
}

#[test]
fn cooldown_uses_event_seconds_in_rust_but_bar_end_seconds_in_b15_reference() {
    let f = Fixture::load();
    for case in &f.cooldown_renewals {
        let (mut s, mut prints) = seed_scanner(&f, f.at("10:05:01"));
        let first = f.trade(&f.cooldown_first);
        apply(&mut s, &first);
        prints.push(first);
        // Deliberately late tick: cooldown anchors to the emitted event, not this tick's time.
        let first_row = decide(&mut s, f.at("10:05:10"));
        assert_eq!(first_row[0].event_ns, f.at("10:05:01"));
        assert_eq!(first_row[0].decided_ns, f.at("10:05:10"));
        let renewal = f.trade(&case.print);
        apply(&mut s, &renewal);
        prints.push(renewal);
        let live = decide(&mut s, f.at("10:06:02"));
        assert_eq!(
            !live.is_empty(),
            case.rust_accepts,
            "Rust {}",
            case.print.at
        );
        let bars: Vec<_> =
            research_b15_candidates(&prints, f.at("10:06:15"), s.policy().cooldown_secs * SEC)
                .into_iter()
                .filter(|c| c.event_ns >= f.at("10:05:00"))
                .collect();
        assert_eq!(bars.len(), if case.b15_accepts { 2 } else { 1 });
        assert_eq!(bars[1].event_ns - bars[0].event_ns, 60 * SEC);
        if !case.rust_accepts {
            // Expiry alone cannot retry the high that was suppressed at 59 event-seconds.
            assert!(decide(&mut s, f.at("10:06:03")).is_empty());
            let equal = Trade::new(
                SYMBOL,
                UnixNanos(f.at("10:06:04")),
                Price::from_micros(10_300_000),
                1,
                999,
            );
            apply(&mut s, &equal);
            assert!(decide(&mut s, f.at("10:06:04")).is_empty());
        } else {
            assert_eq!(live[0].event_ns, f.at("10:06:01"));
        }
        println!(
            "renewal {}: Rust accepts={}, B15 accepts={} (event clock vs bar-end clock)",
            case.print.at, case.rust_accepts, case.b15_accepts
        );
    }
}

#[test]
fn r20_reference_pads_missing_slots_with_inf_and_does_not_read_future_prints() {
    let f = Fixture::load();
    let at = f.at("10:05:01");
    let mut prints = f.prefix(at);
    prints.push(f.trade(&f.renewed_hod_cases[2].print));
    assert_eq!(research_r20_low(&prints, at), Some(9.50));
    let mut future = f.trade(&f.renewed_hod_cases[2].print);
    future.event_ts = UnixNanos(at + SEC);
    future.price = Price::from_micros(1_000_000);
    prints.push(future);
    assert_eq!(research_r20_low(&prints, at), Some(9.50));
    prints.retain(|p| p.event_ts.0 != f.at("10:02:15"));
    assert_eq!(research_r20_low(&prints, at), Some(9.50));
}

#[derive(Deserialize)]
struct SparseCase {
    name: String,
    slots_micros: Vec<Option<i64>>,
    query_slot: usize,
    expected_micros: Option<i64>,
}

// Independent dense-slot oracle: explicitly inspect exactly 20 columns, padding both
// unobserved slots and negative early-span columns with +inf. No timestamp bucketing/map.
fn plus_inf_oracle(slots: &[Option<i64>], at: usize) -> Option<f64> {
    let mut window = [f64::INFINITY; 20];
    for (lag, value) in window.iter_mut().enumerate() {
        if let Some(index) = at.checked_sub(lag)
            && let Some(Some(micros)) = slots.get(index)
        {
            *value = *micros as f64 / 1_000_000.0;
        }
    }
    let low = window.into_iter().fold(f64::INFINITY, f64::min);
    low.is_finite().then_some(low)
}

#[test]
fn sparse_and_early_r20_match_independent_plus_inf_oracle() {
    let f = Fixture::load();
    let cases: Vec<SparseCase> =
        serde_json::from_str(include_str!("fixtures/hod_r20_sparse_synthetic.json")).unwrap();
    for case in cases {
        let prints: Vec<_> = case
            .slots_micros
            .iter()
            .enumerate()
            .filter_map(|(i, px)| {
                px.map(|px| {
                    Trade::new(
                        SYMBOL,
                        UnixNanos(f.t0() + i as i64 * SLOT + 5 * SEC),
                        Price::from_micros(px),
                        1,
                        i as u64,
                    )
                })
            })
            .collect();
        let at = f.t0() + case.query_slot as i64 * SLOT + 10 * SEC;
        let expected = case.expected_micros.map(|px| px as f64 / 1_000_000.0);
        assert_eq!(
            plus_inf_oracle(&case.slots_micros, case.query_slot),
            expected,
            "oracle {}",
            case.name
        );
        assert_eq!(
            research_r20_low(&prints, at),
            expected,
            "reference {}",
            case.name
        );
        println!("R20 +inf {}: finite minimum {:?}", case.name, expected);
    }
}
