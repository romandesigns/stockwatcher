//! The anti-spike guard (owner, 2026-11-27): one shared check in the Runners delivery path
//! (`super::Task::deliver`), so every detector that sends a notice, existing or future, is covered
//! without code of its own.
//!
//! # Why
//!
//! Two pre-market pump-and-dumps on tiny floats, 2026-11-27 (evidence of the failure mode only;
//! nothing from that day, or from 2026-10-21 on, chose any number below):
//!
//! - **POM** (199K float) went from $3.21 to $38.00 inside the 07:02 ET minute and was back at
//!   $3.87 by 07:03. Its Breakout fired at **$25.00** at 07:02:45, in the same second as the high,
//!   and reached the phone. Later Buying burst and Signals alerts fired at $6.95–7.03 on a second
//!   leg that peaked at $7.41.
//! - **UFG** (538K float) spiked from $2.21 to $3.00 in the 07:49 minute and collapsed the next.
//!   Follow-up, Breakout and Float rotation all fired at **$2.83** at 07:50:00, when the bar
//!   closed.
//!
//! In both, the alert price was far above where the stock had traded a minute earlier: the alert
//! described a move that was already over, at its top. The UFG alerts that did work came later,
//! after the collapse (VWAP reclaim at $2.20, Signals at $2.18), and this guard leaves those alone.
//!
//! # The rule ([`judge`]), fixed a priori
//!
//! A notice is **spiking** when its price `p` is
//!
//! 1. at least [`ABOVE_LOW_PCT`] (40 %) above the lowest print of the preceding
//!    [`LOW_WINDOW_NS`] (60 s), **or**
//! 2. at least [`VWAP_MULTIPLE`] (2×) the volume-weighted price of the preceding
//!    [`VWAP_WINDOW_NS`] (5 minutes);
//!
//! and leg 1 uses the lower [`ABOVE_LOW_PCT_UNPROTECTED`] (25 %) outside the regular session
//! (pre-market, after hours, overnight) or on a float under [`SMALL_FLOAT_SHARES`] (1M shares).
//! Both windows end at the notice's own time (`at_ns`) and include it; no print after it is read.
//! A leg whose window holds no print (or, for the VWAP, no volume-counted share, or a window the
//! engine no longer fully retains) says nothing: a stock with no recent tape is never "spiking".
//!
//! # What it does
//!
//! **It warns; it never holds** (owner, 2026-11-28). A first version held a spiking notice from
//! the phones; it was never shipped, because on Train the alerts it would have held reached
//! good-v1 *more* often than the rest (26.4 % against 21.1 %, though 11 % of them also fell 40 %
//! or more): a spike-top price is a warning sign, not proof the alert is worthless.
//!
//! With "Warn on sudden spikes" on (`alerts.prefs` `warnSpikes`, **default on**,
//! `super::model::Prefs::warn_spikes`), a spiking notice is delivered exactly as it would be
//! without the guard (every limit on both paths decides it as before, so no alert is added or
//! removed anywhere) and marked as fired just after a spike: [`LABEL`] as the last line of the
//! push body and of the desktop / web notice ([`label_body`], [`label_frame`]), `spike: true` on
//! the desk frame, the push data and its Runners row (cleared by the row's next notice that is
//! not spiking). With it off nothing is marked. Both ledger lines carry the facts (`spike`: the
//! verdict, the numbers, the threshold and whether it was `warned`), whether the setting is on or
//! off, so the rule can be scored on the ledger later.
//!
//! Exchange halts and resumptions and the Halt watcher's gauge are never judged ([`applies`]):
//! they report a trading state or warn of one, they are not entries.
//!
//! # Why these numbers (chosen before any measurement; never tuned)
//!
//! - **60 s / 40 %.** A minute is the horizon "where it traded moments ago" means to a person
//!   looking at a 1-minute chart, and the shortest window that always contains the bar before the
//!   one an alert fires on. 40 % in one minute is far outside what a stock does on news-driven
//!   momentum that can be bought: the Runners paths fire on +5 % to +20 % moves over minutes (the
//!   "Run +20%" and Fast move "+8 % in 60 s" definitions), so a normal breakout alert sits a few
//!   percent to ~20 % above its minute low. Twice the fastest path's own trigger, with a margin,
//!   is a jump that only an illiquid print run produces.
//! - **2× the 5-minute VWAP.** The second leg catches a spike that climbed over a few minutes, so
//!   no single minute moved 40 %. Five minutes is the window the Runners paths already use for
//!   volume and dollars (rvol5, dol_5m); doubling the price every buyer of the last five minutes
//!   paid on average means most of them are sitting on +100 %, the condition for a dump.
//! - **25 % outside the regular session or under a 1M float.** Limit Up-Limit Down only runs in
//!   the regular session: there, a stock under $3 that moves more than 20 % (75 % under $0.75)
//!   from its 5-minute reference is paused, so a 40 %-in-a-minute alert mostly cannot happen
//!   without a halt between. Outside it nothing stops a print run, and a float under 1M shares
//!   (POM 199K, UFG 538K) can be moved that far by a few hundred thousand dollars. The lower bar
//!   is roughly LULD's own 20 % band plus a margin.
//! - **No exceptions by detector.** The point is one rule every detector gets; a detector that
//!   wants to alert on a spike on purpose would have to argue for it, in its own commit.

