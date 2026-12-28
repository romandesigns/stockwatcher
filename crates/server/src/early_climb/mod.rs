//! ec-1 "early climb" (owner, 2026-12-27: catch bullish momentum earlier, in live and replay): a
//! stock 5-20 % above its 60-minute low, at a new 5-minute high on real volume, that a frozen
//! model ranks among the few likely to keep going. It only ADDS notices
//! ([`NoticeKind::EarlyClimb`], data kind `v2.early`); no other detector reads them.
//!
//! # Why it exists
//!
//! Counted over the FULL tape of 21 sessions (2026-11-25..12-24), the phone's rules caught 55.7 %
//! of the 2,890 tradable +20 % runs before they were up 20 %, 17.4 % while still under +12 %. The
//! gaps were the open (51 %) and climbs of 30 minutes and more (48 %), although the median run
//! takes 21 minutes from +5 % to +20 %: the rules waited, the server was not slow. (An earlier
//! "1 of 486 missed" counted only stocks that had alerted, so it could not see a miss.)
//!
//! With ec-1, fitted on 2021-10..2022-12, selected on 2023 and never shown those sessions: 62.1 %
//! and 20.4 %, for about 44 more notices a day. What it newly catches had a median 16 % left to its
//! top; rules as simple as "biggest 60-minute gain" caught more runs before +20 % but with 7 % left.
//! **It is an earlier look, not a trade**: 16.8 % of its notices reach +10 % before -5 %, like the
//! other alerts, and buying each one loses about 2.4 % after slippage. Method, controls and
//! numbers: `docs/research/early-climb.md`.
//!
//! # Both markets
//!
//! The rule is [`logic`], which the offline evaluation compiles too. The replay market runs it on
//! the replay clock; its notices are practice frames (`Market::offer_practice`) and can reach no
//! phone. A seek rebuilds the day without ticking, so the first tick after it decides many old
//! bars: a fire older than [`STALE_S`] only starts its stock's hour, it is not news.
//!
//! # wk-1 "waking up" (owner, 2026-12-28)
//!
//! The second rule here, [`waking`]: flat for a long stretch, then a gradual climb with volume
//! building under it ([`NoticeKind::Waking`], `v2.wake`). It shares this detector's day, facts and
//! quiet hour, nothing else. Over the same 21 sessions, 62 % of the 1,064 such climbs never rang at
//! all; caught before +10 %: 26 % without it, 53 % with it, for about 52 more notices a day. It is
//! an earlier look too: 9 % reach +10 % before -5 %. `docs/research/waking-up.md`.
//!
//! Its sudden twin fb-1 "burst from flat" ([`NoticeKind::FlatBurst`], `v2.flatburst`): very flat,
//! then green candles that continue on growing volume. 249 such bursts in those sessions: 59 %
//! rang by +10 % without it (19 % never), 77 % with it, for about 28 more notices a day.
//! Both demand volume that rises steadily with the candles (owner: no confirmation, no alert).
//!
//! fl-1 "flag break" ([`NoticeKind::Flag`], `v2.flag`; owner the same day: flags, confirmed by
//! volume) reads the same minutes too: about 15 notices a day. A flag follows a climb that mostly
//! rang already, so [`Quiet`] neither holds it nor counts it. No edge either: 25 % reach +10 %
//! before -5 %.
//!
//! eb-1 "early burst, thin volume" ([`NoticeKind::ThinBurst`], `v2.thinburst`; owner the same day,
//! after JEM rang 41 s into its leg): fb-1's shape at its first three green minutes, on $2k-$30k.
//! About 6 notices a day in those sessions; 25 % reach +10 % before -5 % and 68 % touch -5 %. A
//! heads-up on a stock too thin to trade well, never a signal: [`Quiet`] holds it on a stock that
//! rang, but it is no ring itself, so every later alert goes out as if it had not.
//!
//! A live day not watched from 04:00 ET (a restart) sends nothing, like the other v2 detectors:
//! the row holds the day's high, low and volume, which a restart loses.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use market_events::session::{SessionKind, sessions_for, trading_date};
use market_events::{Trade, UnixNanos};

