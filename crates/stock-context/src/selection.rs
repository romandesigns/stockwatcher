//! Ross selection observations. No admission, ranking, detector or policy changes.
use crate::engine::VolumeFacts;
use crate::evaluate::Coverage;
use crate::pillar::{PillarResult, Tri};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RvolReading {
    pub milli: Option<i64>,
    pub lower_bound: bool,
    pub reason: &'static str,
}

/// A pillar can retain a diagnostic gross value even when its verdict is UNKNOWN.
/// That value must not become apparently exact participation on a watchlist row.
pub fn rvol_reading(p: Option<&PillarResult>, volume: &VolumeFacts) -> RvolReading {
    let reason = p.map_or("no_rvol_evidence", |p| p.reason);
    let milli = p
        .filter(|p| {
            !volume.integrity.history_pending
                && !volume.integrity.volume_untrusted
                && p.state != Tri::Unknown
        })
        .and_then(|p| p.value)
        .filter(|v| *v >= 0);
    RvolReading {
        milli,
        lower_bound: milli.is_some() && volume.coverage != Coverage::Complete,
        reason,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FloatRotation {
    pub milli: Option<u64>,
    pub lower_bound: bool,
    pub reason: &'static str,
    pub float_as_of: Option<i64>,
}

/// Only actual, usable float. Outstanding-only evidence proves a float ceiling,
/// not the float itself; do not conflate that separate basis with float rotation.
pub fn float_rotation(
    p: Option<&PillarResult>,
    volume: &VolumeFacts,
    cutoff: i64,
    max_age_secs: i64,
) -> FloatRotation {
    let unavailable = |reason| FloatRotation {
        milli: None,
        lower_bound: false,
        reason,
        float_as_of: p.and_then(|p| p.as_of),
    };
    if volume.integrity.history_pending {
        return unavailable("history_pending");
    }
    if volume.integrity.volume_untrusted {
        return unavailable("volume_untrusted");
    }
    let Some(p) = p else {
        return unavailable("no_float_evidence");
    };
    if p.reason == crate::evaluate::BELOW_MAX_VIA_OUTSTANDING {
        return unavailable("outstanding_is_not_float");
    }
    let Some(shares) = p.value.filter(|v| *v > 0) else {
        return unavailable("no_usable_float");
    };
    let Some(at) = p.as_of else {
        return unavailable("float_time_unknown");
    };
    if at > cutoff {
        return unavailable("float_from_future");
    }
    if i128::from(cutoff) - i128::from(at) > i128::from(max_age_secs) * 1_000_000_000 {
        return unavailable("float_stale");
    }
    // A FAIL may be a perfectly usable float above the selection ceiling.
    if p.state == Tri::Unknown {
        return unavailable("float_unavailable");
    }
    let ratio = u128::from(volume.shares) * 1000 / shares as u128;
    let Ok(milli) = u64::try_from(ratio) else {
        return unavailable("ratio_out_of_range");
    };
    FloatRotation {
        milli: Some(milli),
        lower_bound: volume.coverage != Coverage::Complete,
        reason: "observed_volume_over_float",
        float_as_of: Some(at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Integrity, PillarId};
    fn volume() -> VolumeFacts {
        VolumeFacts {
            shares: 12_500_000,
            dollars: 0,
            trades: 1,
            coverage: Coverage::Complete,
            coverage_reason: None,
            integrity: Integrity::default(),
        }
    }
    fn pillar() -> PillarResult {
        PillarResult::new(
            PillarId::Float,
            Tri::Pass,
            Some(5_000_000),
            "shares",
            "< 20000000".into(),
            "below_max",
        )
        .as_of(Some(1))
    }
    #[test]
    fn rotation_is_exact_integer_and_incomplete_volume_is_labelled() {
        let p = pillar();
        let mut v = volume();
        assert_eq!(float_rotation(Some(&p), &v, 2, 345600).milli, Some(2500));
        v.coverage = Coverage::Unverified;
        assert!(float_rotation(Some(&p), &v, 2, 345600).lower_bound);
        v.coverage = Coverage::Partial;
        assert!(float_rotation(Some(&p), &v, 2, 345600).lower_bound);
    }
    #[test]
    fn rotation_refuses_false_precision() {
        let mut p = pillar();
        let mut v = volume();
        p.reason = crate::evaluate::BELOW_MAX_VIA_OUTSTANDING;
        assert_eq!(
            float_rotation(Some(&p), &v, 2, 10).reason,
            "outstanding_is_not_float"
        );
        p = pillar();
        p.value = Some(0);
        assert!(float_rotation(Some(&p), &v, 2, 10).milli.is_none());
        p = pillar();
        assert_eq!(
            float_rotation(Some(&p), &v, 0, 10).reason,
            "float_from_future"
        );
        assert_eq!(
            float_rotation(Some(&p), &v, 11_000_000_002, 10).reason,
            "float_stale"
        );
        v.integrity.history_pending = true;
        assert_eq!(
            float_rotation(Some(&p), &v, 2, 10).reason,
            "history_pending"
        );
        v.integrity.history_pending = false;
        v.integrity.volume_untrusted = true;
        assert_eq!(
            float_rotation(Some(&p), &v, 2, 10).reason,
            "volume_untrusted"
        );
    }
    #[test]
    fn rvol_never_presents_gross_untrusted_volume_as_a_bound() {
        let mut p = pillar();
        p.value = Some(9000);
        let mut v = volume();
        assert_eq!(rvol_reading(Some(&p), &v).milli, Some(9000));
        v.coverage = Coverage::Unverified;
        assert!(rvol_reading(Some(&p), &v).lower_bound);
        v.integrity.volume_untrusted = true;
        p.reason = "at_or_above_min_net_of_unplaced";
        assert!(rvol_reading(Some(&p), &v).milli.is_none());
        v.integrity.volume_untrusted = false;
        p.state = Tri::Unknown;
        assert!(rvol_reading(Some(&p), &v).milli.is_none());
    }

    #[test]
    fn a_large_usable_float_still_has_rotation_but_an_unknown_float_does_not() {
        let mut p = pillar();
        p.state = Tri::Fail;
        p.value = Some(25_000_000);
        assert_eq!(float_rotation(Some(&p), &volume(), 2, 10).milli, Some(500));
        p.state = Tri::Unknown;
        assert_eq!(
            float_rotation(Some(&p), &volume(), 2, 10).reason,
            "float_unavailable"
        );
    }
}
