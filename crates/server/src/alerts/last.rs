//! `alerts.status` `last`: each alerted symbol's newest in-order eligible trade, so the clients
//! can draw how close the price is to an alert's level (the Alerts page's proximity meter, owner
//! 2026-12-06). The quote board cannot supply it: it is a price-band firehose, and an alert can
//! watch any symbol.
//!
//! The price is the evaluator's own ([`super::eval::Evaluator::last_prices`], read-only): the
//! very print a level condition compares against, so the meter and the alert never disagree, and
//! publishing it cannot change what fires (the eval test
//! `reading_the_last_prices_never_changes_what_fires`). Throttled: read on the task's 1 s tick,
//! sent at most every [`LAST_EVERY_MS`] and only when a price moved, so a busy symbol costs one
//! small frame every 2 s, not one per print.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;

/// The least time between two `last` frames.
pub const LAST_EVERY_MS: i64 = 2_000;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct LastPrice {
    pub price: f64,
    /// Epoch ms of the print.
    pub ts: i64,
}

pub type LastMap = Arc<BTreeMap<String, LastPrice>>;

/// serde without its `rc` feature: the map behind the `Arc`.
pub fn serialize<S: serde::Serializer>(m: &LastMap, s: S) -> Result<S::Ok, S::Error> {
    m.as_ref().serialize(s)
}

#[derive(Default)]
pub struct LastPrices {
    sent: LastMap,
    sent_at: Option<i64>,
}

impl LastPrices {
    /// What clients hold now (the snapshot's and every status frame's `last`).
    pub fn current(&self) -> LastMap {
        self.sent.clone()
    }

    /// Takes the evaluator's prices; true when they differ from the ones sent and the throttle
    /// allows a frame (the caller then broadcasts `alerts.status` with [`LastPrices::current`]).
    pub fn update<'a>(
        &mut self,
        prices: impl Iterator<Item = (&'a str, i64, f64)>,
        now: i64,
    ) -> bool {
        if self.sent_at.is_some_and(|t| now - t < LAST_EVERY_MS) {
            return false;
        }
        let next: BTreeMap<String, LastPrice> = prices
            .filter(|(_, _, p)| p.is_finite() && *p > 0.0)
            .map(|(s, ts, price)| (s.to_string(), LastPrice { price, ts }))
            .collect();
        if *self.sent == next {
            return false;
        }
        self.sent = Arc::new(next);
        self.sent_at = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_on_a_change_at_most_every_two_seconds() {
        let mut l = LastPrices::default();
        assert!(l.current().is_empty());
        assert!(!l.update(std::iter::empty(), 0), "nothing to say");
        assert!(l.update([("XLAB", 10, 2.5)].into_iter(), 1_000));
        assert_eq!(l.current()["XLAB"], LastPrice { price: 2.5, ts: 10 });
        // Moved again within 2 s: held back, then sent.
        assert!(!l.update([("XLAB", 20, 2.6)].into_iter(), 2_500));
        assert_eq!(l.current()["XLAB"].price, 2.5);
        assert!(l.update([("XLAB", 20, 2.6)].into_iter(), 3_000));
        // Unchanged: no frame however long it waits.
        assert!(!l.update([("XLAB", 20, 2.6)].into_iter(), 60_000));
        // A symbol whose last alert was deleted drops out.
        assert!(l.update(std::iter::empty(), 61_000));
        assert!(l.current().is_empty());
    }

    #[test]
    fn never_publishes_a_bad_price() {
        let mut l = LastPrices::default();
        assert!(l.update(
            [("A", 1, f64::NAN), ("B", 1, 0.0), ("C", 1, 1.25)].into_iter(),
            0
        ));
        assert_eq!(l.current().keys().collect::<Vec<_>>(), vec!["C"]);
    }

    #[test]
    fn serializes_as_price_and_ts() {
        let mut l = LastPrices::default();
        l.update([("XLAB", 1_700, 2.5)].into_iter(), 0);
        assert_eq!(
            serde_json::to_string(&*l.current()).unwrap(),
            r#"{"XLAB":{"price":2.5,"ts":1700}}"#
        );
    }
}
