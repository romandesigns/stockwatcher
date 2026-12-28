//! b-good's live plumbing. The decisions' parity with the research is proven outside the repo on
//! the research's own rows (module docs); these tests pin the rules this module adds around them.

use super::logic::*;
use super::*;

fn facts() -> DayFacts {
    DayFacts {
        c1: 2.0,
        h1: 2.2,
        adv20: 1e6,
        dadv20: 2e6,
        mdr20: 0.08,
        runs90: 1.0,
        runs365: 3.0,
        prior_sessions: 900.0,
    }
}

#[test]
fn models_load_with_the_finalists_columns() {
    let f46: Vec<String> = FEATS.iter().map(|s| s.to_string()).collect();
    assert_eq!(model2().features, f46);
    let f56: Vec<String> = FEATS
        .iter()
        .chain(U1_EXTRA.iter())
        .map(|s| s.to_string())
        .collect();
    assert_eq!(model1().features, f56);
    assert_eq!(version(model1()), "d8a1f8ff993e");
    assert_eq!(version(&model2()), "e4273799d70e");
}

/// `kind_code` is the index in the B0 table's sorted kinds, and every B0 kind is a live kind.
#[test]
fn kind_codes_are_the_tables_and_cover_b0() {
    let mut s = B0_KINDS_SORTED.to_vec();
    s.sort();
    assert_eq!(s, B0_KINDS_SORTED.to_vec());
    let live: Vec<&str> = NoticeKind::ALL.iter().map(|k| k.as_str()).collect();
    for k in B0_KINDS_SORTED {
        assert!(live.contains(&k), "{k}");
    }
    assert_eq!(kind_code("burst"), Some(0));
    assert_eq!(kind_code("shelf"), Some(11));
    assert_eq!(kind_code("bgood"), None);
    assert_eq!(kind_code("ross_crossing"), None);
}

/// The xsim quote rule: last valid quote at or before t; stale over 60 s; non-market over 50 %
/// of the mid; spread only with clear flags.
#[test]
fn quote_rule() {
    let s = logic::SEC;
    let book = [
        (10 * s, 1_000_000, 1_010_000),
        (20 * s, 0, 1_010_000),       // invalid: skipped
        (30 * s, 1_000_000, 900_000), // crossed: skipped
    ];
    let q = QuoteAt::at(Some(&book), 40 * s);
    assert_eq!(
        (q.bid_u, q.ask_u, q.age_ns, q.flags),
        (1_000_000, 1_010_000, 30 * s, 0)
    );
    assert!((q.spread_bp() - 99.502_49).abs() < 1e-3);
    assert_eq!(q.age_ms_f(), 30_000.0);
    let st = QuoteAt::at(Some(&book), 71 * s);
    assert_eq!(st.flags, QF_STALE);
    assert!(st.spread_bp().is_nan());
    assert_eq!(QuoteAt::at(Some(&book), 5 * s).flags, QF_NO_QUOTE);
    assert_eq!(QuoteAt::at(None, 5 * s).flags, QF_NO_FILE);
    let wide = [(10 * s, 1_000_000, 2_000_000)];
    assert_eq!(QuoteAt::at(Some(&wide), 11 * s).flags, QF_NON_MARKET);
    let row = u1_row(&[0.0; NF], 3, 1, (2.0, 5.0, 9.0), &q, &st);
    assert_eq!(&row[NF..NF + 5], &[3.0, 1.0, 2.0, 5.0, 9.0]);
    assert!(row[NF + 6].is_nan());
    assert_eq!(row[NF + 8], 1.0);
    assert_eq!(row[NF + 9], QF_STALE as f32);
}

