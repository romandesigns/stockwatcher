//! The outcome of a b-good-2 candidate, by trade prices, on b-good's own 15 s grid.
//!
//! The research label (good-v1) enters at the **ask** 30 s after the decision and asks for +10 %
//! before −5 % within 30 minutes. Live, the ask is not recorded for every candidate (the quote
//! recorder covers movers only, since 2026-12-11), so the loop and the panel use the closest rule
//! the server can apply to every candidate the same way, live and at night:
//!
//! - **entry** = the close (forward-filled) of the slot ending 30 s after the decision (the
//!   decision is a slot end + 2 s, so that is slot `s + 2`);
//! - **hit** when a later slot's high reaches entry × 1.10 before any slot's low reaches entry ×
//!   0.95, **miss** when the low comes first (both in one slot: miss, the conservative reading),
//!   **flat** when neither happens within 120 slots (30 minutes) or by the day's last slot;
//! - **no entry** when there is no price at the entry slot (not GOOD).
//!
//! No spread is paid here, so this rule is more lenient than good-v1; every model the loop
//! compares is measured with it, and the panel says which rule it shows.

use crate::bgood::logic::{Bar, NSLOT, SLOT_NS};

pub const UP: f32 = 1.10;
pub const DOWN: f32 = 0.95;
/// Slots after the entry slot the outcome looks at (30 minutes).
pub const HORIZON: i64 = 120;
/// Slots from the decision's slot to the entry slot.
pub const ENTRY_AFTER: i64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Hit,
    Miss,
    Flat,
    NoEntry,
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Open => "open",
            State::Hit => "hit",
            State::Miss => "miss",
            State::Flat => "flat",
            State::NoEntry => "na",
        }
    }
    pub fn parse(s: &str) -> State {
        match s {
            "open" => State::Open,
            "hit" => State::Hit,
            "miss" => State::Miss,
            "na" => State::NoEntry,
            _ => State::Flat,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    pub entry_slot: i64,
    pub end_slot: i64,
    pub ends_ns: i64,
    pub entry: f32,
    pub state: State,
    /// Return at the exit (±10 / −5 %) or at the last slot looked at; best and worst excursions.
    pub ret: f32,
    pub mfe: f32,
    pub mae: f32,
}

impl Outcome {
    /// A candidate decided at the end of slot `s` (day start `t0`).
    pub fn new(s: i64, t0: i64) -> Outcome {
        let entry_slot = s + ENTRY_AFTER;
        let end_slot = (entry_slot + HORIZON).min(NSLOT - 1);
        Outcome {
            entry_slot,
            end_slot,
            ends_ns: t0 + (end_slot + 1) * SLOT_NS,
            entry: f32::NAN,
            state: State::Open,
            ret: f32::NAN,
            mfe: f32::NAN,
            mae: f32::NAN,
        }
    }

    pub fn resolved(&self) -> bool {
        self.state != State::Open
    }

    /// Slot `s` was decided: its own bar (if the stock printed) and the forward-filled close
    /// `px` after it. Returns true when this step resolved the outcome.
    pub fn step(&mut self, s: i64, bar: Option<&Bar>, px: f32) -> bool {
        if self.resolved() || s < self.entry_slot {
            return false;
        }
        if s == self.entry_slot {
            if px.is_finite() && px > 0.0 {
                self.entry = px;
                self.ret = 0.0;
                self.mfe = 0.0;
                self.mae = 0.0;
                if s >= self.end_slot {
                    self.state = State::Flat;
                    return true;
                }
            } else {
                self.state = State::NoEntry;
                return true;
            }
            return false;
        }
        if let Some(b) = bar
            && b.h_u > 0
        {
            let (hi, lo) = (b.h_u as f32 / 1e6, b.l_u as f32 / 1e6);
            self.mfe = self.mfe.max(hi / self.entry - 1.0);
            self.mae = self.mae.min(lo / self.entry - 1.0);
            if lo <= self.entry * DOWN {
                self.state = State::Miss;
                self.ret = DOWN - 1.0;
                return true;
            }
            if hi >= self.entry * UP {
                self.state = State::Hit;
                self.ret = UP - 1.0;
                return true;
            }
        }
        if px.is_finite() {
            self.ret = px / self.entry - 1.0;
        }
        if s >= self.end_slot {
            self.state = State::Flat;
            return true;
        }
        false
    }

    /// The day ended with the outcome still open (a short session).
    pub fn close_out(&mut self) {
        if !self.resolved() {
            self.state = if self.entry.is_finite() {
                State::Flat
            } else {
                State::NoEntry
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(h: f64, l: f64) -> Bar {
        Bar {
            c_u: (h * 1e6) as i64,
            h_u: (h * 1e6) as i64,
            l_u: (l * 1e6) as i64,
            vol: 1.0,
            dollars: 1.0,
            n: 1.0,
        }
    }

    #[test]
    fn hit_miss_flat_and_no_entry() {
        let mut o = Outcome::new(100, 0);
        assert!(!o.step(101, None, 1.0));
        assert!(!o.step(102, None, 1.0));
        assert_eq!(o.entry, 1.0);
        assert!(!o.step(103, Some(&bar(1.05, 0.99)), 1.04));
        assert!(o.step(104, Some(&bar(1.11, 1.0)), 1.1));
        assert_eq!(o.state, State::Hit);

        let mut o = Outcome::new(100, 0);
        o.step(102, None, 2.0);
        assert!(o.step(103, Some(&bar(2.3, 1.8)), 2.0));
        assert_eq!(o.state, State::Miss, "both in one slot: miss");

        let mut o = Outcome::new(100, 0);
        o.step(102, None, 2.0);
        for s in 103..=222 {
            if o.step(s, None, 2.02) {
                break;
            }
        }
        assert_eq!(o.state, State::Flat);
        assert!((o.ret - 0.01).abs() < 1e-6);

        let mut o = Outcome::new(100, 0);
        assert!(o.step(102, None, f32::NAN));
        assert_eq!(o.state, State::NoEntry);
    }
}
