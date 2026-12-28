//! l-stack-1, a learned stacker over the alert stack's own notices (contest round 2, D3, Train
//! only; `C:/wavystack/outputs/stockwatcher-contest/round2/D3/`).
//!
//! # What it does
//!
//! The market already computes many notices that no default switch sends: Signals triggers ("at
//! trigger", the step before a crossing), Halt watcher gauges, Runners breakouts and the cut
//! "Run +20%" rows. Two frozen XGBoost models read the stream of every notice offered so far today
//! and pick a few of those unsent ones; each pick is re-offered as a new notice
//! ([`NoticeKind::LStack`], data kind `model.pick`, detector `l-stack-1`) at the source notice's own
//! instant and price:
//!
//! - **lane B (recall)**: a stock with no default-sent alert yet today, scored by model B;
//! - **lane A (precision)**: any other candidate (or one lane B declined), scored by model A.
//!
//! Both were trained on v1 HIT (+10 % before −5 % within 30 min of the entry) of the candidate
//! notices on development Train days disjoint from the referee's judge list.
//!
//! # Inputs: only the offered notices, so parity is exact by construction
//!
//! Every feature is a function of the notices [`crate::market::Market`] offers to the alerts task
//! ([`LStack::observe`] is called from `Market::offer_notices`, in offer order): kind, price,
//! `from_flag_pct`, the Signals sequence number in the alert id, the instant, and per stock and
//! market-wide counts, gaps and price ratios over the notices before it. No bar, quote or archive
//! file is read. The research computed the same rows from the referee's recorded `notices.jsonl`
//! (`round2/D3/feat.py`); `tests.rs` replays a recorded day through this module and demands the
//! same float32 rows, margins and picks.
//!
//! Signals **crossings** are left out of the state entirely: the referee's recorder parks them for
//! rw-mp5-1's 5 s dedup and writes them when released, so its file order is not their offer
//! order, and leaving them out keeps the research's rows and these identical. Exchange
//! halted/resumed notices and this detector's own picks are left out too.
//!
//! "Sent" in the state is the fresh-install delivery verdict the referee records
//! (`DeskKinds::default().wants` and not held by the default detector switches), computed by the
//! caller. Live, b-good-2's model picks count as sent alerts too (they are silent on Train in the
//! referee, so the models never saw one); that is the feature's meaning, "the stack has alerted".
//!
//! # The pick rule (online, per ET day)
//!
//! A candidate is an unsent Signals trigger, Halt watcher gauge, breakout or Run notice priced
//! $0.10–$25. At most [`PER_SYM`] pick a stock a day, [`GAP_NS`] apart; lane B at most
//! [`CAP_B`] a day, lane A at most [`CAP_A`]. A score is compared in float32 margin space with the
//! model's `theta_margin` ([`crate::bgood::XgbModel`], the same native evaluator as b-good).

#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

use crate::bgood::XgbModel;
use crate::rocket::{Notice, NoticeDetail, NoticeKind};

/// Detector id, as the switches and the ledger name it.
pub const ID: &str = "l-stack-1";
pub const PER_SYM: u32 = 1;
pub const GAP_NS: i64 = 600 * SEC;
pub const CAP_A: u32 = 20;
pub const CAP_B: u32 = 15;
const SEC: i64 = 1_000_000_000;
const W5: i64 = 300 * SEC;
const W30: i64 = 1800 * SEC;

/// The kinds counted per stock, in feature order (`feat.py` GROUPS).
const GROUPS: [NoticeKind; 10] = [
    NoticeKind::SignalsTrigger,
    NoticeKind::Halt,
    NoticeKind::Breakout,
    NoticeKind::Run,
    NoticeKind::Fast,
    NoticeKind::Running,
    NoticeKind::FollowUp,
    NoticeKind::Pullback,
    NoticeKind::N1,
    NoticeKind::F1u,
];

