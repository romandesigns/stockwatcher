//! When a halt is a LULD trading pause, and when it should reopen (`halts.reopen.v1` in the
//! server's `welcome.features`).
//!
//! The clients used to work this out: "reason LUDP, so it reopens 5 minutes after the start". That
//! promised a time the exchange had not promised, and it kept counting down to it after the pause
//! had been extended. The rule is here, once, for the chart's halts ([`crate::wire::HaltWire`]) and
//! the server's Halt watcher cards.
//!
//! Measured on four recorded days (2026-12-10, -14, -15, -16: 294 pauses that resumed):
//! - 219 resumed 5:00 after the start, to within 2 ms of exchange time;
//! - 73 ran longer, mostly in further 5-minute steps (10:00, 15:00 and up), and **nothing on the
//!   status feed says so beforehand**: an extended pause shows only as a resume that did not come.
//!   So an extension is reported as a fact with no new time, never as another estimate;
//! - the listing exchange does not reopen a pause that starts in the last ten minutes of the
//!   regular session; it goes to the closing auction. Of the four seen, three resumed at 16:00 and
//!   one not at all, so those get no estimate either;
//! - Nasdaq (tape C) sends reason `LUDP`; NYSE, NYSE American and Arca (tapes A and B) send `M`,
//!   which is the same 5-minute pause (20 of 22 resumed at 5:00, the others at 5:11 and 10:00).

use market_events::{SessionKind, UnixNanos, classify};

/// A LULD trading pause's length.
pub const LULD_PAUSE_NS: i64 = 5 * 60 * 1_000_000_000;

/// How long past [`LULD_PAUSE_NS`] a pause with no resume counts as extended. The resume of a pause
/// that was not extended reached our socket 13 ms after the five minutes at the median, 868 ms at
/// worst (219 pauses); calling it extended sooner would flash the word on a normal reopening.
pub const EXTENDED_GRACE_NS: i64 = 2 * 1_000_000_000;

/// A pause starting with this much of the regular session left, or less, is left to the closing
/// auction (module docs).
const NO_REOPENING_NS: i64 = 10 * 60 * 1_000_000_000;

/// Whether a halt with this provider reason (Alpaca `rc`), starting at `start` (epoch ns), is a
/// LULD trading pause. `M` is the CTA's volatility pause, and only trusted as one in the regular
/// session, the only time the Plan pauses anything.
pub fn is_luld_pause(reason: &str, start: i64) -> bool {
    match reason {
        "LUDP" | "LUDS" => true,
        "M" => classify(UnixNanos(start)).is_some_and(|s| s.kind == SessionKind::Regular),
        _ => false,
    }
}

/// When a LULD pause that started at `start` should reopen (epoch ns), or `None` when that is not
/// known: another kind of halt, outside the regular session, or its last ten minutes.
pub fn reopen_est(reason: &str, start: i64) -> Option<i64> {
    if !is_luld_pause(reason, start) {
        return None;
    }
    let s = classify(UnixNanos(start)).filter(|s| s.kind == SessionKind::Regular)?;
    let (_, close) = s.bounds()?;
    (start < close.0 - NO_REOPENING_NS).then_some(start + LULD_PAUSE_NS)
}

/// When a LULD pause that has not resumed counts as extended (epoch ns).
pub fn extended_at(start: i64) -> i64 {
    start + LULD_PAUSE_NS + EXTENDED_GRACE_NS
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use market_events::session::et;

    const SEC: i64 = 1_000_000_000;

    fn at(d: (i32, u32, u32), h: u32, m: u32, s: u32) -> i64 {
        et(NaiveDate::from_ymd_opt(d.0, d.1, d.2).unwrap(), h, m, s, 0)
            .unwrap()
            .0
    }

    #[test]
    fn a_luld_pause_reopens_five_minutes_on() {
        let t = at((2026, 12, 15), 9, 30, 43);
        for r in ["LUDP", "LUDS", "M"] {
            assert!(is_luld_pause(r, t), "{r}");
            assert_eq!(reopen_est(r, t), Some(t + 300 * SEC), "{r}");
        }
        assert_eq!(extended_at(t), t + 302 * SEC);
        // News, additional information, an IPO, an unknown reason: nobody knows when.
        for r in ["T1", "T12", "IPO1", "P", "A", ""] {
            assert!(!is_luld_pause(r, t), "{r}");
            assert_eq!(reopen_est(r, t), None, "{r}");
        }
    }

    #[test]
    fn no_estimate_in_the_last_ten_minutes_or_outside_the_regular_session() {
        let d = (2026, 12, 15);
        assert!(reopen_est("LUDP", at(d, 15, 49, 59)).is_some());
        assert_eq!(reopen_est("LUDP", at(d, 15, 50, 0)), None);
        assert!(is_luld_pause("LUDP", at(d, 15, 50, 0)), "still a pause");
        // An early close moves it: 13:00 on the day after Thanksgiving.
        let early = (2026, 11, 27);
        assert!(reopen_est("LUDP", at(early, 12, 49, 0)).is_some());
        assert_eq!(reopen_est("LUDP", at(early, 12, 50, 0)), None);
        // `M` in the evening is not a volatility pause.
        assert!(!is_luld_pause("M", at(d, 18, 0, 0)));
        assert_eq!(reopen_est("LUDP", at(d, 8, 0, 0)), None);
    }
}
