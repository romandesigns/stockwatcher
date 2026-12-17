//! Compact chart snapshots (`wire.compact.v1`; Rust-offload batch E): the same JSON frames,
//! smaller, for a client that asks with `compact: true` on `chart.subscribe` (the phone, on
//! cellular). Any other client gets the frames it always got, byte for byte.
//!
//! Two things are left out, and nothing else changes:
//!
//! - **`tNs` (and a gap's `endNs`) where it is `t` × 1e6.** A bar starts on a whole second, so its
//!   exchange-ns twin says nothing the ms does not; the client already reads the ms field when
//!   the twin is absent (packages/chart-core/src/wireTime.ts). Checked per value, not assumed:
//!   one that is not derivable is sent. Times of events rather than bars (halts, LULD points, the
//!   sessions, the clock, trades) keep their twins.
//! - **Digits past the 7th of the indicator values** in `chart.indicators`. A value is drawn and
//!   printed with at most 6. This loosens the snapshot's "bit-identical to the series" contract
//!   to "within half a unit of the 7th significant digit" for compact clients only; the series on
//!   the server are never rounded, so nothing accumulates, and `chart.indicator` increments
//!   still carry the exact values.

use chart_engine::wire::{ChartSnapshot, NS_OMITTED};

/// The `welcome.features` entry: a client sends `compact` only when it sees it (an older server
/// would ignore the field and send the full frames, which the client reads just as well).
pub const FEATURE: &str = "wire.compact.v1";

/// Significant digits kept of an indicator value.
pub const DIGITS: i32 = 7;

/// `x` at [`DIGITS`] significant digits: the double nearest that decimal, so it prints with no
/// more digits than that.
pub fn round7(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let shift = DIGITS - 1 - x.abs().log10().floor() as i32;
    // One correctly rounded operation on two exactly held numbers (an integer of at most 8
    // digits, a power of ten up to 1e22) is the nearest double to the decimal itself.
    if (0..=22).contains(&shift) {
        let p = 10f64.powi(shift);
        (x * p).round() / p
    } else if (-22..0).contains(&shift) {
        let p = 10f64.powi(-shift);
        (x / p).round() * p
    } else {
        format!("{x:.*e}", DIGITS as usize - 1).parse().unwrap_or(x)
    }
}

/// Marks every bar time of `snap` whose twin is derivable as left out ([`NS_OMITTED`]).
pub fn compact(snap: &mut ChartSnapshot) {
    let derive = |ms: i64, ns: &mut i64| {
        if ms.checked_mul(1_000_000) == Some(*ns) {
            *ns = NS_OMITTED;
        }
    };
    for c in &mut snap.candles {
        derive(c.t, &mut c.t_ns);
    }
    for g in &mut snap.gaps {
        derive(g.t, &mut g.t_ns);
        derive(g.end, &mut g.end_ns);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_significant_digits_within_half_a_unit_and_never_more_digits() {
        let mut x = 1.234_567_891_234e-9;
        while x < 1e13 {
            for v in [x, -x, x * 0.999_999_95, x * 7.654_321_987] {
                let r = round7(v);
                // Half a unit of the 7th digit, with the rounding of this check's own arithmetic.
                let unit = 10f64.powi(v.abs().log10().floor() as i32 - 6);
                assert!((r - v).abs() <= unit * 0.500_001, "{v} -> {r}");
                let digits = format!("{r:e}")
                    .split('e')
                    .next()
                    .unwrap()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .count();
                assert!(digits <= 7, "{v} -> {r} prints {digits} digits");
                assert_eq!(r, format!("{v:.6e}").parse::<f64>().unwrap(), "{v}");
            }
            x *= 1.37;
        }
        assert_eq!(round7(0.0), 0.0);
        assert!(round7(f64::NAN).is_nan());
        assert_eq!(round7(0.25), 0.25);
    }
}
