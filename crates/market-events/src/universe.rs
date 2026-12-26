//! The Stockwatcher price universe: which stocks are candidates at all.
//!
//! Owner decision (2026-10-17): only stocks priced **$0.10 through $25.00 per share** (both ends
//! inclusive) are let through to anything the user sees. The spec's earlier $0.15 floor is
//! superseded. One definition lives here so the server, the provider simulator and any future
//! consumer cannot disagree about the band.
//!
//! The band is applied to a stock's latest price-qualifying trade at the current clock (replay
//! or live): a stock moves in and out of the candidate set as it trades through the edges.

use crate::Price;

/// An inclusive price band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriceBand {
    pub min: Price,
    pub max: Price,
}

impl PriceBand {
    /// $0.10 through $25.00.
    pub const DEFAULT: PriceBand = PriceBand {
        min: Price::from_cents(10),
        max: Price::from_cents(2500),
    };

    pub fn new(min: Price, max: Price) -> Result<Self, String> {
        if min.micros() <= 0 || max < min {
            return Err(format!("invalid price band {min}..={max}"));
        }
        Ok(PriceBand { min, max })
    }

    /// Inclusive on both ends: $0.10 and $25.00 are candidates.
    pub fn contains(&self, price: Price) -> bool {
        price >= self.min && price <= self.max
    }
}

impl Default for PriceBand {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Whether `symbol` is one of the exchanges' own test issues, whose prints on the live tapes are
/// system checks, never a market: Nasdaq's `Z?ZZT` (ZVZZT, ZWZZT, …) and the listing exchanges'
/// `?TEST` (NTEST, ATEST, with or without a suffix). ZVZZT "ran" at most opens and reached the
/// phone as an alert 54 times in two months before this (2026-12-26).
pub fn is_test_issue(symbol: &str) -> bool {
    match symbol.as_bytes() {
        [b'Z', _, b'Z', b'Z', b'T'] => true,
        [_, b'T', b'E', b'S', b'T', rest @ ..] => rest.is_empty() || rest[0] == b'.',
        _ => false,
    }
}

/// Whether an asset name is an exchange-traded fund's or note's (mostly the 2x single-stock
/// ones: "GraniteShares 2x Long NBIS Daily ETF"). By name, the only field the asset list has.
pub fn is_fund_name(name: &str) -> bool {
    const WORDS: [&str; 8] = [
        "etf",
        "etfs",
        "etn",
        "etns",
        "proshares",
        "direxion",
        "ishares",
        "graniteshares",
    ];
    let lower = name.to_lowercase();
    lower.contains("daily target")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| WORDS.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_test_issues_are_not_stocks() {
        for s in ["ZVZZT", "ZWZZT", "ZXZZT", "NTEST", "ATEST.A", "ZTEST"] {
            assert!(is_test_issue(s), "{s}");
        }
        for s in ["ZZZ", "TEST", "ATESTS", "MSAI", "FAKEPACA", "SMPL", ""] {
            assert!(!is_test_issue(s), "{s}");
        }
    }

    #[test]
    fn funds_are_told_from_companies_by_name() {
        for n in [
            "GraniteShares ETF Trust GraniteShares 2x Long NBIS Daily ETF",
            "ProShares Ultra Silver",
            "MicroSectors FANG+ 3X Leveraged ETNs",
            "T-REX 2X Inverse MSTR Daily Target",
        ] {
            assert!(is_fund_name(n), "{n}");
        }
        for n in [
            "MultiSensor AI Holdings, Inc. Common Stock",
            "Netflix, Inc.",
            "Getfugu Holdings",
            "X3 Acquisition Corp. Ltd. Warrant",
            "",
        ] {
            assert!(!is_fund_name(n), "{n}");
        }
    }

    #[test]
    fn default_band_is_ten_cents_to_twenty_five_dollars_inclusive() {
        let b = PriceBand::DEFAULT;
        assert!(b.contains(Price::from_cents(10)));
        assert!(b.contains(Price::from_cents(2500)));
        assert!(b.contains(Price::from_micros(100_000)));
        assert!(!b.contains(Price::from_micros(99_999)));
        assert!(!b.contains(Price::from_micros(25_000_001)));
    }

    #[test]
    fn rejects_inverted_or_non_positive_bands() {
        assert!(PriceBand::new(Price::from_cents(500), Price::from_cents(100)).is_err());
        assert!(PriceBand::new(Price::from_cents(0), Price::from_cents(100)).is_err());
        assert!(PriceBand::new(Price::from_cents(10), Price::from_cents(10)).is_ok());
    }
}
