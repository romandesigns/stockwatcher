//! Trading pauses for an imported day, read off its tape.
//!
//! The live feed carries the exchange's halt statuses; an import is trades only
//! (`/v2/stocks/{symbol}/trades`), so a replay of it never showed a halt. In the owner's session of
//! 2026-12-07 two of the four stocks traded were paused, one three times, and the chart said
//! nothing while no order could fill.
//!
//! The tape does say it. A security reopens in an auction whose print carries the sale condition
//! `5` ([`REOPENING`], market center reopening trade). [`WithPauses`] adds the two statuses the live
//! feed would have carried, one trade of look-ahead at a time:
//!
//! - a silence of at least [`MIN_GAP_NS`] between two consecutive prints of the regular session,
//! - ended by a reopening print,
//! - with at least [`MIN_PRINTS`] prints in the [`BUSY_NS`] before it, so that the last print is
//!   close to when the halt began.
//!
//! The halt is stamped just after the last print and the resume at the first one after. That is
//! when the exchange announced them, so a replay's clock learns of a halt no earlier than the
//! trader did. A pause of a quiet stock, or one that ran into the close, is not found: absent,
//! never guessed.
//!
//! **Checked** against the exchanges' own halt list on 12 days from 2021-11 to 2024-12, every symbol
//! with a tape: it finds 299 of the list's 329 regular-session halts of those symbols. It inferred
//! 334, of which 301 are on the list; the other 33 belong to tickers the list does not have at all
//! and nearly all last a whole 5 or 10 minutes, so they look like halts the list misses. Silence
//! alone, however busy the stock was before, is not enough: it was right 42 times in 100 at 80
//! prints a minute, and 10 at 40.

use std::collections::VecDeque;

use market_events::session::{SessionKind, classify};
use market_events::{MarketEvent, Status, StatusKind, Tape, Trade, UnixNanos};

use crate::source::EventStream;

/// A volatility pause is five minutes; the reopening auction may print a little early.
pub const MIN_GAP_NS: i64 = 285 * 1_000_000_000;
/// How far back [`MIN_PRINTS`] are counted.
pub const BUSY_NS: i64 = 60 * 1_000_000_000;
/// Prints in [`BUSY_NS`] before the silence.
pub const MIN_PRINTS: usize = 5;
/// The sale condition of a reopening auction's print.
pub const REOPENING: &str = "5";

/// One symbol's stream with its inferred pauses ([module docs](self)).
pub struct WithPauses {
    inner: EventStream,
    /// Prints' times in the last [`BUSY_NS`].
    recent: VecDeque<i64>,
    /// Events read ahead or added, in order.
    out: VecDeque<Result<MarketEvent, String>>,
    last: Option<Trade>,
}

impl WithPauses {
    pub fn new(inner: EventStream) -> Self {
        WithPauses {
            inner,
            recent: VecDeque::new(),
            out: VecDeque::new(),
            last: None,
        }
    }

    /// The pause between the last print and `next`, when there was one.
    fn pause(&self, next: &Trade) -> Option<[MarketEvent; 2]> {
        let last = self.last.as_ref()?;
        let regular = |t: UnixNanos| classify(t).filter(|s| s.kind == SessionKind::Regular);
        let silent = next.event_ts.0 - last.event_ts.0 >= MIN_GAP_NS;
        let reopening = next.conditions.iter().any(|c| c.trim() == REOPENING);
        if !silent || !reopening || self.recent.len() < MIN_PRINTS {
            return None;
        }
        let (a, b) = (regular(last.event_ts)?, regular(next.event_ts)?);
        let status = |kind, ts: i64, code: &str, reason: &str| {
            MarketEvent::Status(Status {
                symbol: Some(last.symbol.clone()),
                event_ts: UnixNanos(ts),
                receive_ts: None,
                source: last.source,
                kind,
                code: code.into(),
                reason: reason.into(),
                tape: Tape::default(),
            })
        };
        (a == b).then(|| {
            [
                status(StatusKind::Halt, last.event_ts.0 + 1, "H", "LUDP"),
                status(StatusKind::Resume, next.event_ts.0, "T", ""),
            ]
        })
    }
}

impl Iterator for WithPauses {
    type Item = Result<MarketEvent, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(e) = self.out.pop_front() {
            return Some(e);
        }
        let e = self.inner.next()?;
        let Ok(MarketEvent::Trade(t)) = &e else {
            return Some(e);
        };
        let ts = t.event_ts.0;
        let pause = self.pause(t);
        // An import is in execution order; a late print must not pull the clock back.
        if self.last.as_ref().is_none_or(|l| ts >= l.event_ts.0) {
            self.recent.push_back(ts);
            while self.recent.front().is_some_and(|f| ts - f > BUSY_NS) {
                self.recent.pop_front();
            }
            self.last = Some(t.clone());
        }
        let Some([halt, resume]) = pause else {
            return Some(e);
        };
        self.out.push_back(Ok(resume));
        self.out.push_back(e);
        Some(Ok(halt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_events::Price;
    use market_events::session::et;

    const SEC: i64 = 1_000_000_000;

    /// Every print after a long gap is a reopening one when `reopens`.
    fn stream(from: (u32, u32), gaps: &[i64], reopens: bool) -> Vec<Result<MarketEvent, String>> {
        let day = "2026-12-07".parse().unwrap();
        let mut t = et(day, from.0, from.1, 0, 0).unwrap().0;
        let mut v = Vec::new();
        for (i, g) in std::iter::once(&0).chain(gaps).enumerate() {
            t += g * SEC;
            let mut p = Trade::new("WFF", UnixNanos(t), Price::from_cents(178), 100, i as u64);
            if reopens && *g >= 200 {
                p.conditions = vec!["@".into(), "5".into(), "X".into()];
            }
            v.push(Ok(MarketEvent::Trade(p)));
        }
        v
    }

    fn statuses(v: Vec<Result<MarketEvent, String>>) -> Vec<(usize, StatusKind, i64)> {
        WithPauses::new(Box::new(v.into_iter()))
            .enumerate()
            .filter_map(|(i, e)| match e.unwrap() {
                MarketEvent::Status(s) => Some((i, s.kind, s.event_ts.0)),
                _ => None,
            })
            .collect()
    }

    /// A print a second, then five minutes of nothing, then prints again.
    fn busy_then(gap: i64) -> Vec<i64> {
        let mut g = vec![1; 60];
        g.push(gap);
        g.extend([1, 1, 1]);
        g
    }

    #[test]
    fn a_silence_ended_by_a_reopening_print_was_a_pause() {
        let v = stream((9, 31), &busy_then(300), true);
        let ts = |i: usize| match v[i].as_ref().unwrap() {
            MarketEvent::Trade(t) => t.event_ts.0,
            _ => unreachable!(),
        };
        let (last, first) = (ts(60), ts(61));
        assert_eq!(
            statuses(v),
            [
                (61, StatusKind::Halt, last + 1),
                (62, StatusKind::Resume, first)
            ]
        );
    }

    #[test]
    fn a_quiet_stock_a_short_silence_and_the_close_are_not_pauses() {
        // However busy it was: no reopening print, no pause.
        assert!(statuses(stream((9, 31), &busy_then(300), false)).is_empty());
        assert!(statuses(stream((11, 0), &[20, 25, 300, 20], true)).is_empty());
        assert!(statuses(stream((9, 31), &busy_then(200), true)).is_empty());
        // From the regular session into after hours, and before the open.
        assert!(statuses(stream((15, 57), &busy_then(300), true)).is_empty());
        assert!(statuses(stream((8, 0), &busy_then(300), true)).is_empty());
    }
}