use serde_json::{Value, json};

use crate::rocket::NoticeKind;

/// Leg 1's window: the lowest print of the last minute before the notice.
pub const LOW_WINDOW_NS: i64 = 60 * 1_000_000_000;
/// Leg 2's window: the VWAP of the last five minutes before the notice.
pub const VWAP_WINDOW_NS: i64 = 5 * 60 * 1_000_000_000;
/// Leg 1 in the regular session on a float of 1M shares or more: +40 % above the minute's low.
pub const ABOVE_LOW_PCT: f64 = 40.0;
/// Leg 1 outside the regular session (no LULD) or on a float under [`SMALL_FLOAT_SHARES`].
pub const ABOVE_LOW_PCT_UNPROTECTED: f64 = 25.0;
/// Leg 2: the price at least this multiple of the 5-minute VWAP.
pub const VWAP_MULTIPLE: f64 = 2.0;
/// A float under this many shares takes the lower leg-1 threshold.
pub const SMALL_FLOAT_SHARES: f64 = 1_000_000.0;
/// What the desktop, web and ledger say about a spiking notice (packages/shared `spikeWarning.ts`
/// has the same words for the chips).
pub const LABEL: &str = "Spiking: likely near the top, wait for a pullback";

/// The session part a notice happened in, for the threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Regular,
    /// Pre-market, after hours or overnight: no LULD.
    Extended,
}

/// What the guard reads at the notice's time (`crate::market::Market::spike_facts`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// The lowest print of the last [`LOW_WINDOW_NS`], if any.
    pub low_60s: Option<f64>,
    /// The VWAP of the last [`VWAP_WINDOW_NS`], if any volume and the window is retained whole.
    pub vwap_5m: Option<f64>,
    /// The stock's float in shares, when the stock-context engine knows it.
    pub float: Option<f64>,
    /// The session of the notice's time; None (outside every session) counts as extended.
    pub regular: bool,
}

/// [`judge`]'s answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub spiking: bool,
    /// Which leg fired: `"low"`, `"vwap"`, both as `"low+vwap"`; None when not spiking.
    pub why: Option<&'static str>,
    /// Leg 1's threshold that applied, in percent.
    pub threshold_pct: f64,
    /// The price's percent above the minute's low, and its multiple of the 5-minute VWAP.
    pub above_low_pct: Option<f64>,
    pub vwap_multiple: Option<f64>,
}

/// Whether the guard judges a notice of `kind` (module docs): every kind but the trading-state
/// notices (exchange Halted / Resumed) and the Halt watcher's gauge.
pub fn applies(kind: NoticeKind) -> bool {
    !matches!(
        kind,
        NoticeKind::Halted | NoticeKind::Resumed | NoticeKind::Halt
    )
}

/// Leg 1's threshold for these facts (module docs, "Why these numbers").
pub fn threshold_pct(f: &Facts) -> f64 {
    let small_float = f
        .float
        .is_some_and(|x| x.is_finite() && x < SMALL_FLOAT_SHARES);
    if !f.regular || small_float {
        ABOVE_LOW_PCT_UNPROTECTED
    } else {
        ABOVE_LOW_PCT
    }
}

/// The rule (module docs) for a notice at `price`.
pub fn judge(price: f64, f: &Facts) -> Verdict {
    let threshold = threshold_pct(f);
    let ok = |x: Option<f64>| x.filter(|v| v.is_finite() && *v > 0.0);
    let priced = price.is_finite() && price > 0.0;
    let above_low = ok(f.low_60s)
        .filter(|_| priced)
        .map(|l| (price / l - 1.0) * 100.0);
    let multiple = ok(f.vwap_5m).filter(|_| priced).map(|v| price / v);
    // A hair of tolerance so a price exactly on the line counts as on it ("≥").
    const EPS: f64 = 1e-9;
    let by_low = above_low.is_some_and(|a| a + EPS >= threshold);
    let by_vwap = multiple.is_some_and(|m| m + EPS >= VWAP_MULTIPLE);
    let why = match (by_low, by_vwap) {
        (true, true) => Some("low+vwap"),
        (true, false) => Some("low"),
        (false, true) => Some("vwap"),
        (false, false) => None,
    };
    Verdict {
        spiking: why.is_some(),
        why,
        threshold_pct: threshold,
        above_low_pct: above_low,
        vwap_multiple: multiple,
    }
}

