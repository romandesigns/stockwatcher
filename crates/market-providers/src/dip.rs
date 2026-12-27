//! The first dip after an alert, `dip-1` (owner, 2026-12-26: "a short Opportunities list, separate
//! from the alerts"). The one definition: the server's list (`crates/server/src/opportunity`) and
//! the study (`examples/dip_study.rs`) both run this.
//!
//! # The rule (every number fixed before its first test, none tuned)
//!
//! 1. **Can it be traded** ([`tradable`]): a spread of at most 1 % and at least $300,000 traded in
//!    the last five minutes. Over 9,092 alerts of 2026-11-25..12-24 the spread was the largest
//!    single cost, and these two lines are the ones that study already used.
//! 2. **A move worth waiting on**: an alert fired, and from the lowest price of the ten minutes
//!    before it ([`BASE_NS`]) to the high since, the stock is up at least 5 %.
//! 3. **The buy price** is half way back down that move. It rises with every new high until it is
//!    touched.
//! 4. **The entry** is the first print at or below it, within 60 minutes of the stock's last
//!    alert. A print already back at the base is a failed move, not a dip: no entry.
//!
//! What happens after the entry is the house trade ([`crate::backtest::Plan`]): +10 % / −5 % / 30
//! minutes, five seconds after the touch, the spread paid. So the nightly scorecard judges `dip-1`
//! exactly as it judges the alerts, and it earns `proven` only on days after it was written.
//!
//! # Its one test on days gone by ([`STUDY`])
//!
//! 2026-11-25..12-24, 21 days: 1,420 trades, -1.02 % each after costs (99 % interval -1.46..-0.56),
//! 501 made money. Buying the same alerts at once made -1.13 %. So waiting for the dip did not
//! earn money there, and every surface that lists it says so. It is not to be tuned on that month;
//! a different rule is a new id with its own test.

const S: i64 = 1_000_000_000;

/// The kind its entries carry in the notices ledger, and so in the nightly scorecard.
pub const ID: &str = "dip-1";

/// The test in the module docs, as the clients show it until enough new days are in.
pub struct Study {
    pub from: &'static str,
    pub to: &'static str,
    pub trades: u32,
    pub wins: u32,
    pub net_pct: f64,
    pub low_pct: f64,
    pub high_pct: f64,
}
pub const STUDY: Study = Study {
    from: "2026-11-25",
    to: "2026-12-24",
    trades: 1_420,
    wins: 501,
    net_pct: -1.02,
    low_pct: -1.46,
    high_pct: -0.56,
};

/// The widest spread worth paying, basis points of the mid.
pub const MAX_SPREAD_BP: i32 = 100;
/// The least money that changed hands in the five minutes before.
pub const MIN_DOLLARS_5M: f64 = 300_000.0;
/// The window that dollar figure covers.
pub const VOLUME_NS: i64 = 300 * S;
/// How far back the move's low is looked for.
pub const BASE_NS: i64 = 600 * S;
const MIN_RISE: f64 = 0.05;
const RETRACE: f64 = 0.5;
/// How long after its last alert a stock is waited on.
pub const LIFE_NS: i64 = 3_600 * S;

/// Whether a stock can be traded at a reasonable cost, and if not, why. One answer for the list,
/// the panels and the trade card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tradable {
    Yes,
    /// The spread alone costs more than [`MAX_SPREAD_BP`].
    Costly,
    /// Too little trades: an order moves the price, and the way out may not be there.
    Thin,
    /// No quote, so nobody can say. Never read as a yes.
    Unknown,
}

pub fn tradable(spread_bp: Option<i32>, dollars_5m: f64) -> Tradable {
    match spread_bp {
        None => Tradable::Unknown,
        Some(bp) if bp > MAX_SPREAD_BP => Tradable::Costly,
        Some(_) if dollars_5m < MIN_DOLLARS_5M => Tradable::Thin,
        Some(_) => Tradable::Yes,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// This print touched the buy price.
    Entry,
    /// This print gave the whole move back.
    Failed,
}

/// One stock being waited on, from an alert to its dip.
#[derive(Clone, Debug, PartialEq)]
pub struct Dip {
    /// The alert that started it, and the last one since.
    pub alert_ns: i64,
    pub last_alert_ns: i64,
    pub base: f64,
    pub high: f64,
}

impl Dip {
    /// An alert at `price`; `low` is the lowest print of the [`BASE_NS`] before it.
    pub fn new(at_ns: i64, price: f64, low: Option<f64>) -> Self {
        Dip {
            alert_ns: at_ns,
            last_alert_ns: at_ns,
            base: low.map_or(price, |l| l.min(price)),
            high: price,
        }
    }

    /// Another alert on the same stock: waited on for longer, the same move.
    pub fn again(&mut self, at_ns: i64) {
        self.last_alert_ns = self.last_alert_ns.max(at_ns);
    }

    pub fn expired(&self, now_ns: i64) -> bool {
        now_ns > self.last_alert_ns + LIFE_NS
    }

    /// The price to wait for, once the move is large enough to have one.
    pub fn buy(&self) -> Option<f64> {
        (self.base > 0.0 && self.high / self.base - 1.0 >= MIN_RISE)
            .then_some(self.high - RETRACE * (self.high - self.base))
    }

    /// One price-qualifying print after the alert, in time order.
    pub fn print(&mut self, ns: i64, price: f64) -> Option<Step> {
        if ns <= self.alert_ns || price.is_nan() || price <= 0.0 {
            return None;
        }
        if price > self.high {
            self.high = price;
            return None;
        }
        let buy = self.buy()?;
        if price > buy {
            None
        } else if price <= self.base {
            Some(Step::Failed)
        } else {
            Some(Step::Entry)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_buys_half_way_back_and_the_price_follows_a_new_high() {
        let mut d = Dip::new(0, 1.04, Some(1.0));
        assert_eq!(d.buy(), None, "4 % is not a move yet");
        assert_eq!(d.print(S, 1.10), None);
        assert!((d.buy().unwrap() - 1.05).abs() < 1e-9);
        assert_eq!(d.print(2 * S, 1.20), None);
        assert!((d.buy().unwrap() - 1.10).abs() < 1e-9);
        assert_eq!(d.print(3 * S, 1.11), None);
        assert_eq!(d.print(4 * S, 1.09), Some(Step::Entry));
        assert_eq!(d.print(4 * S, 0.99), Some(Step::Failed), "all given back");
        assert_eq!(d.print(0, 1.0), None, "a print from before the alert");
        assert!(!d.expired(LIFE_NS) && d.expired(LIFE_NS + 1));
        d.again(S);
        assert!(!d.expired(LIFE_NS + S));
    }

    #[test]
    fn an_unknown_spread_is_never_a_yes() {
        assert_eq!(tradable(Some(100), 300_000.0), Tradable::Yes);
        assert_eq!(tradable(Some(101), 9e9), Tradable::Costly);
        assert_eq!(tradable(Some(10), 299_999.0), Tradable::Thin);
        assert_eq!(tradable(None, 9e9), Tradable::Unknown);
    }
}