/// `u2.py pick`: 2 a stock, 600 s apart, none in [ns − 30 min, ns] after a B0 alert, 30 a day.
#[test]
fn pick_rule() {
    let s = logic::SEC;
    let mut p = Picker::default();
    assert_eq!(p.offer("A", 1000 * s, &[]), Ok(()));
    assert_eq!(p.offer("A", 1599 * s, &[]), Err(Skip::Spacing));
    assert_eq!(p.offer("A", 1600 * s, &[]), Ok(()));
    assert_eq!(p.offer("A", 9000 * s, &[]), Err(Skip::PerSym));
    assert_eq!(p.offer("B", 5000 * s, &[3201 * s]), Err(Skip::RecentB0));
    assert_eq!(p.offer("B", 5000 * s, &[5000 * s]), Err(Skip::RecentB0));
    assert_eq!(p.offer("B", 5000 * s, &[3200 * s, 5001 * s]), Ok(()));
    for i in 0..27 {
        assert_eq!(p.offer(&format!("C{i}"), 1000 * s, &[]), Ok(()));
    }
    assert_eq!(p.taken(), PICK_K);
    assert_eq!(p.offer("D", 1000 * s, &[]), Err(Skip::DayCap));
}

/// `stream_ctx`: strictly earlier alerts only, minutes since the symbol's previous one.
#[test]
fn alert_context() {
    let m = 60 * logic::SEC;
    let mut c = Ctx::default();
    for (s, t) in [("A", 10 * m), ("B", 11 * m), ("A", 13 * m), ("A", 13 * m)] {
        c.record(s, t);
    }
    let (n, since, day) = c.of("A", 10 * m);
    assert!(n == 0.0 && since.is_nan() && day == 0.0);
    let (n, since, day) = c.of("A", 13 * m);
    assert_eq!((n, since, day), (1.0, 3.0, 2.0));
    let (n, since, day) = c.of("A", 20 * m);
    assert_eq!((n, since, day), (3.0, 7.0, 4.0));
    assert!(c.of("Z", 20 * m).1.is_nan());
}

/// `refdata::DailyBars::facts` with a 1-for-10 reverse split between the bars.
#[test]
fn daily_facts_restate_splits() {
    let bars: Vec<DailyIn> = (0..30)
        .map(|i| DailyIn {
            day: i,
            h: if i == 25 { 1.4 } else { 1.05 },
            l: 0.95,
            c: 1.0,
            v: 1000.0,
            vw: 1.0,
        })
        .collect();
    // split effective day 28: earlier prices ×10, shares ÷10 on day 30's basis.
    let fx = |from: i64, to: i64| if from < 28 && to >= 28 { 10.0 } else { 1.0 };
    let f = day_facts(&bars, fx, 30);
    assert_eq!(f.c1, 1.0);
    assert_eq!(f.prior_sessions, 30.0);
    // bars 10..29: 18 restated (÷10) and 2 not.
    assert!((f.adv20 - (18.0 * 100.0 + 2.0 * 1000.0) / 20.0).abs() < 1e-9);
    assert_eq!(f.dadv20, 1000.0);
    // day 25 ran (+40 % on the previous close); day 28's split restates day 27's close to 10,
    // so it is not a run.
    assert_eq!((f.runs90, f.runs365), (1.0, 1.0));
    assert!((f.mdr20 - 0.1 / 0.95).abs() < 1e-12);
    let none = day_facts(&[], fx, 30);
    assert!(none.c1.is_nan() && none.prior_sessions == 0.0 && none.runs90 == 0.0);
}

#[test]
fn tod_files_round_trip_and_average_like_the_research() {
    let day = |d: u32, vol: u64| TodDay {
        date: NaiveDate::from_ymd_opt(2026, 11, d),
        present: vec!["A".into(), "B".into()],
        rows: vec![("A".into(), 3, 10, vol, vol as f32 * 2.0)],
    };
    let t = day(2, 100);
    assert_eq!(TodDay::parse(&t.to_tsv()).rows, t.rows);
    assert_eq!(TodDay::parse(&t.to_tsv()).present, t.present);
    let prior: Vec<TodDay> = (1..=20).map(|d| day(d, d as u64 * 10)).collect();
    let b = tod_baseline(&prior);
    let r = b["A"].rows[3].unwrap();
    // mean over 20 sessions of 10..200 = 105; over the last 5 (160..200) = 180.
    assert_eq!((r.b20_vol, r.b5_vol, r.b5_dol), (105.0, 180.0, 360.0));
    assert_eq!((r.present5, r.present20), (5, 20));
    assert_eq!(b["A"].vol_base(3), Some(105.0));
    assert!(b["A"].rows[4].is_none());
    assert!(!b.contains_key("B"));
}