use crate::bgood::XgbModel;
use crate::n1_live::{FactsTable, SecType};
use crate::quotes::Counted;
use crate::rocket::{Notice, NoticeDetail, NoticeKind};

pub mod logic;
#[cfg(test)]
mod tests;
pub mod waking;

pub const ID: &str = "ec-1";
/// The model's sha256, first 12 hex digits (checked against the embedded file in `tests.rs`).
pub const VERSION: &str = "ed5c607ad2ae";
/// The "waking up" rule and its version (fixed rules: a change of any number is a new one).
pub const WAKE_ID: &str = "wk-1";
pub const WAKE_VERSION: &str = "2026-12-28";
/// The "burst from flat" rule and its version, the same way.
pub const BURST_ID: &str = "fb-1";
pub const BURST_VERSION: &str = "2026-12-28";
/// The "flag break" rule and its version, the same way.
pub const FLAG_ID: &str = "fl-1";
pub const FLAG_VERSION: &str = "2026-12-28";
/// The "early burst, thin volume" rule and its version, the same way.
pub const THIN_ID: &str = "eb-1";
pub const THIN_VERSION: &str = "2026-12-28";
const SEC: i64 = 1_000_000_000;
/// A bar is decided this long after it ends, seconds (its last prints are still arriving).
const SETTLE_S: i64 = 1;
/// A fire decided later than this after its bar is not sent, seconds.
const STALE_S: i64 = 180;
/// Grace after 04:00 ET for a day to count as watched whole, seconds.
const START_GRACE_S: i64 = 60;
/// A stock is not followed until it prints at or under this (candidates are at most $25): the
/// dear, busy names would hold most of the memory for nothing.
const MAX_FOLLOW: f64 = 60.0;
/// How long decisions wait for the day's table. It takes 6-13 s to read. A replay's seek hands the
/// new board a whole day of bars at once: scored without the previous close and the usual volume,
/// they fired at the wrong moments and spent their stocks' hour (seen on the replay, 2026-12-27).
const FACTS_WAIT: Duration = Duration::from_secs(30);
const MAX_NOTICES: usize = 256;
/// A stock that rang in the last hour gets no ec-1 notice: it is already on the trader's screen.
pub const QUIET_NS: i64 = 3600 * SEC;

pub fn model() -> &'static XgbModel {
    static M: OnceLock<XgbModel> = OnceLock::new();
    M.get_or_init(|| XgbModel::parse(include_str!("ec-1.xgb.txt")).expect("ec-1.xgb.txt"))
}

/// What the notice says ([`NoticeDetail::EarlyClimb`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EarlyClimbNotice {
    /// Above the 60-minute low (0.11 = +11 %), and minutes since it.
    pub gain: f64,
    pub minutes: f64,
    pub dollars5: f64,
    pub prob: f32,
    pub emitted_ns: i64,
}

/// What a "waking up", "burst from flat" or "early burst" notice says ([`NoticeDetail::Waking`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WakingNotice {
    /// Above the flat range's top (0.06 = +6 %), and over how many minutes.
    pub rise: f64,
    pub minutes: usize,
    /// Dollars a minute in the climb over the flat stretch's.
    pub volume: f64,
    pub dollars: f64,
    pub emitted_ns: i64,
}

/// What a "flag break" notice says ([`NoticeDetail::Flag`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FlagNotice {
    /// The pole's climb (0.22 = +22 %), the flag's minutes and the share of the pole it gave back.
    pub pole: f64,
    pub minutes: usize,
    pub dip: f64,
    /// The breaking minute's dollars over the flag's average minute.
    pub volume: f64,
    pub emitted_ns: i64,
}

#[derive(Default)]
struct Entry {
    sym: logic::Sym,
    queued: bool,
    wake: waking::Sym,
    wake_queued: bool,
}