fn round(x: Option<f64>, places: i32) -> Value {
    let k = 10f64.powi(places);
    x.filter(|v| v.is_finite())
        .map_or(Value::Null, |v| json!((v * k).round() / k))
}

/// The ledger's `spike` field (both decision lines): the verdict, its inputs and whether the
/// notice was marked (`warned`), so the rule can be scored from the ledger alone.
pub fn ledger_value(v: &Verdict, f: &Facts, warn_on: bool) -> Value {
    json!({
        "spiking": v.spiking,
        "why": v.why,
        "warned": warn_on && v.spiking,
        "setting": if warn_on { "on" } else { "off" },
        "threshold_pct": v.threshold_pct,
        "above_low_pct": round(v.above_low_pct, 2),
        "vwap_multiple": round(v.vwap_multiple, 3),
        "low_60s": round(f.low_60s, 4),
        "vwap_5m": round(f.vwap_5m, 4),
        "float": round(f.float, 0),
        "session": if f.regular { "regular" } else { "extended" },
    })
}

/// A notice body with the [`LABEL`] as its last line: the phone push's text (the system
/// notification is all a locked phone shows) and the desk frame's.
pub fn label_body(body: &str) -> String {
    if body.is_empty() {
        LABEL.to_owned()
    } else {
        format!("{body}\n{LABEL}")
    }
}

