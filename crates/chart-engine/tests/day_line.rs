//! The Ross Panel row chart's day line: one close per completed interval from the date's first
//! price, quiet intervals carried, overnight and the forming interval left out.
mod common;

use chart_engine::{ChartEngine, Timeframe};
use common::*;
use market_events::{SessionKind, UnixNanos};

fn closes(e: &ChartEngine) -> Vec<String> {
    let line = e.day_line(SYM, Timeframe::S30).expect("a line");
    line.closes.iter().map(|p| p.to_string()).collect()
}

#[test]
fn day_line_is_index_aligned_and_ends_at_the_last_completed_interval() {
    let mut e = ChartEngine::default();
    apply_all(
        &mut e,
        &[
            // Overnight (20:00–04:00 belongs to the date but not to its extended day).
            ev(trade(at(3, 59, 0, 0), "2.50", 100, 1)),
            ev(trade(at(4, 0, 5, 0), "3.00", 100, 2)),
            ev(trade(at(4, 0, 40, 0), "3.10", 100, 3)),
            // 04:01:00–04:02:00: nothing traded, the close carries.
            ev(trade(at(4, 2, 10, 0), "3.20", 100, 4)),
            // Forming at the clock below: not a close yet.
            ev(trade(at(4, 3, 5, 0), "3.40", 100, 5)),
        ],
    );
    e.advance_clock(at(4, 3, 15, 0));
    let line = e.day_line(SYM, Timeframe::S30).expect("a line");
    assert_eq!(line.start, at(4, 0, 0, 0));
    assert_eq!(line.step, Timeframe::S30);
    assert_eq!(line.session.kind, SessionKind::Pre);
    assert_eq!(line.session.date, day());
    assert_eq!(closes(&e), ["3.00", "3.10", "3.10", "3.10", "3.20", "3.20"]);

    // The clock moving on completes the forming interval and carries its close to the clock.
    e.advance_clock(at(4, 4, 31, 0));
    assert_eq!(
        closes(&e),
        [
            "3.00", "3.10", "3.10", "3.10", "3.20", "3.20", "3.40", "3.40", "3.40"
        ]
    );
}

#[test]
fn day_line_stops_at_the_dates_last_session() {
    let mut e = ChartEngine::default();
    apply_all(&mut e, &[ev(trade(at(19, 59, 0, 0), "5.00", 100, 1))]);
    // Long after 20:00: the line ends with the after-hours session, it does not run on.
    e.advance_clock(UnixNanos(at(19, 59, 0, 0).0 + 3 * 3600 * 1_000_000_000));
    let line = e.day_line(SYM, Timeframe::S30).unwrap();
    assert_eq!(line.start, at(19, 59, 0, 0));
    assert_eq!(line.closes.len(), 2);
}

#[test]
fn no_line_without_a_price_or_a_symbol() {
    let e = ChartEngine::default();
    assert!(e.day_line(SYM, Timeframe::S30).is_none());
}

/// Top Gainers by session (crates/server/src/movers.rs): one session's buckets only, overnight
/// included, carried to the clock but never past the session's end.
#[test]
fn session_line_keeps_one_session_and_stops_at_its_end() {
    use market_events::SessionId;
    let mut e = ChartEngine::default();
    apply_all(
        &mut e,
        &[
            ev(trade(at(3, 58, 10, 0), "2.40", 100, 1)),
            ev(trade(at(3, 59, 0, 0), "2.50", 100, 2)),
            ev(trade(at(4, 0, 5, 0), "3.00", 100, 3)),
            ev(trade(at(9, 30, 5, 0), "4.00", 100, 4)),
        ],
    );
    e.advance_clock(at(9, 31, 1, 0));
    let id = |k| SessionId::new(day(), k);
    let night = e
        .session_line(SYM, Timeframe::S30, id(SessionKind::Overnight))
        .expect("overnight line");
    assert_eq!(night.start, at(3, 58, 0, 0));
    let s: Vec<String> = night.closes.iter().map(|p| p.to_string()).collect();
    // 03:58:00, 03:58:30 (carried), 03:59:00, 03:59:30 (carried): ends at 04:00.
    assert_eq!(s, ["2.40", "2.40", "2.50", "2.50"]);
    let pre = e
        .session_line(SYM, Timeframe::S30, id(SessionKind::Pre))
        .expect("pre line");
    assert_eq!(pre.start, at(4, 0, 0, 0));
    // 04:00:00 to 09:29:30: 660 intervals, all after the first carried, none past 09:30.
    assert_eq!(pre.closes.len(), 660);
    let reg = e
        .session_line(SYM, Timeframe::S30, id(SessionKind::Regular))
        .expect("regular line");
    assert_eq!(reg.start, at(9, 30, 0, 0));
    assert_eq!(reg.closes.len(), 2);
    assert!(
        e.session_line(SYM, Timeframe::S30, id(SessionKind::After))
            .is_none()
    );
}