/// Feature names, in the models' column order (`feat.py` NAMES).
pub const NAMES: [&str; NF] = [
    "ckind",
    "lpx",
    "tod_min",
    "from_flag",
    "seq",
    "n_all",
    "n_sent",
    "n_signals_trigger",
    "n_halt",
    "n_breakout",
    "n_run",
    "n_fast",
    "n_running",
    "n_followup",
    "n_pullback",
    "n_n1",
    "n_f1u",
    "s_last",
    "s_last_sent",
    "s_first",
    "r_first",
    "r_max",
    "r_min",
    "r_last",
    "sent30",
    "n5",
    "n30",
    "g_n5",
    "g_sent5",
];
/// The number of features.
pub const NF: usize = 29;

static MA: OnceLock<XgbModel> = OnceLock::new();
static MB: OnceLock<XgbModel> = OnceLock::new();

/// Lane A's frozen booster (embedded `l-stack-a.xgb.txt`).
pub fn model_a() -> &'static XgbModel {
    MA.get_or_init(|| {
        XgbModel::parse(include_str!("l-stack-a.xgb.txt")).expect("l-stack-a.xgb.txt")
    })
}

/// Lane B's frozen booster (embedded `l-stack-b.xgb.txt`).
pub fn model_b() -> &'static XgbModel {
    MB.get_or_init(|| {
        XgbModel::parse(include_str!("l-stack-b.xgb.txt")).expect("l-stack-b.xgb.txt")
    })
}

/// The version every pick and the detector switch carry: lane A's model sha256, first 12 hex
/// digits (`tests.rs` checks it against the embedded model).
pub const VERSION: &str = "7e5e53ac540e";

/// What the odds rest on: the 384 live picks of 2026-12-07..12-24 (18 sessions) by the panel's own
/// outcome rule (`crate::ai::outcome`), 26.6 % of which came true (90 % range 22-30 %).
pub const ODDS_PICKS: usize = 384;
pub const ODDS_RATE: f32 = 0.266;

/// The odds the AI panel shows for a pick: its margin on the scale of what really happened. The raw
/// score said 31 % on average, and picks scored 0.42 did little better than picks scored 0.22, so
/// the fitted line is nearly flat (slope 0.26, 90 % range -0.16 to 0.64). The pick rule and the
/// ledger keep the raw score.
pub fn odds(margin: f32) -> f32 {
    XgbModel::prob(-0.807 + 0.264 * margin)
}

/// Reason groups over [`NAMES`]' columns ([`crate::ai::panel::attribution`]); the ids are the
/// panel's icons.
const REASONS: [(&str, &str, &[usize]); 5] = [
    ("highs", "The signal it came from", &[0, 4]),
    (
        "momentum",
        "Its move since the first alert",
        &[3, 19, 20, 21, 22, 23],
    ),
    (
        "history",
        "Its alerts so far today",
        &[
            5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 24, 25, 26,
        ],
    ),
    ("volume", "How busy the market is", &[27, 28]),
    ("time", "Price and time of day", &[1, 2]),
];

pub fn version() -> String {
    VERSION.to_owned()
}

/// A pick's facts ([`NoticeDetail::LStack`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LStackNotice {
    /// 'A' (precision) or 'B' (recall).
    pub lane: char,
    pub margin: f32,
    pub prob: f32,
    /// The day's picks so far, both lanes, this one included.
    pub nth: u32,
    /// The notice it was picked from.
    pub source: NoticeKind,
    /// Why, by the model's own attribution (the AI panel).
    pub reasons: Vec<crate::ai::panel::Reason>,
    pub version: String,
}

fn cand_code(k: NoticeKind) -> Option<f64> {
    match k {
        NoticeKind::SignalsTrigger => Some(0.0),
        NoticeKind::Halt => Some(1.0),
        NoticeKind::Breakout => Some(2.0),
        NoticeKind::Run => Some(3.0),
        _ => None,
    }
}

fn ignored(k: NoticeKind) -> bool {
    matches!(
        k,
        NoticeKind::Halted | NoticeKind::Resumed | NoticeKind::SignalsCrossing | NoticeKind::LStack
    )
}