/// A desktop and web frame for a spiking notice: `spike: true` and the [`LABEL`] as its body's
/// last line ([`label_body`]), so the system notification says it too. Any other frame is
/// returned unchanged.
pub fn label_frame(frame: String, v: &Verdict) -> String {
    if !v.spiking {
        return frame;
    }
    let Ok(mut f) = serde_json::from_str::<Value>(&frame) else {
        return frame;
    };
    f["spike"] = Value::from(true);
    let body = f["body"].as_str().unwrap_or_default().to_owned();
    f["body"] = Value::from(label_body(&body));
    f.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regular(low: Option<f64>, vwap: Option<f64>, float: Option<f64>) -> Facts {
        Facts {
            low_60s: low,
            vwap_5m: vwap,
            float,
            regular: true,
        }
    }

    #[test]
    fn pom_like_breakout_at_the_top_is_spiking() {
        // POM-like: the minute's low $3.21, the breakout at $25.00, pre-market, 199K float.
        let f = Facts {
            low_60s: Some(3.21),
            vwap_5m: Some(3.6),
            float: Some(199_000.0),
            regular: false,
        };
        let v = judge(25.0, &f);
        assert!(v.spiking);
        assert_eq!(v.why, Some("low+vwap"));
        assert_eq!(v.threshold_pct, ABOVE_LOW_PCT_UNPROTECTED);
    }

    #[test]
    fn pom_like_second_leg_is_spiking() {
        // After the collapse to ~$3.87, a second leg to ~$7: far above the minute's low.
        let f = Facts {
            low_60s: Some(4.6),
            vwap_5m: Some(5.2),
            float: Some(199_000.0),
            regular: false,
        };
        assert!(judge(6.95, &f).spiking);
    }

    #[test]
    fn ufg_like_bar_close_alerts_are_spiking_only_by_the_lower_threshold() {
        // UFG-like: $2.21 → $2.83 in the minute = +28 %: under 40 %, over 25 %.
        let pre = Facts {
            low_60s: Some(2.21),
            vwap_5m: Some(2.3),
            float: Some(538_000.0),
            regular: false,
        };
        let v = judge(2.83, &pre);
        assert!(v.spiking, "pre-market and a 538K float: 25 %");
        assert_eq!(v.why, Some("low"));
        // The same move in the regular session on a big float is under 40 %: not held.
        let big = regular(Some(2.21), Some(2.3), Some(20_000_000.0));
        assert!(!judge(2.83, &big).spiking);
        // In the regular session, the small float alone lowers it.
        assert!(judge(2.83, &regular(Some(2.21), Some(2.3), Some(538_000.0))).spiking);
    }

    #[test]
    fn ufg_like_reclaim_after_the_collapse_is_not_spiking() {
        // VWAP reclaim at $2.20 after the stock fell back from $3.00: below the 5-min VWAP.
        let f = Facts {
            low_60s: Some(2.05),
            vwap_5m: Some(2.45),
            float: Some(538_000.0),
            regular: false,
        };
        assert!(!judge(2.20, &f).spiking);
    }

    #[test]
    fn a_normal_breakout_is_not_spiking() {
        // A +12 % minute on a $4 stock, a 10M float, regular session.
        let f = regular(Some(4.0), Some(3.9), Some(10_000_000.0));
        let v = judge(4.48, &f);
        assert!(!v.spiking);
        assert_eq!(v.why, None);
        assert_eq!(v.threshold_pct, ABOVE_LOW_PCT);
        // And pre-market: +12 % is still well under 25 %.
        let pre = Facts {
            regular: false,
            ..f
        };
        assert!(!judge(4.48, &pre).spiking);
    }

    #[test]
    fn thresholds_are_inclusive() {
        let f = regular(Some(10.0), None, None);
        assert!(judge(14.0, &f).spiking, "exactly +40 %");
        assert!(!judge(13.99, &f).spiking);
        let g = regular(None, Some(5.0), None);
        assert_eq!(judge(10.0, &g).why, Some("vwap"), "exactly 2×");
        assert!(!judge(9.99, &g).spiking);
    }

    #[test]
    fn the_vwap_leg_catches_a_climb_no_single_minute_shows() {
        // +15 % in the last minute but double the 5-minute VWAP.
        let f = regular(Some(8.7), Some(5.0), Some(5_000_000.0));
        let v = judge(10.0, &f);
        assert_eq!(v.why, Some("vwap"));
    }

    #[test]
    fn no_tape_is_never_spiking() {
        assert!(!judge(25.0, &Facts::default()).spiking);
        assert!(!judge(25.0, &regular(Some(0.0), Some(f64::NAN), None)).spiking);
        assert!(!judge(f64::NAN, &regular(Some(3.0), Some(3.0), None)).spiking);
        assert!(!judge(0.0, &regular(Some(3.0), Some(3.0), None)).spiking);
    }

    #[test]
    fn unknown_float_uses_the_session_alone() {
        assert_eq!(threshold_pct(&regular(None, None, None)), ABOVE_LOW_PCT);
        assert_eq!(
            threshold_pct(&regular(None, None, Some(f64::NAN))),
            ABOVE_LOW_PCT
        );
        assert_eq!(
            threshold_pct(&regular(None, None, Some(999_999.0))),
            ABOVE_LOW_PCT_UNPROTECTED
        );
        assert_eq!(
            threshold_pct(&regular(None, None, Some(1_000_000.0))),
            ABOVE_LOW_PCT
        );
    }

    #[test]
    fn the_setting_is_on_unless_explicitly_false() {
        use crate::alerts::model::{Prefs, parse_prefs};
        assert!(
            Prefs::default().warn_spikes,
            "default on (owner, 2026-11-27 / 11-28)"
        );
        assert!(parse_prefs(None).warn_spikes);
        assert!(parse_prefs(Some(&json!({}))).warn_spikes, "older clients");
        assert!(parse_prefs(Some(&json!({"warnSpikes": "no"}))).warn_spikes);
        assert!(!parse_prefs(Some(&json!({"warnSpikes": false}))).warn_spikes);
        assert!(parse_prefs(Some(&json!({"warnSpikes": true}))).warn_spikes);
    }

    #[test]
    fn halts_are_never_judged() {
        assert!(!applies(NoticeKind::Halted));
        assert!(!applies(NoticeKind::Resumed));
        assert!(!applies(NoticeKind::Halt));
        for k in [
            NoticeKind::Breakout,
            NoticeKind::FollowUp,
            NoticeKind::Burst,
            NoticeKind::SignalsCrossing,
            NoticeKind::XFloat,
            NoticeKind::Pullback,
        ] {
            assert!(applies(k), "{k:?}");
        }
    }

    #[test]
    fn label_frame_adds_the_flag_and_the_line_only_when_spiking() {
        let frame = json!({"type": "runners.notice", "body": "+30% in 45 s"}).to_string();
        let yes = judge(25.0, &regular(Some(3.0), None, None));
        let out: Value = serde_json::from_str(&label_frame(frame.clone(), &yes)).unwrap();
        assert_eq!(out["spike"], true);
        assert_eq!(out["body"], format!("+30% in 45 s\n{LABEL}"));
        let no = judge(3.1, &regular(Some(3.0), None, None));
        assert_eq!(label_frame(frame.clone(), &no), frame);
        assert_eq!(label_body(""), LABEL);
        assert_eq!(label_body("$25.00"), format!("$25.00\n{LABEL}"));
    }

    #[test]
    fn ledger_value_records_the_inputs_and_the_setting() {
        let f = Facts {
            low_60s: Some(2.21),
            vwap_5m: Some(2.3),
            float: Some(538_000.0),
            regular: false,
        };
        let v = judge(2.83, &f);
        let on = ledger_value(&v, &f, true);
        assert_eq!(on["warned"], true);
        assert_eq!(on["why"], "low");
        assert_eq!(on["threshold_pct"], 25.0);
        assert_eq!(on["above_low_pct"], 28.05);
        assert_eq!(on["session"], "extended");
        let off = ledger_value(&v, &f, false);
        assert_eq!(off["warned"], false);
        assert_eq!(off["setting"], "off");
        assert_eq!(off["spiking"], true);
    }
}