#[derive(Default)]
pub struct EarlyClimb {
    day: Option<(NaiveDate, i64)>,
    started_s: Option<i64>,
    facts: Option<Arc<FactsTable>>,
    facts_asked: Option<NaiveDate>,
    facts_wanted: Option<NaiveDate>,
    /// When the table was asked for (wall clock): bars wait for it, at most [`FACTS_WAIT`].
    asked_at: Option<Instant>,
    syms: HashMap<Arc<str>, Entry>,
    /// Stocks with a bar not decided yet.
    queue: Vec<Arc<str>>,
    /// Stocks with a minute wk-1 has not decided yet, and the last minute it ran for.
    wake_queue: Vec<Arc<str>>,
    wake_minute: i64,
    notices: Vec<Notice>,
    fires: u32,
}

impl EarlyClimb {
    pub fn new() -> Self {
        // Parsed here, not at the first candidate under the core lock.
        model();
        Self::default()
    }

    /// Whether the day was watched from its 04:00 ET.
    pub fn complete(&self) -> bool {
        matches!((self.day, self.started_s), (Some((_, t4)), Some(s)) if s <= t4 + START_GRACE_S)
    }

    fn roll(&mut self, date: NaiveDate) -> Option<i64> {
        match self.day {
            Some((d, t4)) if d == date => return Some(t4),
            Some((d, _)) if d > date => return None,
            _ => {}
        }
        let t4 = sessions_for(date)
            .iter()
            .find(|(id, _, _)| id.kind == SessionKind::Pre)?
            .1
            .0
            / SEC;
        if let Some((d, _)) = self.day {
            tracing::info!(day = %d, fires = self.fires, stocks = self.syms.len(), whole_day = self.complete(), "ec-1: day summary");
        }
        self.day = Some((date, t4));
        self.syms.clear();
        self.queue.clear();
        self.wake_queue.clear();
        self.wake_minute = 0;
        self.fires = 0;
        self.facts = self.facts.take().filter(|f| f.date == Some(date));
        Some(t4)
    }

    /// One print with the chart engine's verdict. O(1).
    pub fn apply_trade(&mut self, t: &Trade, counted: Counted) {
        let ns = t.event_ts.0;
        self.started_s.get_or_insert(ns / SEC);
        let Some(s) = t.session else { return };
        if s.kind == SessionKind::Overnight || !(counted.ohlc || counted.volume) {
            return;
        }
        let Some(t4) = self.roll(s.date) else { return };
        if !(t4..t4 + logic::DAY_LEN).contains(&(ns / SEC)) {
            return;
        }
        if self
            .facts
            .as_ref()
            .is_some_and(|f| f.sec_type(&t.symbol) == SecType::Excluded)
        {
            return;
        }
        let key: Arc<str> = match self.syms.get_key_value(t.symbol.as_str()) {
            Some((k, _)) => k.clone(),
            None if t.price.to_f64() > MAX_FOLLOW => return,
            None => Arc::from(t.symbol.as_str()),
        };
        let e = self.syms.entry(key.clone()).or_default();
        e.sym.apply(
            ns,
            t.price.to_f64(),
            t.size as f64,
            counted.ohlc,
            counted.volume,
        );
        e.wake.apply(
            ns / SEC - t4,
            ns,
            t.price.to_f64(),
            t.size as f64,
            counted.ohlc,
            counted.volume,
        );
        if !e.wake_queued && e.wake.pending() {
            e.wake_queued = true;
            self.wake_queue.push(key.clone());
        }
        if !e.queued && e.sym.pending() {
            e.queued = true;
            self.queue.push(key);
        }
    }