fn trade(sym: &str, ns: i64, px: f64, size: u64) -> Trade {
    Trade::new(
        sym,
        UnixNanos(ns),
        market_events::Price::from_micros((px * 1e6).round() as i64),
        size,
        1,
    )
}

/// A tag is captured at `slot_for_ns(a + 30 s)` and handed over at `a + 30 s` only on a day the
/// detector may send; withheld (counted) otherwise.
#[test]
fn a_tag_waits_30_s_and_needs_complete_inputs() {
    let date = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
    let d = day_of(date).unwrap();
    let both = Counted {
        ohlc: true,
        volume: true,
    };
    for complete in [true, false] {
        let mut b = BGoodLive::new();
        b.tick(d.t0 - 20 * 60 * logic::SEC);
        let mut inp = Inputs {
            date: Some(date),
            raw_dates: if complete { MIN_HISTORY_DATES } else { 63 },
            tod_sessions: TOD_SESSIONS,
            ..Default::default()
        };
        inp.facts.insert("XLAB".into(), facts());
        assert!(b.take_inputs_request() == Some(date));
        b.set_inputs(inp);
        let t1 = d.t0 + 600 * logic::SEC;
        for k in 0..40 {
            b.apply_trade(
                &trade("XLAB", t1 + k * logic::SEC, 2.0 + k as f64 * 0.01, 500),
                both,
            );
        }
        b.tick(t1 + 41 * logic::SEC);
        let mut n = Notice::test(NoticeKind::Fast, "XLAB");
        n.at_ns = t1 + 40 * logic::SEC;
        b.record_alert(&n);
        b.record_alert(&n); // the same instant twice counts once
        let a = n.at_ns.max(t1 + 41 * logic::SEC);
        b.tick(a + 29 * logic::SEC);
        assert!(b.take_tag_requests().is_empty());
        b.tick(a + 30 * logic::SEC);
        let r = b.take_tag_requests();
        if complete {
            assert_eq!(r.len(), 1);
            assert_eq!(
                (r[0].t_ns, r[0].tier, r[0].kind_code),
                (a + 30 * logic::SEC, 1, 2)
            );
            assert_eq!(r[0].ctx.2, 0.0);
            // the features at the slot ending ≥ 2 s before t: a price, volume, the day's facts
            assert!(r[0].ts[37].is_finite() && r[0].ts[11] > 0.0);
            let c = score_tag(
                &r[0],
                QuoteAt::NO_DATA,
                QuoteAt::NO_DATA,
                a + 31 * logic::SEC,
            );
            assert_eq!(c.tagged, model1().passes(c.margin));
        } else {
            assert!(r.is_empty());
            assert_eq!(b.cost()["tags_withheld"], 1);
        }
        assert_eq!(b.cost()["alerts_scored"], 1);
    }
}