/// US Eastern UTC offset in hours for a UTC calendar day (`feat.py _et_offset_h`): EDT from the
/// second Sunday of March to the first Sunday of November.
fn et_offset_h(days_since_epoch: i64) -> i64 {
    use chrono::{Datelike, NaiveDate};
    let d = NaiveDate::from_num_days_from_ce_opt((days_since_epoch + 719_163) as i32)
        .unwrap_or_default();
    let y = d.year();
    let sunday_on_or_after = |m: u32, day: u32| {
        let s = NaiveDate::from_ymd_opt(y, m, day).unwrap_or_default();
        let w = s.weekday().num_days_from_monday() as i64; // Monday 0 .. Sunday 6
        s + chrono::Duration::days((6 - w).rem_euclid(7))
    };
    if sunday_on_or_after(3, 8) <= d && d < sunday_on_or_after(11, 1) {
        -4
    } else {
        -5
    }
}

/// (minutes since 04:00 ET, ET day number) of an instant, with `feat.py`'s float arithmetic.
fn tod_and_day(ns: i64) -> (f64, i64) {
    let off = et_offset_h(ns.div_euclid(SEC).div_euclid(86_400));
    let sec = ns as f64 / 1e9 + (off * 3600) as f64;
    (
        ((sec % 86_400.0) - 4.0 * 3600.0) / 60.0,
        (sec / 86_400.0).floor() as i64,
    )
}

#[derive(Debug)]
struct Sym {
    n: u32,
    ns: u32,
    g: [u32; GROUPS.len()],
    last: i64,
    last_sent: Option<i64>,
    first: i64,
    fpx: f64,
    mx: f64,
    mn: f64,
    lpx: f64,
    q: VecDeque<i64>,
    picks: u32,
    last_pick: Option<i64>,
}

/// The day's state ([`LStack::observe`]).
#[derive(Debug, Default)]
pub struct LStack {
    day: Option<i64>,
    sym: HashMap<String, Sym>,
    g: VecDeque<(i64, bool)>,
    gsent: i64,
    na: u32,
    nb: u32,
}

impl LStack {
    pub fn new() -> Self {
        LStack::default()
    }

    /// The feature row of `n` from the state before it, or `None` when `n` is not a candidate.
    /// Expires the market-wide window first, as `feat.py` does for every notice.
    fn row(&mut self, n: &Notice, sent: bool, tod: f64) -> Option<[f32; NF]> {
        let t = n.at_ns;
        while self.g.front().is_some_and(|(x, _)| *x < t - W5) {
            let (_, s) = self.g.pop_front().expect("front");
            self.gsent -= s as i64;
        }
        let code = cand_code(n.kind)?;
        let px = n.price;
        if sent || !(0.10..=25.0).contains(&px) {
            return None;
        }
        let nan = f64::NAN;
        let seq = n
            .alert_id
            .strip_prefix("live:")
            .and_then(|_| n.alert_id.rsplit(':').next())
            .and_then(|s| s.parse::<i64>().ok())
            .map_or(nan, |v| v as f64);
        let mut r = [f32::NAN; NF];
        let mut v: Vec<f64> = vec![code, px.ln(), tod, n.from_flag_pct.unwrap_or(nan), seq];
        match self.sym.get(&n.symbol) {
            None => {
                v.extend([0.0, 0.0]);
                v.extend([0.0; GROUPS.len()]);
                v.extend([nan; 7]);
                v.extend([0.0, 0.0, 0.0]);
            }
            Some(s) => {
                v.extend([s.n as f64, s.ns as f64]);
                v.extend(s.g.iter().map(|&c| c as f64));
                v.extend([
                    (t - s.last) as f64 / 1e9,
                    s.last_sent.map_or(nan, |l| (t - l) as f64 / 1e9),
                    (t - s.first) as f64 / 1e9,
                    px / s.fpx - 1.0,
                    px / s.mx - 1.0,
                    px / s.mn - 1.0,
                    px / s.lpx - 1.0,
                    s.last_sent.is_some_and(|l| t - l <= W30) as i64 as f64,
                ]);
                v.extend([
                    s.q.iter().filter(|&&x| x >= t - W5).count() as f64,
                    s.q.iter().filter(|&&x| x >= t - W30).count() as f64,
                ]);
            }
        }
        v.extend([self.g.len() as f64, self.gsent as f64]);
        debug_assert_eq!(v.len(), NF);
        for (o, x) in r.iter_mut().zip(v) {
            *o = x as f32;
        }
        Some(r)
    }