    /// The clock reached `now` (epoch ns): every bar over for [`SETTLE_S`] is decided.
    pub fn tick(&mut self, now: i64) {
        self.started_s.get_or_insert(now / SEC);
        let date = trading_date(UnixNanos(now));
        let Some(t4) = self.roll(date) else { return };
        if self.facts.is_none() && self.facts_asked != Some(date) {
            (self.facts_asked, self.facts_wanted) = (Some(date), Some(date));
            self.asked_at = Some(Instant::now());
        }
        if self.facts.is_none() && self.asked_at.is_some_and(|t| t.elapsed() < FACTS_WAIT) {
            return;
        }
        let complete = self.complete();
        let now_s = now / SEC;
        let mut keep = Vec::with_capacity(self.queue.len());
        for key in std::mem::take(&mut self.queue) {
            let Some(e) = self.syms.get_mut(&key) else {
                continue;
            };
            let table = self.facts.as_deref();
            // The table can arrive after the stock's first prints.
            if table.is_some_and(|f| f.sec_type(&key) == SecType::Excluded) {
                self.syms.remove(&key);
                continue;
            }
            let facts = table
                .and_then(|f| f.facts.get(&*key))
                .map(|f| logic::Facts {
                    c1: f.c1.unwrap_or(0.0),
                    adv: f.adv20.unwrap_or(0.0),
                });
            let (notices, fires) = (&mut self.notices, &mut self.fires);
            e.sym.decide(now_s - SETTLE_S, t4, facts, |s, c| {
                let m = model().margin(&c.x);
                if !model().passes(m)
                    || s.last_fire.is_some_and(|l| c.end - l < logic::REFRACTORY)
                {
                    return;
                }
                s.last_fire = Some(c.end);
                *fires += 1;
                let sent = complete && now_s - c.end <= STALE_S && notices.len() < MAX_NOTICES;
                tracing::info!(symbol = %key, t = c.end, price = c.price, gain = c.gain, margin = m, sent, "ec-1: fire");
                if !sent {
                    return;
                }
                notices.push(Notice {
                    spread_bp: None,
                    no_quote: false,
                    kind: NoticeKind::EarlyClimb,
                    alert_id: format!("{date}-{key}-ec-{}", c.end),
                    symbol: key.to_string(),
                    at_ns: c.end * SEC,
                    price: c.price,
                    from_flag_pct: None,
                    reasons: Vec::new(),
                    since_start_min: None,
                    exec_ns: None,
                    detail: Some(NoticeDetail::EarlyClimb(EarlyClimbNotice {
                        gain: c.gain,
                        minutes: c.minutes,
                        dollars5: c.dollars5,
                        prob: XgbModel::prob(m),
                        emitted_ns: now,
                    })),
                });
            });
            e.queued = e.sym.pending();
            if e.queued {
                keep.push(key);
            }
        }
        self.queue = keep;
        self.wake(now, date, t4, complete);
    }

    /// wk-1, fb-1, fl-1 and eb-1, once a minute: every minute that is over is decided ([`waking`]).
    fn wake(&mut self, now: i64, date: NaiveDate, t4: i64, complete: bool) {
        let s = now / SEC - SETTLE_S - t4;
        if s.div_euclid(60) == self.wake_minute {
            return;
        }
        self.wake_minute = s.div_euclid(60);
        let mut keep = Vec::new();
        for key in std::mem::take(&mut self.wake_queue) {
            // Removed when the table said it is not a stock.
            let Some(e) = self.syms.get_mut(&key) else {
                continue;
            };
            let notices = &mut self.notices;
            e.wake.decide(s, |w| {
                let (id, tag, kind) = match w.rule {
                    waking::Rule::Wake => (WAKE_ID, "wk", NoticeKind::Waking),
                    waking::Rule::Burst => (BURST_ID, "fb", NoticeKind::FlatBurst),
                    waking::Rule::Flag => (FLAG_ID, "fl", NoticeKind::Flag),
                    waking::Rule::Thin => (THIN_ID, "eb", NoticeKind::ThinBurst),
                };
                let end = t4 + w.end * 60;
                let sent = complete && now / SEC - end <= STALE_S && notices.len() < MAX_NOTICES;
                tracing::info!(symbol = %key, t = end, price = w.price, rise = w.rise, minutes = w.minutes, volume = w.volume, sent, "{id}: fire");
                if !sent {
                    return;
                }
                notices.push(Notice {
                    spread_bp: None,
                    no_quote: false,
                    kind,
                    alert_id: format!("{date}-{key}-{tag}-{end}"),
                    symbol: key.to_string(),
                    at_ns: end * SEC,
                    price: w.price,
                    from_flag_pct: None,
                    reasons: Vec::new(),
                    since_start_min: None,
                    exec_ns: None,
                    detail: Some(if kind == NoticeKind::Flag {
                        NoticeDetail::Flag(FlagNotice {
                            pole: w.rise,
                            minutes: w.minutes,
                            dip: w.dip,
                            volume: w.volume,
                            emitted_ns: now,
                        })
                    } else {
                        NoticeDetail::Waking(WakingNotice {
                            rise: w.rise,
                            minutes: w.minutes,
                            volume: w.volume,
                            dollars: w.dollars,
                            emitted_ns: now,
                        })
                    }),
                });
            });
            e.wake_queued = e.wake.pending();
            if e.wake_queued {
                keep.push(key);
            }
        }
        self.wake_queue = keep;
    }

    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    pub fn take_facts_request(&mut self) -> Option<NaiveDate> {
        self.facts_wanted.take()
    }