/// l-stack-1's pick is a card of the AI panel, with its corrected odds, and followed to its
/// outcome; b-good-2's day file does not get it.
#[test]
fn a_stack_pick_is_followed_on_the_panel() {
    let d = day_of(NaiveDate::from_ymd_opt(2026, 11, 23).unwrap()).unwrap();
    let both = Counted {
        ohlc: true,
        volume: true,
    };
    let mut b = BGoodLive::new();
    b.tick(d.t0 - 20 * 60 * logic::SEC);
    b.set_inputs(Inputs {
        date: Some(d.date),
        ..Default::default()
    });
    let t = d.t0 + 3600 * logic::SEC;
    let run = |b: &mut BGoodLive, from: i64, to: i64, px: f64| {
        for k in (from..to).step_by(5) {
            b.apply_trade(&trade("XLAB", t + k * logic::SEC, px, 500), both);
            b.tick(t + k * logic::SEC);
        }
    };
    run(&mut b, 0, 300, 2.0);
    let mut n = Notice::test(NoticeKind::LStack, "XLAB");
    (n.at_ns, n.price) = (t + 299 * logic::SEC, 2.0);
    n.detail = Some(NoticeDetail::LStack(crate::lstack::LStackNotice {
        lane: 'A',
        margin: -0.8,
        prob: 0.31,
        nth: 1,
        source: NoticeKind::Breakout,
        reasons: vec![("highs", "The signal it came from", 0.4)],
        version: crate::lstack::version(),
    }));
    b.record_alert(&n);
    run(&mut b, 300, 400, 2.0);
    let panel =
        |b: &BGoodLive| -> serde_json::Value { serde_json::from_str(&b.panel_frame()).unwrap() };
    let f = panel(&b);
    let (p, odds) = (&f["top"][0], f["top"][0]["prob"].as_f64().unwrap());
    assert_eq!(
        (&p["symbol"], &p["state"]),
        (&"XLAB".into(), &"open".into())
    );
    assert!((odds - 0.265).abs() < 0.002, "{odds}");
    assert_eq!(p["entry"], 2.0);
    assert_eq!(f["model"]["id"], crate::lstack::ID);
    assert!(f["check"].is_null(), "nothing finished yet");
    run(&mut b, 400, 460, 2.25);
    let f = panel(&b);
    assert_eq!(f["picks"][0]["state"], "hit");
    assert_eq!(
        (&f["top"][0], &f["check"]["hits"]),
        (&serde_json::Value::Null, &1.into())
    );
    b.tick(d.end + 60 * logic::SEC);
    let files = b.take_ai_work(false).day_picks;
    let cards: Vec<usize> = files.iter().map(|f| f.2.len()).collect();
    assert_eq!(cards, [0, 1], "b-good-2's file, then the panel's");
}

/// An alert outside `universe-v1` (stale last print, out of band) is not a B0 row.
#[test]
fn universe_selects_b0_rows() {
    let s = logic::SEC;
    assert_eq!(
        universe_ok(Some((100 * s, 2_000_000)), 160 * s),
        Some(2_000_000)
    );
    assert_eq!(universe_ok(Some((100 * s, 2_000_000)), 161 * s), None);
    assert_eq!(universe_ok(Some((100 * s, 99_999)), 101 * s), None);
    assert_eq!(universe_ok(Some((100 * s, 25_000_001)), 101 * s), None);
    assert_eq!(universe_ok(None, 101 * s), None);
    assert_eq!(price_tier(999_999), 0);
    assert_eq!(price_tier(1_000_000), 1);
    assert_eq!(price_tier(5_000_000), 2);
}

/// The feature state steps empty slots exactly as the dense grid (forward-filled price, EMAs
/// moving on it), so a stock first seen mid-day equals one stepped from 04:00.
#[test]
fn late_first_bar_equals_stepping_from_the_open() {
    let bar = Bar {
        c_u: 2_000_000,
        h_u: 2_100_000,
        l_u: 1_900_000,
        vol: 1000.0,
        dollars: 2000.0,
        n: 10.0,
    };
    let mut a = SymFeat::new();
    a.advance(500, Some(&bar));
    a.advance(520, None);
    let mut b = SymFeat::new();
    for s in 0..=520 {
        b.advance(s, if s == 500 { Some(&bar) } else { None });
    }
    let fa = a.features(&facts(), None);
    let fb = b.features(&facts(), None);
    for i in 0..NF {
        assert!(
            fa[i].to_bits() == fb[i].to_bits() || (fa[i].is_nan() && fb[i].is_nan()),
            "{}",
            FEATS[i]
        );
    }
    assert_eq!(fa[36], 20.0 * 15.0); // age_s
    assert_eq!(fa[34], 130.25); // tod_min
}

/// The runtime switches (crate::alerts::detectors): only an explicit `on: false` is off, and the
/// registry's versions are the embedded models' finalist sha256 prefixes.
#[test]
fn detector_switches_parse() {
    use crate::alerts::detectors::{B_GOOD_1, B_GOOD_2, Switches, of};
    let v = serde_json::json!({"b-good-1": {"on": false}, "b-good-2": {"on": true}, "x": "junk"});
    let d = Switches::parse(Some(&v));
    assert!(!d.on(&B_GOOD_1) && d.on(&B_GOOD_2));
    assert!(Switches::parse(None).on(&B_GOOD_1));
    assert!(Switches::parse(Some(&serde_json::json!([1, 2]))).on(&B_GOOD_2));
    assert_eq!(of(NoticeKind::BGood).map(|d| d.id), Some(PICK_ID));
    assert_eq!(B_GOOD_1.id, TAG_ID);
    assert!(of(NoticeKind::Fast).is_none());
    assert_eq!(B_GOOD_1.version, version(model1()));
    assert_eq!(B_GOOD_2.version, version(&model2()));
}