    fn update(&mut self, n: &Notice, sent: bool) {
        let t = n.at_ns;
        let px = n.price;
        let s = self.sym.entry(n.symbol.clone()).or_insert_with(|| Sym {
            n: 0,
            ns: 0,
            g: [0; GROUPS.len()],
            last: t,
            last_sent: None,
            first: t,
            fpx: px,
            mx: px,
            mn: px,
            lpx: px,
            q: VecDeque::new(),
            picks: 0,
            last_pick: None,
        });
        s.n += 1;
        s.ns += sent as u32;
        if let Some(i) = GROUPS.iter().position(|&k| k == n.kind) {
            s.g[i] += 1;
        }
        s.last = t;
        if sent {
            s.last_sent = Some(t);
        }
        s.mx = s.mx.max(px);
        s.mn = s.mn.min(px);
        s.lpx = px;
        s.q.push_back(t);
        while s.q.front().is_some_and(|&x| x < t - W30) {
            s.q.pop_front();
        }
        self.g.push_back((t, sent));
        self.gsent += sent as i64;
    }

    /// One offered notice, in offer order, with its fresh-install delivery verdict `sent`.
    /// Returns the feature row when `n` was a candidate (tests), and the pick, if any.
    pub fn observe_row(&mut self, n: &Notice, sent: bool) -> (Option<[f32; NF]>, Option<Notice>) {
        if ignored(n.kind) {
            return (None, None);
        }
        let (tod, day) = tod_and_day(n.at_ns);
        if self.day != Some(day) {
            *self = LStack {
                day: Some(day),
                ..LStack::default()
            };
        }
        let row = self.row(n, sent, tod);
        let mut pick = None;
        if let Some(x) = &row {
            pick = self.decide(n, x);
        }
        self.update(n, sent);
        (row, pick)
    }

    /// The pick rule (module docs), for a candidate row `x`.
    fn decide(&mut self, n: &Notice, x: &[f32; NF]) -> Option<Notice> {
        let t = n.at_ns;
        let (c, last) = self
            .sym
            .get(&n.symbol)
            .map_or((0, None), |s| (s.picks, s.last_pick));
        if c >= PER_SYM || last.is_some_and(|l| t - l < GAP_NS) {
            return None;
        }
        let mut lane = None;
        if x[6] == 0.0 && self.nb < CAP_B {
            let m = model_b().margin(x);
            if model_b().passes(m) {
                lane = Some(('B', m));
                self.nb += 1;
            }
        }
        if lane.is_none() && self.na < CAP_A {
            let m = model_a().margin(x);
            if model_a().passes(m) {
                lane = Some(('A', m));
                self.na += 1;
            }
        }
        let (lane, margin) = lane?;
        // A stock's first notice has no entry yet: create it with update()'s own initial
        // values (update() then finds it and counts the notice as usual).
        let s = self.sym.entry(n.symbol.clone()).or_insert_with(|| Sym {
            n: 0,
            ns: 0,
            g: [0; GROUPS.len()],
            last: t,
            last_sent: None,
            first: t,
            fpx: n.price,
            mx: n.price,
            mn: n.price,
            lpx: n.price,
            q: VecDeque::new(),
            picks: 0,
            last_pick: None,
        });
        s.picks += 1;
        s.last_pick = Some(t);
        let nth = self.na + self.nb;
        let detail = LStackNotice {
            lane,
            margin,
            prob: XgbModel::prob(margin),
            nth,
            source: n.kind,
            reasons: crate::ai::panel::attribution(
                |x| if lane == 'B' { model_b() } else { model_a() }.margin(x),
                x,
                &REASONS,
            ),
            version: version(),
        };
        let mut p = n.clone();
        p.kind = NoticeKind::LStack;
        p.alert_id = format!("lstack:{}", n.alert_id);
        p.detail = Some(NoticeDetail::LStack(detail));
        Some(p)
    }

    /// Every notice of one offer, in order; each pick follows its source.
    pub fn observe_all(
        &mut self,
        notices: Vec<Notice>,
        sent: impl Fn(&Notice) -> bool,
    ) -> Vec<Notice> {
        let mut out = Vec::with_capacity(notices.len());
        for n in notices {
            let (_, pick) = self.observe_row(&n, sent(&n));
            out.push(n);
            if let Some(p) = pick {
                out.push(p);
            }
        }
        out
    }
}