    pub fn set_facts(&mut self, table: Arc<FactsTable>) {
        if self.day.is_none_or(|(d, _)| table.date == Some(d)) {
            self.facts = Some(table);
        }
    }
}

/// When each stock last rang, so that ec-1 stays silent on a stock that rang within [`QUIET_NS`].
///
/// ec-1's notices travel apart from the others ([`Quiet::take`] first, [`Quiet::admit`] once the
/// others are complete): l-stack-1, b-good and Opportunities were trained or measured on a stream
/// without them. Two kinds never count as a ring: a Signals crossing (`crate::mp5_gate` holds
/// most of them after this point, and a held one must not silence an earlier look) and an
/// exchange halt's status notices (the measurement did not count them either).
#[derive(Debug, Default)]
pub struct Quiet {
    rang: HashMap<String, i64>,
    /// When ec-1, wk-1 or fb-1 last went out: only wk-1 and fb-1 ask (ec-1 was measured alone).
    early: HashMap<String, i64>,
}

impl Quiet {
    /// Moves ec-1's, wk-1's, fb-1's, fl-1's and eb-1's notices out of `notices`, the rest kept in order.
    pub fn take(notices: &mut Vec<Notice>) -> Vec<Notice> {
        notices
            .extract_if(.., |n| {
                matches!(
                    n.kind,
                    NoticeKind::EarlyClimb
                        | NoticeKind::Waking
                        | NoticeKind::FlatBurst
                        | NoticeKind::Flag
                        | NoticeKind::ThinBurst
                )
            })
            .collect()
    }

    /// Records the `others` that ring, then returns the `early` ones that may go out.
    pub fn admit(
        &mut self,
        others: &[Notice],
        early: Vec<Notice>,
        rings: impl Fn(&Notice) -> bool,
    ) -> Vec<Notice> {
        if self.rang.len() > 20_000 {
            self.rang.clear();
        }
        if self.early.len() > 20_000 {
            self.early.clear();
        }
        for n in others {
            let status = matches!(
                n.kind,
                NoticeKind::SignalsCrossing | NoticeKind::Halted | NoticeKind::Resumed
            );
            if !status && rings(n) {
                self.rang.insert(n.symbol.clone(), n.at_ns);
            }
        }
        early
            .into_iter()
            .filter(|n| {
                // A replay sought backwards leaves later times behind: not "the last hour".
                let recent = |m: &HashMap<String, i64>| {
                    m.get(&n.symbol)
                        .is_some_and(|&t| (0..=QUIET_NS).contains(&(n.at_ns - t)))
                };
                // A flag is news about a climb already on screen: never held, never a ring.
                if n.kind == NoticeKind::Flag {
                    return true;
                }
                let wake = n.kind != NoticeKind::EarlyClimb;
                if recent(&self.rang) || wake && recent(&self.early) {
                    return false;
                }
                // An early burst comes before the money: the alert that follows it must still ring.
                if n.kind != NoticeKind::ThinBurst {
                    self.early.insert(n.symbol.clone(), n.at_ns);
                }
                true
            })
            .collect()
    }
}