fn conf(tagged: bool) -> Confidence {
    Confidence {
        event_id: "runners-fast-X-1".into(),
        alert_id: "X-1".into(),
        symbol: "XLAB".into(),
        kind: NoticeKind::Fast,
        a_ns: 1_793_017_427_000_000_000,
        t_ns: 1_793_017_457_000_000_000,
        margin: -1.0,
        prob: 0.2689,
        tagged,
        q_a: QuoteAt::NO_DATA,
        q_t: QuoteAt::NO_DATA,
        decided_ns: 1_793_017_457_600_000_000,
    }
}

/// The frame clients key on (eventId, alertId) and the log item the ledger line regroups into.
#[test]
fn confidence_frame_and_log_item() {
    let f: Value =
        serde_json::from_str(&crate::alerts::runners::confidence_frame(&conf(true))).unwrap();
    assert_eq!(f["type"], "runners.confidence");
    assert_eq!(f["eventId"], "runners-fast-X-1");
    assert_eq!(f["alertId"], "X-1");
    assert_eq!(f["notice"], "runners.fast");
    assert_eq!(f["tier"], "high");
    assert_eq!(f["score"], 0.269);
    assert_eq!(conf(false).tier(), "none");
    let lines = [
        json!({"kind":"decision","v":1,"decided_at":1000,"event_id":"runners-fast-X-1","notice":"runners.fast","symbol":"XLAB","price":2.0,"path":"desk","decision":"sent","held":null,"devices":1,"title":"t","body":"b"}),
        json!({"kind":"confidence","v":1,"decided_at":31_000,"event_id":"runners-fast-X-1","tier":"high","score":0.27,"held":null}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let (items, _) = crate::notices::group(&text);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["confidence"]["tier"], "high");
    assert_eq!(items[0]["confidence"]["at"], 31_000);
    assert_eq!(
        crate::notices::held_text(Some("switched_off"), None),
        "detector switched off (recorded only)"
    );
    assert_eq!(crate::notices::kind_label("model.pick"), "Model pick");
}

/// The production race (2026-11-23..25): the inputs are asked for in the pass that already has
/// slots due. The slots wait for them (no print is "late" meanwhile) and are decided in order
/// once they land, so a tag's features are bit-identical to a day with the inputs in time.
#[test]
fn slots_wait_for_inputs_asked_late_and_decide_exactly_once_they_land() {
    let date = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
    let d = day_of(date).unwrap();
    let both = Counted {
        ohlc: true,
        volume: true,
    };
    let inputs = || {
        let mut inp = Inputs {
            date: Some(date),
            raw_dates: MIN_HISTORY_DATES,
            tod_sessions: TOD_SESSIONS,
            ..Default::default()
        };
        inp.facts.insert("XLAB".into(), facts());
        inp.types.insert("ETFX".into(), SecType::Excluded);
        inp
    };
    let t1 = d.t0 + 600 * logic::SEC;
    let mut tags = Vec::new();
    for late in [false, true] {
        let mut b = BGoodLive::new();
        // 03:20: the clock is seen (the day is watched), too early to ask.
        b.tick(d.t0 - 40 * 60 * logic::SEC);
        assert!(b.take_inputs_request().is_none());
        if !late {
            b.tick(d.t0 - 30 * 60 * logic::SEC);
            assert_eq!(b.take_inputs_request(), Some(date));
            b.set_inputs(inputs());
        }
        for k in 0..40 {
            for s in ["XLAB", "ETFX"] {
                b.apply_trade(
                    &trade(s, t1 + k * logic::SEC, 2.0 + k as f64 * 0.01, 500),
                    both,
                );
            }
        }
        b.tick(t1 + 41 * logic::SEC);
        if late {
            assert_eq!(b.take_inputs_request(), Some(date));
            assert_eq!(b.cost()["decided_slot"], -1, "the due slots wait");
            assert_eq!(b.readiness().state, crate::readiness::State::Waiting);
            b.set_inputs(inputs());
            assert_eq!(
                b.cost()["stocks"],
                1,
                "the excluded type is dropped on arrival"
            );
            b.tick(t1 + 42 * logic::SEC);
        }
        assert!(b.complete() && b.may_send(), "late={late}");
        assert!(b.readiness().is_ready());
        let mut n = Notice::test(NoticeKind::Fast, "XLAB");
        n.at_ns = t1 + 40 * logic::SEC;
        b.record_alert(&n);
        b.tick(t1 + 75 * logic::SEC);
        let r = b.take_tag_requests();
        assert_eq!(r.len(), 1, "late={late}");
        tags.push(r[0].ts);
    }
    for i in 0..NF {
        assert!(
            tags[0][i].to_bits() == tags[1][i].to_bits()
                || (tags[0][i].is_nan() && tags[1][i].is_nan()),
            "{}",
            FEATS[i]
        );
    }
}

#[test]
fn readiness_says_why_b_good_is_silent() {
    let date = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
    let d = day_of(date).unwrap();
    let mut b = BGoodLive::new();
    b.tick(d.t0 - 30 * 60 * logic::SEC);
    b.set_inputs(Inputs {
        date: Some(date),
        raw_dates: 65,
        tod_sessions: 17,
        ..Default::default()
    });
    let r = b.readiness();
    assert_eq!(r.state, crate::readiness::State::Silent);
    assert_eq!(
        r.why.as_deref(),
        Some(
            "65 raw daily-bar dates (needs 826: DAILY_BARS_KEEP_DAYS=0 and a backfill); \
             17 time-of-day sessions on file (needs 20)"
        )
    );
    assert_eq!(b.cost()["readiness"]["state"], "silent");
}

/// The baseline is the 20 SESSIONS before the day: a session without a file is a gap, never
/// filled from an older file.
#[test]
fn tod_sessions_are_the_last_20_sessions_not_the_newest_20_files() {
    use market_archive::{Adjustment, Archive, ArchiveConfig, BarFetch, DailyBar, RawDayBars};
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::new(ArchiveConfig {
        root: dir.path().to_path_buf(),
        retention_days: 0,
        ..ArchiveConfig::default()
    });
    let mut sessions = Vec::new();
    let mut d = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    while sessions.len() < 25 {
        if market_events::is_trading_day(d) {
            sessions.push(d);
        }
        d = d.pred_opt().unwrap();
    }
    sessions.reverse();
    for s in &sessions {
        let fetch = BarFetch {
            retrieved_at: chrono::Utc::now(),
            provider: "alpaca".into(),
            feed: "sip".into(),
            adjustment: Adjustment::Raw,
            timeframe: "1Day".into(),
            from: *s,
            to: *s,
            symbols: 1,
            symbols_per_request: 200,
            requests: 1,
            asof: None,
            command: "test".into(),
        };
        let mut day = RawDayBars::new(*s, fetch);
        day.bars.insert(
            "A".into(),
            DailyBar {
                o: Some(2.0),
                h: Some(2.1),
                l: Some(1.9),
                c: 2.0,
                v: Some(1000),
                n: Some(10),
                vw: Some(2.0),
            },
        );
        archive.write_raw_bars(&day).unwrap();
    }
    let tod = |d: NaiveDate| TodDay {
        date: Some(d),
        present: vec!["A".into()],
        rows: vec![("A".into(), 3, 1, 100, 200.0)],
    };
    // Every session has a file but the newest.
    for s in &sessions[..24] {
        write_tod(dir.path(), &tod(*s)).unwrap();
    }
    let next = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
    let i = load_inputs(&archive, next, &[]);
    assert_eq!(
        i.tod_sessions, 19,
        "the missing newest session is not replaced"
    );
    assert!(i.missing().unwrap().contains("19 time-of-day sessions"));
    write_tod(dir.path(), &tod(sessions[24])).unwrap();
    assert_eq!(load_inputs(&archive, next, &[]).tod_sessions, 20);
}
