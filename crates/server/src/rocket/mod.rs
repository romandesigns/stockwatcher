//! Rocket watch (EXPERIMENTAL, `ROCKET_WATCH`, on by default): symbols a strategy flags as likely
//! to start an explosive bullish leg soon, so the owner sees them before the move.
//!
//! A "rocket" is the research bake-off's canonical event (`reports/rockets/definition.json`): a
//! leg of at least +30 % within 15 minutes from a start price in `$0.15–$25`, on 15 s bar closes,
//! with a liquidity floor. An alert is a HIT when such a leg starts 60–600 s after it.
//!
//! # Pieces
//!
//! - [`features`]: per-symbol rolling state on the research's 15 s grid, fed every print the chart
//!   engine counted (O(1) per print, under the core lock like the quote and pressure boards), and
//!   the research's 31 causal features at each completed barrier.
//! - [`scorer`]: the [`RocketScorer`] seam. `RUNNERS_SCORER` ([`ScorerChoice`]) picks the
//!   strategy: `r0` = `precursors-R0` ([`r0`], the bake-off's round-1 pick, frozen thresholds, the
//!   default), `r2` = `precursors-R2` ([`r2`], the round-2 LightGBM runner-up, evaluated in pure
//!   Rust, ready to switch to), `placeholder` = `placeholder-b2` (the volume-acceleration
//!   baseline).
//! - [`RocketBoard`] (here): the alert policy, the outcomes, the track record and the panel frame.
//! - [`log`]: the forward log on the archive volume (live market only).
//! - [`burst`]: buying bursts (live market only, `BURST_ALERTS`): the burst-onset research's
//!   detector, whose alerts become rows of this board ([`AlertKind::Burst`]) tracked exactly like
//!   a flag (momentum state, later outcomes, day line, levels) but with their own strict outcome
//!   ([`BurstRow::outcome`]), log lines (`burst`, `burst_outcome`) and push kind
//!   ([`NoticeKind::Burst`]). They never count in the Runners day record, budget or cap.
//! - [`running`]: the "running" entry, every stock in `$0.10–$25` that IS running by a
//!   price-relative rule (a move scaled by the symbol's own daily range, a fresh session high,
//!   real money), not a forecast. Its rows ([`AlertKind::Running`]) are tracked like the others,
//!   logged as `running` lines, at most one per symbol a day and none for a symbol that already
//!   has a row; their push ([`NoticeKind::Running`]) is per phone, on by default. Not in the day record.
//! - [`run`]: the "Run +20%" entry, the research labeller's +20 % leg (`rockets(d, 20)`) in
//!   `$0.10–$25`, computed once by the volume-shelf module's run trigger (`crate::zones`) and
//!   handed here ([`RocketBoard::add_runs`]). Its rows ([`AlertKind::Run`]) appear within
//!   seconds of the print that makes the leg (its early fire, [`run`]), are tracked like the
//!   others, logged as `run` lines and restored after a restart; one per symbol a day and none for a symbol that already has a row (an R2 flag, a
//!   burst or a running entry). Push ([`NoticeKind::Run`]) is per phone, on by default.
//!   Not in the day record, but the `day` line counts each source's rows (`rows`).
//! - [`fast`]: the "Fast move" entry, a stock in `$0.10–$25` that jumps +8 % in 60 s or +12 % in
//!   15 s at a held price with real trading behind it, read every second. Every counted print
//!   feeds a per-symbol 1 s tape ([`fast::FastTape`]) beside the 15 s tape; each tick (the
//!   market's rocket task, just after every second) reads the second that just ended, only for
//!   symbols that printed in the 2 s before it.
//!   Its rows ([`AlertKind::Fast`]) are tracked like the run rows, logged as `fast` lines,
//!   restored after a restart (the 1 s tapes start empty then: 64 s of history is all they
//!   need), one per symbol a day and none for a symbol that already has a row. Push
//!   ([`NoticeKind::Fast`]) is per phone, on by default.
//!
//! So a row reaches Runners five ways: the strategy's flag (R2), a buying burst, a running entry,
//! a +20 % run or a fast move.
//!
//! # Follow-ups
//!
//! Each path adds a stock once a day (bursts excepted), so a later path firing on a stock that
//! already has a row used to be silent. It is new evidence (owner, 2026-10-23: Run +20% after a
//! Fast move, Running after Run +20%): the newest row of the stock records it ([`Alert::also`],
//! a secondary source chip, `also` on the wire, never a second row), the forward log gets an
//! `also` line (restored after a restart) and a [`NoticeKind::FollowUp`] notice leaves, once per
//! path per row. The row's own path, or a path already on it, adds nothing.
//!
//! A Runners stock's volume-shelf entry (`crate::zones`, handed over by
//! [`RocketBoard::add_shelf_entries`]) is a [`NoticeKind::Shelf`] notice too; no row changes.
//!
//! # Alert policy
//!
//! At each completed 15 s barrier (checked by the quotes task once per wall second, never on the
//! ingest path), every unit symbol is scored; candidates at or above the threshold become alerts,
//! strongest first, at most one per symbol per 30 minutes ([`DEDUP_NS`]).
//!
//! - **Budget** (default for a scorer without a frozen threshold): the threshold adapts so the day
//!   ends near `ROCKET_ALERTS_PER_DAY` alerts (default 10), which is also a hard cap. Each
//!   candidate's best score per symbol per 30-minute block approximates "one alert per episode";
//!   by time-of-day fraction `e` of 04:00–20:00, today's estimate is the `ceil(N·e)`-th largest
//!   of those. It is blended with the prior (the median of the last five days' `ideal_threshold`,
//!   the score that would have given exactly N that day, from the forward log), the prior
//!   weighing less as the day goes (all today's from 12:00). With no prior (the first day) no
//!   alert fires in the first hour. Never below the scorer's `floor`.
//! - **Fixed**: the scorer's frozen threshold (`RocketScorer::fixed_threshold`), or
//!   `ROCKET_THRESHOLD=<number>`; `ROCKET_THRESHOLD=budget` forces the adaptive one. Capped at
//!   `max(5·N, 50)` a day as a runaway guard.
//!
//! # Outcomes
//!
//! Each alert's outcome is computed after the fact from the same bars, causally (it only reads
//! bars that completed after the alert): the first canonical +30 % mark after the alert, its
//! start, and the max gain / max drawdown over the 30 minutes after it. `rocketed` once the start
//! of that leg is 60–600 s after the alert (the bake-off's HIT), `late` for 600–1,800 s, `moved`
//! when it went +30 % on a leg that started too early to count, `faded` when 45 minutes passed
//! without one. Settled outcomes go to the forward log.
//!
//! After that strict window every alert keeps being followed until 20:00 ET ([`track`]): the
//! later-move outcomes (max gain / drawdown over 2 hours, max gain to 20:00, a +30 % mark any time
//! later: `later` lines in the log) and the live momentum state shown on the row (`watching`,
//! `building`, `breaking_out`, `running`, `pullback`, `fading`, `halted`: `state` lines in the
//! log on every transition). The rows also carry the micro-pullback levels of the stock-context
//! engine (`STOCK_CONTEXT=1`; the engine runs MP5 for the flagged symbols as for Ross members)
//! and the day line (`crate::day_line`), both added by the market when it serializes a frame.
//!
//! # Phone pushes
//!
//! Each new alert, and each flagged row whose momentum state turns `breaking_out`, also leaves a
//! [`Notice`] ([`RocketBoard::take_notices`]); a stock with several rows breaking out on one
//! barrier leaves one breakout, on its newest row. The live market hands them to the alerts service
//! (`crate::alerts::runners`), which sends the Expo push within its own limits; a replay board's
//! notices are taken and dropped. A restore from the forward log leaves none: a restart must not
//! re-announce the morning's flags.
//!
//! # Readiness and trading halts
//!
//! A provisional live-only prefix is excluded from precursor/running features and adaptive
//! calibration until history adoption. A short rebuild clears pending adoption but leaves a
//! Runners-only unavailable mark until the next real date roll or explicit successful adoption.
//! Other consumers continue taking live events; structural losses are never auto-retried.
//! Unverified delivery order is
//! still reported by scanner coverage and is not presented as complete feed coverage here.
//! Running also waits for the date's facts table (an explicitly loaded empty table retains the
//! known-absent fallback). Halted symbols cannot acquire new precursor/running rows. A matching
//! official resume admits them only after a completed bar whose OPEN is at or after that resume.
//! Halt state known when a barrier is processed wins even on an exact timestamp tie. Existing
//! rows remain visible; the precursor's windows may still span the halt. Open halts survive a
//! date roll and end only on a matching official resume, never on an invented timeout.

pub mod breakout;
pub mod burst;
pub mod crossing;
pub mod fast;
pub mod features;
pub mod log;
pub mod r0;
pub mod r2;
pub mod run;
pub mod running;
pub mod scorer;
pub mod track;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use market_events::UnixNanos;
use serde_json::{Value, json};

pub use breakout::BreakoutNotice;
pub use features::{FEATS, Features, NF, ix};
pub use log::{DaySummary, Loaded, RocketLog};
pub use scorer::{PlaceholderB2, RocketScorer, ScorerChoice, production_scorer, standard_reasons};

use features::{BAR_NS, Barrier, NSLOT, Tape};
use track::{MState, Track, Transition};

pub const MIN_NS: i64 = 60_000_000_000;
/// At most one alert per symbol per 30 minutes.
pub const DEDUP_NS: i64 = 30 * MIN_NS;
pub const DEFAULT_BUDGET: u32 = 10;
/// Whatever the policy, never more alerts than this in a day (memory and log bound).
pub const MAX_ALERTS_PER_DAY: usize = 200;
/// When an outcome is final: a leg starting 30 minutes after the alert has its +30 % mark at most
/// 15 minutes later.
const SETTLE_NS: i64 = 45 * MIN_NS;
/// Max gain / drawdown window after the alert.
const GAIN_WINDOW_NS: i64 = 30 * MIN_NS;
/// The welcome capability for `runner` on the Movers and Ross rows and `tail_1m_pct` on the Movers
/// rows ([`RunnerRef`], `crate::movers`).
pub const ROW_RUNNER_FEATURE: &str = "rows.runner.v1";

/// A symbol's Runners row as another panel's row shows it: which path flagged it and when, and
/// whether its buying burst's flame is lit. On the wire `runner {kind, at, p, flame?: {lit}}`, the
/// Runners row's own fields, so a client draws the same marks from either; `null` when no path
/// flagged it today, which tells a new server's "none" from an older server's silence.
#[derive(Clone, Debug, PartialEq)]
pub struct RunnerRef {
    pub kind: &'static str,
    /// Epoch ms.
    pub at_ms: i64,
    /// The price it was flagged at (dollars).
    pub price: f64,
    /// Only on a buying burst ([`crate::time_marks::flame_lit`]).
    pub flame: Option<bool>,
}

impl RunnerRef {
    pub fn json(&self) -> Value {
        let mut v = json!({"kind": self.kind, "at": self.at_ms, "p": self.price});
        if let Some(lit) = self.flame {
            v["flame"] = json!({"lit": lit});
        }
        v
    }
}

/// Rows sent to the panel: the most relevant ones when the day has more ([`row_rank`]), sent
/// newest first. 80 full rows are about 75 KB of JSON before the market adds levels and day
/// lines (`rocket::tests`, `the_row_limit_keeps_active_rows_then_the_newest`).
pub const ROWS: usize = 80;
/// Notices kept while nobody takes them (a board ticked without a market, a test).
const MAX_NOTICES: usize = 256;

/// What a phone push may be about (module docs, "Phone pushes").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeKind {
    /// A new alert (a new row on the board).
    New,
    /// A flagged row's momentum state turned `breaking_out` (from any other state).
    Breakout,
    /// A new buying-burst row ([`burst`]).
    Burst,
    /// A new running row ([`running`]); per-phone switch, on by default.
    Running,
    /// A new "Run +20%" row ([`run`]); per-phone switch, on by default.
    Run,
    /// A new "Fast move" row ([`fast`]); per-phone switch, on by default.
    Fast,
    /// A Runners stock came down into a volume shelf (`crate::zones`, an `in_shelf` event).
    /// Held / lost outcomes never notify. On by default.
    Shelf,
    /// A later path (running, run, fast move) fired on a stock that already had a row: new
    /// evidence on the same row ([`Also`]). On by default.
    FollowUp,
    /// A Ross Panel member's MP5 pullback episode reached `crossing_provisional` (the cue's
    /// "Crossing"). One per episode. On by default. A member's crossing is never also sent as
    /// [`NoticeKind::SignalsCrossing`]: [`CueNotice::also_signals`] says it is on both panels.
    RossCrossing,
    /// The same for an episode on the Signals (Detection) panel whose stock is not a Ross member.
    SignalsCrossing,
    /// A Ross member's cue reached "At trigger" (armed, price within the near distance). Off by
    /// default.
    RossTrigger,
    /// The same on the Signals panel (not a Ross member). Off by default.
    SignalsTrigger,
    /// A Halt watcher gauge appeared (`crate::pressure`'s board gained the stock). Off by default.
    Halt,
    /// "Pullback setting up" (owner, 2026-10-25): an MP5 episode ARMED (trigger and stop fixed) on
    /// a stock with context, i.e. a Runners row earlier today or a Ross member
    /// (`crate::cue_notices`, "Pullback"). One per episode. On by default (owner asked for it).
    Pullback,
    /// The same episode's trigger being crossed: the setup's follow-up, under the same switch as
    /// [`NoticeKind::Pullback`]. Never for a Ross member, whose crossing is
    /// [`NoticeKind::RossCrossing`] already.
    PullbackCrossing,
    /// The exchange halted trading in a covered stock (`crate::alerts::halts`: the SIP
    /// trading-status feed, not the Halt watcher's forecast). On by default.
    Halted,
    /// The same stock's trading resumed. On by default.
    Resumed,
    /// Research detector N1 "early leg" (`crate::n1_live`, owner 2026-11-17; X 8 % since T2-c4,
    /// 2026-11-18): its facts in [`NoticeDetail::N1`]. Its own switch (`n1`), ON by default.
    N1,
    /// T2-c4's F1u "first pullback after ignition" (`crate::c4_live`, owner 2026-11-18): its
    /// facts in [`NoticeDetail::F1u`]. Its own switch (`f1u`), ON by default.
    F1u,
    /// T2-c4's HALT add-on (`crate::c4_live::halt_addon`): a bull Halt watcher gauge, in
    /// universe, 09:30–11:30 ET; the gauge's [`NoticeDetail::Halt`]. Its own switch
    /// (`haltBull`), ON by default; sent once when the gauge's own switch is on too.
    HaltBull,
    /// Research v2 finalist x-halt-1 "resumed up after a halt" (`crate::xhalt_live`, owner
    /// 2026-11-22): an LULD pause or news halt after a 5 % run-in that reopened at or above its
    /// halt price; its facts in [`NoticeDetail::ResumedUp`]. Its own switch (`resumedUp`), ON by
    /// default, and the detectors switch `x-halt-1` (`crate::alerts::detectors`).
    ResumedUp,
    /// Research v2's x-float-1 "rotation ignition" (`crate::xfloat_live`, owner 2026-11-22): a
    /// float of at most 50 M shares, a quarter of it traded since 04:00, +10 % on the previous
    /// close, a new session high. Its facts in [`NoticeDetail::XFloat`]. Its own switch
    /// (`xFloat`), ON by default, and the runtime detector switch `x-float-1`
    /// (`crate::alerts::detectors`).
    XFloat,
    /// v2 finalist x-gap-1, a pre-market gapper's new session high on volume (`crate::gap_ctx`,
    /// owner 2026-11-22): its facts in [`NoticeDetail::GapCtx`]. Its own switch (`xGap`), ON by
    /// default; held for everyone by the `detectors` switch `x-gap-1`.
    XGap,
    /// v2 finalist x-ctx-1, day 2: yesterday's 30 %+ runner breaks yesterday's high on volume
    /// (`crate::gap_ctx`, owner 2026-11-22). Switch `xCtx`, ON by default; `detectors` id
    /// `x-ctx-1`.
    XCtx,
    /// research v2 b-good-2 "model pick" (`crate::bgood`, owner 2026-11-22): a stock the frozen
    /// U2 model scored above θ at a minute end, by the online pick rule; its facts in
    /// [`NoticeDetail::BGood`]. Its own switch (`modelPick`), ON by default, and the runtime
    /// detector switch `b-good-2` (`crate::alerts`, "Detector switches").
    BGood,
    /// Research v2 rework-2 rw2-vwapr-1 "VWAP reclaim" (`crate::rw2_live`, owner 2026-11-22): an
    /// in-play stock (+10 % on C1) flushed 2 % under VWAP and reclaimed it, held 30 s. Its facts
    /// in [`NoticeDetail::Rw2`]. Its own switch (`vwapReclaim`), ON by default; `detectors` id
    /// `rw2-vwapr-1`.
    VwapReclaim,
    /// Research v2 rework-2 rw2-level-1 "20-day high break" (`crate::rw2_live`): a +10 % gainer
    /// crossed its 20-session high on 20× volume and held it 60 s. Switch `levelBreak`, ON by
    /// default; `detectors` id `rw2-level-1`.
    LevelBreak,
    /// Contest round 2 (D3) l-stack-1 "model pick from the stack's own notices"
    /// (`crate::lstack`): an unsent notice (Signals trigger, Halt watcher gauge, breakout, Run)
    /// that one of two frozen models picked from the day's notice stream; its facts in
    /// [`NoticeDetail::LStack`]. Under the device's model-picks switch (`modelPick`), and the
    /// runtime detector switch `l-stack-1` (`crate::alerts::detectors`), ON by default.
    LStack,
    /// ec-1 "early climb" (`crate::early_climb`, owner 2026-12-27): a stock 5-20 % above its
    /// 60-minute low that a frozen model expects to keep climbing. Its facts in
    /// [`NoticeDetail::EarlyClimb`]. Under the device's model-picks switch (`modelPick`) and the
    /// runtime detector switch `ec-1`, both ON by default. Live and replay.
    EarlyClimb,
    /// wk-1 "waking up" (`crate::early_climb::waking`, owner 2026-12-28): flat for a long stretch,
    /// now climbing gradually on building volume. Its facts in [`NoticeDetail::Waking`]. The
    /// model-picks device switch (`modelPick`) and the detector switch `wk-1`, both ON by default.
    /// Live and replay.
    Waking,
    /// fb-1 "burst from flat" (`crate::early_climb::waking`, owner 2026-12-28): very flat, then a
    /// burst that continues on growing volume. Facts and switches as [`NoticeKind::Waking`]'s
    /// (detector switch `fb-1`).
    FlatBurst,
    /// fl-1 "flag break" (`crate::early_climb::waking`, owner 2026-12-28): a pole, a short rest,
    /// the first close over it on volume. Its facts in [`NoticeDetail::Flag`]; switches as
    /// [`NoticeKind::Waking`]'s (detector switch `fl-1`).
    Flag,
    /// eb-1 "early burst, thin volume" (`crate::early_climb::waking`, owner 2026-12-28): fb-1's
    /// first green minutes, before the money. Facts and switches as [`NoticeKind::Waking`]'s
    /// (detector switch `eb-1`). It counts as no alert for the ones after it.
    ThinBurst,
}

impl NoticeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoticeKind::New => "new",
            NoticeKind::Breakout => "breakout",
            NoticeKind::Burst => "burst",
            NoticeKind::Running => "running",
            NoticeKind::Run => "run",
            NoticeKind::Fast => "fast",
            NoticeKind::Shelf => "shelf",
            NoticeKind::FollowUp => "followup",
            NoticeKind::RossCrossing => "ross_crossing",
            NoticeKind::SignalsCrossing => "signals_crossing",
            NoticeKind::RossTrigger => "ross_trigger",
            NoticeKind::SignalsTrigger => "signals_trigger",
            NoticeKind::Halt => "halt",
            NoticeKind::Pullback => "pullback",
            NoticeKind::PullbackCrossing => "pullback_crossing",
            NoticeKind::Halted => "halted",
            NoticeKind::Resumed => "resumed",
            NoticeKind::N1 => "n1",
            NoticeKind::F1u => "f1u",
            NoticeKind::HaltBull => "halt_bull",
            NoticeKind::ResumedUp => "resumed_up",
            NoticeKind::XFloat => "x_float",
            NoticeKind::XGap => "x_gap",
            NoticeKind::XCtx => "x_ctx",
            NoticeKind::BGood => "bgood",
            NoticeKind::VwapReclaim => "vwap_reclaim",
            NoticeKind::LevelBreak => "level_break",
            NoticeKind::LStack => "lstack",
            NoticeKind::EarlyClimb => "early_climb",
            NoticeKind::Waking => "waking",
            NoticeKind::FlatBurst => "flat_burst",
            NoticeKind::Flag => "flag",
            NoticeKind::ThinBurst => "thin_burst",
        }
    }

    pub const ALL: [NoticeKind; 33] = [
        NoticeKind::New,
        NoticeKind::Breakout,
        NoticeKind::Burst,
        NoticeKind::Running,
        NoticeKind::Run,
        NoticeKind::Fast,
        NoticeKind::Shelf,
        NoticeKind::FollowUp,
        NoticeKind::RossCrossing,
        NoticeKind::SignalsCrossing,
        NoticeKind::RossTrigger,
        NoticeKind::SignalsTrigger,
        NoticeKind::Halt,
        NoticeKind::Pullback,
        NoticeKind::PullbackCrossing,
        NoticeKind::Halted,
        NoticeKind::Resumed,
        NoticeKind::N1,
        NoticeKind::F1u,
        NoticeKind::HaltBull,
        NoticeKind::ResumedUp,
        NoticeKind::XFloat,
        NoticeKind::XGap,
        NoticeKind::XCtx,
        NoticeKind::BGood,
        NoticeKind::VwapReclaim,
        NoticeKind::LevelBreak,
        NoticeKind::LStack,
        NoticeKind::EarlyClimb,
        NoticeKind::Waking,
        NoticeKind::FlatBurst,
        NoticeKind::Flag,
        NoticeKind::ThinBurst,
    ];
}

/// What a notice beyond a row's own entry carries for its text (`crate::alerts::runners::message`).
#[derive(Clone, Debug, PartialEq)]
pub enum NoticeDetail {
    /// Exact source measurements frozen before the new high is folded into the reference.
    Breakout(Box<BreakoutNotice>),
    /// [`NoticeKind::FollowUp`]: the path that fired now, and the row's first source with when
    /// the row appeared (epoch ns).
    FollowUp {
        path: AlertKind,
        first: AlertKind,
        first_at_ns: i64,
    },
    /// [`NoticeKind::Shelf`]: the shelf's range (dollars).
    Shelf { lo: f64, hi: f64 },
    /// Ross / Signals crossing and at-trigger notices.
    Cue(CueNotice),
    /// [`NoticeKind::Halt`]: the gauge's side, its halt-risk score (0–100), the LULD band it
    /// runs at (dollars) and the projected seconds to it at this pace
    /// (`crate::pressure::Risk::eta_secs`; `None` when not moving toward it).
    Halt {
        bull: bool,
        risk: u8,
        band: f64,
        secs: Option<u32>,
    },
    /// [`NoticeKind::Pullback`] / [`NoticeKind::PullbackCrossing`].
    Pullback(PullbackNotice),
    /// A stock's first Runners entry right after it rose through the entry floor: what the tape
    /// saw below it, one line ([`crossing`]).
    Crossing(String),
    /// [`NoticeKind::Halted`] / [`NoticeKind::Resumed`] (`crate::alerts::halts`).
    Trading(TradingNotice),
    /// [`NoticeKind::N1`]: the 3-minute window behind the fire (`crate::n1_live`).
    N1(crate::n1_live::N1Notice),
    /// [`NoticeKind::F1u`]: the impulse, pullback and trigger behind the fire (`crate::c4_live`).
    F1u(crate::c4_live::F1uNotice),
    /// [`NoticeKind::ResumedUp`]: the halt, its run-in and the reopen (`crate::xhalt_live`).
    ResumedUp(crate::xhalt_live::ResumedUpNotice),
    /// [`NoticeKind::XFloat`]: the float, rotation and gain behind the fire (`crate::xfloat_live`).
    XFloat(crate::xfloat_live::XFloatNotice),
    /// [`NoticeKind::XGap`] / [`NoticeKind::XCtx`]: the bar behind the fire and the detector's
    /// id and version (`crate::gap_ctx`).
    GapCtx(crate::gap_ctx::GapCtxNotice),
    /// [`NoticeKind::BGood`]: the model's score behind the pick (`crate::bgood`).
    BGood(crate::bgood::BGoodNotice),
    /// [`NoticeKind::VwapReclaim`] / [`NoticeKind::LevelBreak`]: the bars behind the fire and the
    /// detector's id and version (`crate::rw2_live`).
    Rw2(crate::rw2_live::Rw2Notice),
    /// [`NoticeKind::LStack`]: the lane, score and source notice behind the pick (`crate::lstack`).
    LStack(crate::lstack::LStackNotice),
    /// [`NoticeKind::EarlyClimb`]: the climb and the model's score (`crate::early_climb`).
    EarlyClimb(crate::early_climb::EarlyClimbNotice),
    /// [`NoticeKind::Waking`] / [`NoticeKind::FlatBurst`] / [`NoticeKind::ThinBurst`]: the climb out of the flat stretch (`crate::early_climb::waking`).
    Waking(crate::early_climb::WakingNotice),
    /// [`NoticeKind::Flag`]: the pole, the flag and the break (`crate::early_climb::waking`).
    Flag(crate::early_climb::FlagNotice),
}

/// An exchange halt's or resumption's facts, from the trading-status feed and the stock's own
/// eligible prints (`crate::alerts::halts`). A value the server does not know stays `None` and
/// the text leaves it out (a resumption after a restart has no halt price or start).
#[derive(Clone, Debug, PartialEq)]
pub struct TradingNotice {
    /// The halt's reason as the text says it ("LULD pause", "News pending"), never empty.
    pub reason: String,
    /// % from the previous close at the halt price (Halted).
    pub day_pct: Option<f64>,
    /// The last eligible price before the halt (Resumed: what the change is measured from).
    pub halt_price: Option<f64>,
    /// How long trading was halted, ms (Resumed).
    pub halted_ms: Option<i64>,
    /// Resumed: no print came within the wait (`crate::alerts::halts::RESUME_WAIT_MS`), so the
    /// title's price is still the halt price.
    pub no_print: bool,
    /// The sound key the clients map to a sound (`crate::alerts::halts::SOUNDS`): the event's
    /// default here; a phone's own choice replaces it per device in its push.
    pub sound: &'static str,
    /// A Settings "Send test" notice: shown, never routed to a chart.
    pub test: bool,
}

/// A pullback setup's facts, read off the MP5 episode's own anchors at arming (never invented:
/// a value the episode does not have stays `None` and the text leaves it out).
#[derive(Clone, Debug, PartialEq)]
pub struct PullbackNotice {
    /// The detection episode: one notice per episode and stage.
    pub episode_id: String,
    /// The trigger (the impulse high H0) and the stop (the pullback low at arming), dollars.
    pub trigger: Option<f64>,
    pub stop: Option<f64>,
    /// How far the price dipped from the high, % of the stock price.
    pub dip_pct: Option<f64>,
    /// The share of the impulse retraced, %.
    pub retraced_pct: Option<f64>,
    /// Dollar volume per bar in the dip over the impulse's (0.4 = the dip traded 40% of the
    /// impulse's rate). Measured, never required (the MP5 rule's `volume_condition`).
    pub dip_volume_ratio: Option<f64>,
    /// Frozen H0 candle observation; never a notification gate.
    pub wick: Option<stock_context::MicroWick>,
    /// The Signals panel lists this episode too (the Detection Panel is on, a non-member): the
    /// crossing then stands for the Signals one, so a device with only that switch still gets it.
    pub also_signals: bool,
}

/// A Ross or Signals cue notice's facts.
#[derive(Clone, Debug, PartialEq)]
pub struct CueNotice {
    /// The detection episode (`stock_context` `micro_pullback`): one notice per episode and stage.
    pub episode_id: String,
    /// The trigger level (dollars), when known.
    pub trigger: Option<f64>,
    /// A Ross member whose episode the Signals panel shows too (the Detection Panel is on): the
    /// one notice stands for both panels, so a device that wants either switch gets it.
    pub also_signals: bool,
}

/// A later path's evidence on an existing row (a follow-up, [`NoticeKind::FollowUp`]): shown as
/// a secondary source chip on that row, never as a second row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Also {
    pub kind: AlertKind,
    pub at_ns: i64,
    pub price: f64,
}

/// What a row is: a Runners flag (the precursor strategy) or a buying burst ([`burst`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlertKind {
    #[default]
    Runner,
    Burst,
    /// A running entry ([`running`]).
    Running,
    /// A "Run +20%" entry ([`run`]).
    Run,
    /// A "Fast move" entry ([`fast`]).
    Fast,
}

impl AlertKind {
    /// The row's `kind` on the wire and its source label in the clients.
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::Runner => "runner",
            AlertKind::Burst => "burst",
            AlertKind::Running => "running",
            AlertKind::Run => "run",
            AlertKind::Fast => "fast",
        }
    }

    pub fn parse(s: &str) -> Option<AlertKind> {
        [
            AlertKind::Runner,
            AlertKind::Burst,
            AlertKind::Running,
            AlertKind::Run,
            AlertKind::Fast,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }

    /// The source as the panel's chip and the push text name it.
    pub fn label(self) -> &'static str {
        match self {
            AlertKind::Runner => "Flag",
            AlertKind::Burst => "Buying burst",
            AlertKind::Running => "Running",
            AlertKind::Run => "Run +20%",
            AlertKind::Fast => "Fast move",
        }
    }
}

/// A buying-burst row's own facts ([`burst`]), beside what every tracked row has.
#[derive(Clone, Debug, PartialEq)]
pub struct BurstRow {
    /// The 5 s boundary scored (epoch ns); the alert is 1 s after it.
    pub boundary_ns: i64,
    /// The burst's first gate pass (epoch ns) and the last price before its window.
    pub start_ns: i64,
    pub start_price: f64,
    /// % from `start_price` to the alert price; % over the 30 s before the boundary.
    pub gain_pct: Option<f64>,
    pub move_pct: Option<f64>,
    /// Dollar rate over the last 15 s as a multiple of the 30-minute base; new-day-high prints,
    /// sweep seconds and up-tick volume share (%) in those 15 s.
    pub rate_x: f64,
    pub new_highs: f64,
    pub sweeps: f64,
    pub buy_pct: f64,
    /// The detector's outcome tracker key (`None` after a restart without one).
    pub seq: Option<u32>,
    /// The strict outcome (protocol §3) as last known.
    pub outcome: burst::Outcome,
}

/// One new flag or one breakout, as the push needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub kind: NoticeKind,
    /// The board row's id (`Alert::id`).
    pub alert_id: String,
    pub symbol: String,
    /// The barrier it happened at (epoch ns).
    pub at_ns: i64,
    /// The price for this notice (the flag price for a new alert).
    /// Breakout retains its legacy feature-bar last-arrival reference: neither the measured
    /// candidate high nor a current quote, and no chronological candle close is implied.
    pub price: f64,
    /// % from the flag price (0 for a new alert); for a burst, % since the burst started.
    pub from_flag_pct: Option<f64>,
    /// The alert's reasons, strongest first.
    pub reasons: Vec<String>,
    /// A burst: minutes since it started.
    pub since_start_min: Option<f64>,
    /// Execution time of the print that triggered it, when the source knows it (a "Run +20%"
    /// row: [`crate::zones::Run::exec_ns`]): the start of the push's latency log
    /// (`crate::alerts::runners`, "Latency").
    pub exec_ns: Option<i64>,
    /// The newer kinds' facts ([`NoticeDetail`]); `None` for a row's own entry or breakout.
    pub detail: Option<NoticeDetail>,
    /// The bid-ask spread at fire time, in basis points of the mid (`crate::spread`): what it
    /// costs to trade this alert. Display only, never an input to any detector or limit. Every
    /// detector leaves it `None`; the spread stage between the market and the alerts task fills
    /// it from the latest market NBBO at or before `at_ns`, and it stays `None` when no quote
    /// qualifies (no fresh quote, a non-market one, no quote source configured), never a guess.
    pub spread_bp: Option<i32>,
    /// No live quote at decision time (owner, 2026-11-22; research v2 W2-REPORT §2 and
    /// `30-w2/L-x-quote.md` "Coverage": alerts with no usable book at the alert were GOOD 11.5 %
    /// of the time, against 21.5 % with one). `true` only when the spread stage **asked and was
    /// answered** and no market quote qualified (`crate::spread::Priced::NoQuote`): the same
    /// "no usable NBBO at or before `at_ns`, no older than 60 s" the research measured. A failed,
    /// refused or timed-out request is *unknown*, not "no quote", and stays `false`, as does
    /// every notice with no quote source at all (tests, replays, `ALERT_SPREAD=0`), so the warning
    /// is never drawn from a fault of ours. Display and ledger only; no rule reads it.
    pub no_quote: bool,
}

impl Notice {
    /// Optional immutable detector evidence. Older notice literals retain their shape.
    pub fn source_evidence(&self) -> Option<Value> {
        match &self.detail {
            Some(NoticeDetail::Breakout(b)) => serde_json::to_value(b).ok(),
            _ => None,
        }
    }
    /// The event's identity: what every surface dedupes on (one push per event, ever). A row's
    /// flag and its breakout share `alert_id`, so the kind is part of it.
    pub fn event_id(&self) -> String {
        match self.kind {
            // A row can turn `breaking_out` again on a later new high (it left the state in
            // between): each is its own event, so the delivery's dedupe must not take the second
            // for the first (owner, 2026-10-30: every distinct event is delivered). The second
            // of the barrier that decided it tells them apart.
            NoticeKind::Breakout => format!(
                "runners-breakout-{}-{}",
                self.alert_id,
                self.at_ns.div_euclid(1_000_000_000)
            ),
            _ => format!("runners-{}-{}", self.kind.as_str(), self.alert_id),
        }
    }

    /// Tests: a plain notice of `kind` for `symbol` at time 0.
    #[cfg(test)]
    pub fn test(kind: NoticeKind, symbol: &str) -> Notice {
        Notice {
            spread_bp: None,
            no_quote: false,
            kind,
            alert_id: format!("{symbol}-1"),
            symbol: symbol.into(),
            at_ns: 0,
            price: 2.41,
            from_flag_pct: None,
            reasons: Vec::new(),
            since_start_min: None,
            exec_ns: None,
            detail: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Threshold {
    Budget,
    Fixed(f64),
}

/// Which Fast-move tape alerts (`FAST_BATCH_FILTER`, [`fast`] "The trade-report batch filter").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FastBatch {
    /// No second tape, no detector: the rule as before.
    Off,
    /// Alerts from the unfiltered tape as before; the filtered one is read and logged only.
    #[default]
    Shadow,
    /// Alerts from the filtered tape (batch prints left out); the unfiltered one is logged.
    On,
}

/// `ROCKET_ALERTS_PER_DAY`, `ROCKET_THRESHOLD`, `RUNNERS_SCORER`, `RUNNERS_FAST`,
/// `FAST_BATCH_FILTER`.
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub budget: u32,
    /// `None`: the scorer decides (its fixed threshold, else the budget).
    pub threshold: Option<Threshold>,
    /// `RUNNERS_SCORER`: which strategy a new board runs ([`production_scorer`]).
    pub scorer: ScorerChoice,
    /// `RUNNERS_FAST` (default `1`): the "Fast move" entry ([`fast`]); `0` takes no prints into
    /// its tapes and makes no fast rows.
    pub fast: bool,
    /// `FAST_BATCH_FILTER` (default `shadow`): which Fast tape alerts ([`FastBatch`]).
    pub fast_batch: FastBatch,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            budget: DEFAULT_BUDGET,
            threshold: None,
            scorer: ScorerChoice::default(),
            fast: true,
            fast_batch: FastBatch::default(),
        }
    }
}

impl Policy {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Policy, String> {
        let var = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let mut p = Policy::default();
        if let Some(v) = var("ROCKET_ALERTS_PER_DAY") {
            p.budget = v
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=MAX_ALERTS_PER_DAY as u32).contains(n))
                .ok_or_else(|| {
                    format!("ROCKET_ALERTS_PER_DAY must be 1..={MAX_ALERTS_PER_DAY}: {v:?}")
                })?;
        }
        if let Some(v) = var("ROCKET_THRESHOLD") {
            p.threshold = Some(if v.eq_ignore_ascii_case("budget") {
                Threshold::Budget
            } else {
                Threshold::Fixed(v.parse::<f64>().ok().filter(|x| x.is_finite()).ok_or_else(
                    || format!("ROCKET_THRESHOLD is not a number or \"budget\": {v:?}"),
                )?)
            });
        }
        if let Some(v) = var("RUNNERS_SCORER") {
            p.scorer = ScorerChoice::parse(&v)?;
        }
        if let Some(v) = var("RUNNERS_FAST") {
            p.fast = match v.as_str() {
                "1" => true,
                "0" => false,
                _ => return Err(format!("RUNNERS_FAST must be 0 or 1: {v:?}")),
            };
        }
        if let Some(v) = var("FAST_BATCH_FILTER") {
            p.fast_batch = match v.to_ascii_lowercase().as_str() {
                "off" => FastBatch::Off,
                "shadow" => FastBatch::Shadow,
                "on" => FastBatch::On,
                _ => {
                    return Err(format!(
                        "FAST_BATCH_FILTER must be off, shadow or on: {v:?}"
                    ));
                }
            };
        }
        Ok(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub start_ns: i64,
    pub mark_ns: i64,
    pub start_price: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Bars through this key were looked at.
    checked: u32,
    pub high: f64,
    pub low: f64,
    pub mark: Option<Mark>,
    pub settled: bool,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub id: String,
    pub symbol: Arc<str>,
    pub at_ns: i64,
    pub price: f64,
    pub score: f64,
    pub threshold: f64,
    pub reasons: Vec<String>,
    pub strategy: String,
    pub version: String,
    pub outcome: Outcome,
    /// The later-move outcomes and the momentum state ([`track`]).
    pub track: Track,
    pub kind: AlertKind,
    /// A burst row's facts (`kind == Burst`).
    pub burst: Option<Box<BurstRow>>,
    /// Later paths that fired on this stock after the row appeared (follow-ups, oldest first, at
    /// most one per path): the row's secondary source chips (`also` on the wire).
    pub also: Vec<Also>,
}

impl Alert {
    fn start_offset(&self) -> Option<i64> {
        self.outcome.mark.map(|m| m.start_ns - self.at_ns)
    }
    /// The bake-off's HIT: a rocket starting 60–600 s after the alert.
    pub fn hit10(&self) -> bool {
        self.start_offset()
            .is_some_and(|d| (MIN_NS..=10 * MIN_NS).contains(&d))
    }
    /// The same out to 30 minutes.
    pub fn hit30(&self) -> bool {
        self.start_offset()
            .is_some_and(|d| (MIN_NS..=30 * MIN_NS).contains(&d))
    }
    pub fn max_gain_pct(&self) -> Option<f64> {
        (self.outcome.high.is_finite() && self.price > 0.0)
            .then(|| (self.outcome.high / self.price - 1.0) * 100.0)
    }
    pub fn max_drawdown_pct(&self) -> Option<f64> {
        (self.outcome.low.is_finite() && self.price > 0.0)
            .then(|| (self.outcome.low / self.price - 1.0) * 100.0)
    }
    /// Max gain / drawdown over the 2 hours after the alert, max gain to 20:00 ([`track`]).
    pub fn max_gain_2h_pct(&self) -> Option<f64> {
        self.track.pct(self.track.high_2h)
    }
    pub fn max_drawdown_2h_pct(&self) -> Option<f64> {
        self.track.pct(self.track.low_2h)
    }
    pub fn max_gain_session_pct(&self) -> Option<f64> {
        self.track.pct(self.track.high_day)
    }
    /// The strict outcome is known and is not a hit, but the row gained +15 % or more within 2
    /// hours: the panel's "ran later", on the row (`outcome.ran_later`) and in the day's count.
    /// On the gain as shown (two decimals), so a row reading 15.00 is never left out. The clients
    /// decided this per row themselves and the count here took pending rows too, so the two could
    /// disagree for the first 45 minutes after a flag.
    pub fn ran_later(&self) -> bool {
        !matches!(self.state(), "rocketed" | "pending")
            && self
                .max_gain_2h_pct()
                .is_some_and(|g| round2(g) >= track::RAN_LATER_PCT)
    }

    /// `pending` | `rocketed` | `late` | `moved` | `faded` (module docs, "Outcomes").
    pub fn state(&self) -> &'static str {
        if self.kind != AlertKind::Runner {
            // A burst row has its own strict outcome (`BurstRow::outcome`), not this one; a
            // running or run row has none (settled from the start, it would read "faded").
            "pending"
        } else if self.hit10() {
            "rocketed"
        } else if self.hit30() {
            "late"
        } else if self.outcome.mark.is_some() {
            "moved"
        } else if self.outcome.settled {
            "faded"
        } else {
            "pending"
        }
    }

    /// The `alert` line. `provenance` ([`flag_provenance`]) is added as `flag_provenance` when
    /// given; every other field is exactly as before it existed.
    fn alert_line(&self, date: NaiveDate, mode: &str, provenance: Option<Value>) -> String {
        let mut v = json!({
            "kind": "alert", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "price": self.price,
            "score": self.score, "threshold": finite(self.threshold), "mode": mode,
            "reasons": self.reasons, "strategy": self.strategy, "version": self.version,
            "entry_band_micros": [features::SCORING_BAND_MICROS.0, features::SCORING_BAND_MICROS.1],
            "below_training_range": below_training_range(self.price),
            "breakout_track": self.track.snapshot(),
        });
        if let Some(p) = provenance {
            v["flag_provenance"] = p;
        }
        v.to_string()
    }

    /// The `running` log line: the entry and what the rule read.
    fn running_line(&self, date: NaiveDate, e: &running::Entry) -> String {
        json!({
            "kind": "running", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "price": self.price,
            "score": self.score, "reasons": self.reasons, "strategy": self.strategy,
            "version": self.version, "base_low": e.base_low, "gain": e.gain, "req": e.req,
            "dollars5": e.dollars5, "rvol30": e.rvol30,
            "breakout_track": self.track.snapshot(),
        })
        .to_string()
    }

    /// The `run` log line: the entry and the run it came from (`crate::zones::Run`).
    fn run_line(&self, date: NaiveDate, r: &crate::zones::Run) -> String {
        json!({
            "kind": "run", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "price": self.price,
            "score": self.score, "reasons": self.reasons, "strategy": self.strategy,
            "version": self.version, "start_ns": r.start_ns, "start_price": r.start_price,
            "plus20_ns": r.plus20_ns, "early": r.early, "exec_ns": r.exec_ns,
            "breakout_track": self.track.snapshot(),
        })
        .to_string()
    }

    /// The `fast` log line: the entry, its triggering second (epoch s) and what the rule read.
    fn fast_line(&self, date: NaiveDate, sec: i64, e: &fast::FastEntry) -> String {
        json!({
            "kind": "fast", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "price": self.price,
            "score": self.score, "reasons": self.reasons, "strategy": self.strategy,
            "version": self.version, "sec": sec, "secs": e.secs, "held": e.held, "low": e.low,
            "gain": e.gain, "trades": e.trades, "dollars": e.dollars,
            "breakout_track": self.track.snapshot(),
        })
        .to_string()
    }

    fn outcome_line(&self, date: NaiveDate, settled_ns: i64) -> String {
        let m = self.outcome.mark;
        json!({
            "kind": "outcome", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "settled_ns": settled_ns,
            "rocket10": self.hit10(), "rocket30": self.hit30(),
            "start_ns": m.map(|m| m.start_ns), "mark_ns": m.map(|m| m.mark_ns),
            "start_price": m.map(|m| m.start_price),
            "max_gain_pct": self.max_gain_pct().map(round2),
            "max_drawdown_pct": self.max_drawdown_pct().map(round2),
            "partial": self.outcome.partial,
        })
        .to_string()
    }
}

impl Alert {
    /// The 2-hour (`final: false`) or end-of-day (`final: true`) later-move line ([`log`]).
    fn later_line(&self, date: NaiveDate, at_ns: i64, final_: bool) -> String {
        let t = &self.track;
        json!({
            "kind": "later", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "at_ns": at_ns, "final": final_,
            "max_gain_2h_pct": self.max_gain_2h_pct().map(round2),
            "max_drawdown_2h_pct": self.max_drawdown_2h_pct().map(round2),
            "max_gain_session_pct": self.max_gain_session_pct().map(round2),
            "rocket_later": t.later.is_some(),
            "later_start_ns": t.later.map(|m| m.start_ns),
            "later_mark_ns": t.later.map(|m| m.mark_ns),
            "complete_2h": at_ns >= self.at_ns + track::LATER_WINDOW_NS,
            "resumed": t.resumed,
        })
        .to_string()
    }

    fn state_line(&self, date: NaiveDate, tr: &Transition) -> String {
        json!({
            "kind": "state", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns, "at_ns": tr.at_ns,
            "from": tr.from.as_str(), "to": tr.to.as_str(), "price": finite(tr.price),
            "high": finite(tr.high), "vwap": finite(tr.vwap),
            "from_flag_pct": self.track.pct(tr.price).map(round2),
            "from_high_pct": (tr.high > 0.0 && tr.price.is_finite())
                .then(|| round2((tr.price / tr.high - 1.0) * 100.0)),
        })
        .to_string()
    }
}

impl Alert {
    /// The `burst` log line ([`log`]): the alert, its burst facts and the 34 features.
    fn burst_line(&self, date: NaiveDate, per_day: u32, x: &[f64; burst::NF]) -> String {
        let b = self.burst.as_deref();
        let feats: serde_json::Map<String, Value> = burst::FEATS
            .iter()
            .zip(x)
            .map(|(n, v)| (n.to_string(), json!(finite(*v))))
            .collect();
        json!({
            "kind": "burst", "v": 1, "id": self.id, "date": date.to_string(),
            "symbol": &*self.symbol, "alert_ns": self.at_ns,
            "boundary_ns": b.map(|b| b.boundary_ns), "price": self.price,
            "score": self.score, "threshold": self.threshold, "per_day": per_day,
            "entry_band_micros": [burst::BAND.0, burst::BAND.1],
            "below_training_range": below_training_range(self.price),
            "start_ns": b.map(|b| b.start_ns), "start_price": b.and_then(|b| finite(b.start_price)),
            "gain_pct": b.and_then(|b| b.gain_pct).map(round2),
            "move_pct": b.and_then(|b| b.move_pct).map(round2),
            "rate_x": b.map(|b| round2(b.rate_x)), "new_highs": b.map(|b| b.new_highs),
            "sweeps": b.map(|b| b.sweeps), "buy_pct": b.map(|b| round2(b.buy_pct)),
            "reasons": self.reasons, "features": feats,
            "strategy": self.strategy, "version": self.version,
            "breakout_track": self.track.snapshot(),
        })
        .to_string()
    }

    /// The `burst_outcome` log line: CONT10/20/30 and the 30-minute MFE / MAE (protocol §3).
    fn burst_outcome_line(&self, date: NaiveDate, settled_ns: i64) -> Option<String> {
        let o = &self.burst.as_deref()?.outcome;
        let c = o.cont();
        Some(
            json!({
                "kind": "burst_outcome", "v": 1, "id": self.id, "date": date.to_string(),
                "symbol": &*self.symbol, "alert_ns": self.at_ns, "settled_ns": settled_ns,
                "price": o.pa, "cont10": c[0], "cont20": c[1], "cont30": c[2],
                "stopped": o.stopped(), "state": o.state(), "t20_s": o.t20_s(),
                "mfe_pct": finite(o.mfe_pct()).map(round2),
                "mae_pct": finite(o.mae_pct()).map(round2),
                "partial": o.partial,
            })
            .to_string(),
        )
    }
}

/// The end (epoch ns) of the slot `key` on the day starting at `t0` with ordinal `ord`.
fn end_of(t0: i64, ord: u32, key: u32) -> i64 {
    let slot = i64::from(key) - i64::from(features::key_of(ord, 0));
    t0 + (slot + 1) * BAR_NS
}

fn finite(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

/// Schema version of the `alert` line's `flag_provenance` object ([`flag_provenance`]).
pub const FLAG_PROVENANCE_V: u32 = 1;

/// A float for the forward log where a missing value must stay distinguishable from an infinite
/// one: finite → the JSON number (serde_json writes the shortest round-trip form, so the double
/// reads back bit-identical through a correctly rounded parser: Python's `json`, Rust's
/// `str::parse::<f64>`; NOT this workspace's serde_json, built without `float_roundtrip`, which
/// can land 1 ulp off), `NaN` → `"NaN"`, ±∞ → `"Infinity"` / `"-Infinity"`. (The `burst`
/// line's `features` write `null` for all three; this one deliberately does not.)
pub(crate) fn json_f64(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else if x.is_nan() {
        json!("NaN")
    } else if x > 0.0 {
        json!("Infinity")
    } else {
        json!("-Infinity")
    }
}

/// What a Runners strategy flag's decision rested on, for the `alert` line (`flag_provenance`,
/// [`log`] module docs). Observational only: nothing reads it back, and it changes no score,
/// threshold, row, notice or push.
///
/// - `notice_event_id`: the new-row notice's [`Notice::event_id`], the key of its `decision` and
///   `pushed` lines in the notification ledger (`crate::alerts::ledger`).
/// - `bar_age_slots`, `bar_age_s_proxy` (= slots × 15) and `last_traded_bar_end_ns_proxy`
///   ([`Features::bar_age_slots`], [`Features::last_bar_end_ns`]): how old the bar the alert's
///   `price` came from was. 15 s-resolution PROXIES built from bar ends, never print execution
///   times, relative to the NOMINAL barrier end `b.at_ns` (`t0 + (k + 1) × 15 s` for barrier
///   slot `k`), not to the moment the barrier ran or the push went out. A print executed at `e`
///   belongs to slot `j = floor((e - t0) / 15 s)` (`t0` = 04:00 ET of its trading date), so for
///   `age = k - j` every print of that bar has `b.at_ns - e` in
///   `(bar_age_s_proxy, bar_age_s_proxy + 15]` seconds, assuming `event_ts` and `t0` are on
///   the same clock. Wall-clock age at processing is that plus the barrier's processing delay
///   (usually about 1 s on the quotes task's tick; longer after a stall; it can even be
///   negative when the tape runs ahead of the market clock, see [`RocketBoard::tick`]), and at
///   push delivery later still. The bar is the newest slot finalized with an OHLC print: a late
///   OHLC print folded into an older slot does not move it, so the bound is about that bar's
///   prints, not necessarily the latest-executed print.
///   That is also why the notice's `exec_ns` stays unset for a flag: the ledger's
///   `trade_to_board_ms` / `trade_to_expo_ms` must only ever come from real execution times.
/// - `missing_feats`: the research features that were `NaN` ("missing") at the decision, in
///   [`FEATS`] order. What a scorer does with them is its own rule: `precursors-R2` replaces
///   each with its training median, `precursors-R0` fails its gate on any of its three.
/// - `features`: all [`FEATS`] by name, through [`json_f64`].
pub(crate) fn flag_provenance(f: &Features, notice_event_id: &str) -> Value {
    let missing: Vec<&str> = FEATS
        .iter()
        .zip(&f.x)
        .filter(|(_, v)| v.is_nan())
        .map(|(n, _)| *n)
        .collect();
    let features: serde_json::Map<String, Value> = FEATS
        .iter()
        .zip(&f.x)
        .map(|(n, v)| ((*n).to_string(), json_f64(*v)))
        .collect();
    json!({
        "v": FLAG_PROVENANCE_V,
        "notice_event_id": notice_event_id,
        "bar_age_slots": f.bar_age_slots,
        "bar_age_s_proxy": i64::from(f.bar_age_slots) * (BAR_NS / 1_000_000_000),
        "last_traded_bar_end_ns_proxy": f.last_bar_end_ns,
        "missing_feats": missing,
        "features": features,
    })
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A symbol's last price and previous close (dollars), for the panel rows.
pub type Quote = (Option<f64>, Option<f64>);

/// A symbol's micro-pullback levels for its row, from the stock-context engine (the market's
/// `levels_json`), `None` without one.
pub type Levels<'a> = &'a dyn Fn(&str) -> Option<Value>;

/// What one barrier cost, for the logs and the cost test.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    pub elapsed: Duration,
    pub symbols: usize,
    pub scored: usize,
}

pub struct RocketBoard {
    enabled: bool,
    pub(crate) tape: Tape,
    /// Today's crossing lines ([`crossing`]) by symbol: decided once, on the stock's first row
    /// entry (`None` = it had none), shown on its row and restored from the forward log.
    crossings: HashMap<Arc<str>, Option<String>>,
    /// Each row's fire-time bid-ask spread in basis points (`crate::spread`), by row id: set by
    /// the spread stage after the row's notice fired (`Market::set_runner_spread`), shown as the
    /// row's `spread_bp`. Display only; no rule reads it. Not restored after a restart (the ledger
    /// keeps each notice's), so a restored row shows none.
    /// With it, whether too little traded for the stock to be got out of ([`Self::set_spread`]).
    spreads: HashMap<String, (i32, bool)>,
    /// Rows whose notice the spread stage priced and found **no live quote** for
    /// (`Notice::no_quote`, `crate::spread::Priced::NoQuote`), shown as the row's
    /// `no_quote: true` ("No live quote" chip; research v2: 11.5 % GOOD against 21.5 % quoted).
    /// Display only; not restored after a restart, like `spreads`.
    no_quote: HashSet<String>,
    /// Each row's tape mark and trend tag (`crate::tape`, Layer 2 and Layer 1), by row id, set by
    /// the tape job a moment after the row's notice fired (`Market::set_runner_layers`), shown as
    /// the row's `tape` / `trend`. Display only; no rule reads them. Not restored after a restart
    /// (the ledger's `tape` lines keep them).
    layers: HashMap<String, (Option<crate::tape::TapeMark>, Option<crate::tape::TrendTag>)>,
    /// Rows one of whose notices b-good-1 tagged high confidence (`crate::bgood`, 30 s after
    /// the notice), shown as the row's `confidence: "high"`. Sticky for the day: a later notice
    /// of the row that was not tagged does not take it back. Display only; not restored after a
    /// restart (the ledger keeps every tag).
    confident: HashSet<String>,
    /// Rows whose latest judged notice was spiking (`crate::alerts::spike`), shown as the row's
    /// `spike: true` ("Spiking: likely near the top, wait for a pullback"). Not sticky: the
    /// row's next notice that is not spiking (the pullback after the collapse) clears it.
    /// Display only; not restored after a restart (the ledger keeps every verdict).
    spiking: HashSet<String>,
    scorer: Arc<dyn RocketScorer>,
    policy: Policy,
    date: Option<NaiveDate>,
    t0: i64,
    ord: u32,
    processed: u32,
    alerts: Vec<Alert>,
    /// Lookup only the rows of a printing symbol; ingestion never scans all alerts.
    track_symbols: HashMap<Arc<str>, Vec<usize>>,
    admission: u64,
    /// Actual caller clock at this decision, distinct from an advanced barrier label.
    decision_ns: i64,
    last_alert: HashMap<Arc<str>, i64>,
    block: Option<i64>,
    block_max: HashMap<Arc<str>, f64>,
    /// The day's largest finished block maxima (at most `budget`).
    top: Vec<f64>,
    priors: Vec<(NaiveDate, String, String, f64)>,
    days: Vec<DaySummary>,
    day_written: bool,
    threshold: f64,
    pending: Vec<(NaiveDate, String)>,
    revision: u64,
    last_cost: Option<Cost>,
    /// Symbols with a trading halt in force (`chart.halt`, [`RocketBoard::set_halted`]).
    halted: HashSet<String>,
    resumed_at: HashMap<String, i64>,
    /// The flagged symbols (with their first flag time) last handed to the stock-context engine
    /// ([`RocketBoard::take_watch`]).
    watch_sent: Vec<(String, i64)>,
    /// New flags and breakouts since the last [`RocketBoard::take_notices`].
    notices: Vec<Notice>,
    /// Buying bursts ([`burst`]): live market only (`RocketBoard::enable_burst`).
    burst: Option<burst::BurstDetector>,
    /// N1 "early leg", the SHADOW detector (`crate::n1_live`): live market only
    /// ([`RocketBoard::enable_n1`], `N1_LIVE`). It reads the board's prints and clock and only
    /// adds its own notices; nothing on the board depends on it.
    n1: Option<crate::n1_live::N1Live>,
    /// ec-1 "early climb" (`crate::early_climb`): both markets ([`RocketBoard::enable_early_climb`],
    /// `EARLY_CLIMB`). It reads the board's prints and clock and only adds its own notices.
    early_climb: Option<crate::early_climb::EarlyClimb>,
    /// Engine A T2-c4's F1u detector, HALT add-on and POST<1 prune (`crate::c4_live`): live
    /// market only ([`RocketBoard::enable_c4`], `C4_LIVE`).
    c4: Option<crate::c4_live::F1uLive>,
    /// Research v2 x-halt-1 "resumed up" (`crate::xhalt_live`): live market only
    /// ([`RocketBoard::enable_xhalt`], `XHALT_LIVE`). It reads the board's prints, halts and
    /// clock and only adds its own notices.
    xhalt: Option<crate::xhalt_live::XHaltLive>,
    /// Research v2's x-float-1 (`crate::xfloat_live`): live market only
    /// ([`RocketBoard::enable_xfloat`], `XFLOAT_LIVE`). It reads the board's prints and clock, the
    /// float and previous close the market hands [`RocketBoard::xfloat_tick`], and only adds its
    /// own notices.
    xfloat: Option<crate::xfloat_live::XFloatLive>,
    /// The v2 finalists x-gap-1 and x-ctx-1 (`crate::gap_ctx`): live market only
    /// ([`RocketBoard::enable_gap_ctx`], `GAP_CTX_LIVE`). Like N1 it reads the board's prints
    /// and clock and only adds its own notices.
    gap_ctx: Option<crate::gap_ctx::GapCtxLive>,
    /// The pre-open Watch card (`crate::prewatch`): live market only
    /// ([`RocketBoard::enable_prewatch`], `PREWATCH`). Reads the board's prints and the x-gap facts
    /// table; sends nothing to the alerts task.
    prewatch: crate::prewatch::WatchBoard,
    /// The v2 rework-2 finalists rw2-vwapr-1 and rw2-level-1 (`crate::rw2_live`): live market
    /// only ([`RocketBoard::enable_rw2`], `RW2_LIVE`). Like x-gap-1 it reads the board's prints
    /// and clock and only adds its own notices.
    rw2: Option<crate::rw2_live::Rw2Live>,
    /// research v2 b-good (`crate::bgood`): b-good-2's picks (its own notices) and b-good-1's
    /// tags (requests the market hands the confidence stage). Live market only
    /// ([`RocketBoard::enable_bgood`], `BGOOD_LIVE`); nothing on the board depends on it.
    bgood: Option<crate::bgood::BGoodLive>,
    /// The running entry's facts for `running_facts_date` ([`running::facts`]), and the date
    /// whose facts the market should load (once per date).
    running_facts: HashMap<String, running::Fact>,
    running_facts_date: Option<NaiveDate>,
    running_facts_wanted: Option<NaiveDate>,
    /// The volume-shelf module's +20 % runs not made into rows yet ([`RocketBoard::add_runs`]).
    runs: Vec<(Arc<str>, crate::zones::Run)>,
    /// Volume-shelf entries (`crate::zones::ZoneBoard::take_shelf_entries`) not read yet: a
    /// Runners stock's one is a [`NoticeKind::Shelf`] notice at the next tick.
    shelves: Vec<(Arc<str>, crate::zones::Event)>,
    /// Fast move ([`fast`]): each symbol's 1 s tape (created on its first print in
    /// [`FAST_WIDE_BAND`], dropped at the day roll).
    fast: HashMap<Arc<str>, FastSym>,
    /// `(second, symbol)` on each symbol's first print of a second, oldest first: the symbols
    /// the tick reads (printed in the 2 s before the second read).
    fast_touched: VecDeque<(i64, Arc<str>)>,
    /// The last second the fast rule was read for.
    fast_read: i64,
    /// The market-wide trade-report batch detector ([`fast::batch`]); unused with
    /// `FAST_BATCH_FILTER=off`.
    trf: fast::batch::BatchDetector,
}

/// A symbol's fast-move state ([`fast`]).
#[derive(Debug)]
struct FastSym {
    name: Arc<str>,
    tape: fast::FastTape,
    /// The same tape without the trade-report batch prints ([`fast::batch`]); `None` with
    /// `FAST_BATCH_FILTER=off`.
    filtered: Option<fast::FastTape>,
    /// The second of its newest print, the last second read, and the last fire (epoch ns) of
    /// the unfiltered and the filtered tape (each variant keeps its own refractory).
    printed: i64,
    read: i64,
    fired_ns: Option<i64>,
    filtered_fired_ns: Option<i64>,
}

/// The `fast_shadow` log line (`FAST_BATCH_FILTER` shadow or on): one variant's fast fire, so the
/// filter can be scored on live sessions. `alerting`: this variant's fire is the one that made the
/// row or follow-up; `in_batch`: a trade-report batch window was open; `other_fired_sec`: the
/// second the other variant last fired for this symbol (within the refractory it is the same move,
/// later lines of the other variant point back here).
#[allow(clippy::too_many_arguments)]
fn fast_shadow_line(
    date: NaiveDate,
    symbol: &str,
    sec: i64,
    variant: &str,
    alerting: bool,
    in_batch: bool,
    e: &fast::FastEntry,
    other_fired_sec: Option<i64>,
) -> String {
    json!({
        "kind": "fast_shadow", "v": 1, "date": date.to_string(), "symbol": symbol,
        "sec": sec, "variant": variant, "alerting": alerting, "in_batch": in_batch,
        "price": e.price, "secs": e.secs, "held": e.held, "low": e.low, "gain": e.gain,
        "trades": e.trades, "dollars": e.dollars, "other_fired_sec": other_fired_sec,
    })
    .to_string()
}

/// The `trf_batch` log line: one closed trade-report batch window ([`fast::batch`]), once.
fn trf_batch_line(date: NaiveDate, w: &fast::batch::Window) -> String {
    json!({
        "kind": "trf_batch", "v": 1, "date": date.to_string(),
        "start_ns": w.start_sec * SEC_NS, "end_ns": w.end_sec * SEC_NS,
        "form_t_prints": w.form_t, "d_prints": w.all_d, "reason": w.reason,
    })
    .to_string()
}

/// Prices a fast-move tape starts at (wider than the rule's band, like the 15 s tape's, so a
/// stock coming into the band already has its minute).
const FAST_WIDE_BAND: (f64, f64) = (0.05, 30.0);
/// A bound on the touched queue when nobody ticks (a board fed without a market).
const FAST_TOUCHED_MAX: usize = 100_000;
const SEC_NS: i64 = 1_000_000_000;

/// The panel's keep order when a day has more than [`ROWS`] rows: rows in an active momentum
/// state (`breaking_out`, `running`, `pullback`) first, then the quiet ones, `fading` last;
/// newest first inside each.
fn row_rank(state: MState) -> u8 {
    match state {
        MState::BreakingOut | MState::Running | MState::Pullback => 0,
        MState::Fading => 2,
        _ => 1,
    }
}

impl RocketBoard {
    fn push_alert(&mut self, alert: Alert) {
        self.track_symbols
            .entry(alert.symbol.clone())
            .or_default()
            .push(self.alerts.len());
        self.alerts.push(alert);
    }

    fn new_track(&self, symbol: &str, at: i64, price: f64, original: Option<i64>) -> Track {
        let slot = (self.decision_ns - self.t0)
            .div_euclid(BAR_NS)
            .clamp(0, NSLOT - 1);
        let checked = features::key_of(self.ord, slot).saturating_sub(1);
        Track::new(at, price).with_exact(
            original,
            self.decision_ns,
            self.admission,
            checked,
            self.tape
                .sym(symbol)
                .is_some_and(|s| s.latest_ohlc_exec_ns > self.decision_ns),
        )
    }

    fn track_trade(&mut self, t: &market_events::Trade, counted: crate::quotes::Counted) {
        if !counted.ohlc {
            return;
        }
        self.admission = self.admission.saturating_add(1);
        let Some(session) = t.session else {
            return;
        };
        if Some(session.date) != self.date
            || session.kind == market_events::session::SessionKind::Overnight
        {
            return;
        }
        let slot = (t.event_ts.0 - self.t0).div_euclid(BAR_NS);
        if !(0..NSLOT).contains(&slot) {
            return;
        }
        let key = features::key_of(self.ord, slot);
        if let Some(indices) = self.track_symbols.get(t.symbol.as_str()) {
            for &i in indices {
                if let Some(exact) = &mut self.alerts[i].track.exact {
                    exact.observe(key, breakout::Print::from_trade(t, self.admission));
                }
            }
        }
    }

    pub fn new(enabled: bool, scorer: Arc<dyn RocketScorer>, policy: Policy) -> Self {
        RocketBoard {
            enabled,
            tape: Tape::default(),
            crossings: HashMap::new(),
            spreads: HashMap::new(),
            no_quote: HashSet::new(),
            layers: HashMap::new(),
            confident: HashSet::new(),
            spiking: HashSet::new(),
            scorer,
            policy,
            date: None,
            t0: 0,
            ord: 0,
            processed: 0,
            alerts: Vec::new(),
            track_symbols: HashMap::new(),
            admission: 0,
            decision_ns: 0,
            last_alert: HashMap::new(),
            block: None,
            block_max: HashMap::new(),
            top: Vec::new(),
            priors: Vec::new(),
            days: Vec::new(),
            day_written: false,
            threshold: f64::INFINITY,
            pending: Vec::new(),
            revision: 0,
            last_cost: None,
            halted: HashSet::new(),
            resumed_at: HashMap::new(),
            watch_sent: Vec::new(),
            notices: Vec::new(),
            burst: None,
            n1: None,
            early_climb: None,
            c4: None,
            xhalt: None,
            xfloat: None,
            gap_ctx: None,
            prewatch: crate::prewatch::WatchBoard::new(),
            rw2: None,
            bgood: None,
            running_facts: HashMap::new(),
            running_facts_date: None,
            running_facts_wanted: None,
            runs: Vec::new(),
            shelves: Vec::new(),
            fast: HashMap::new(),
            fast_touched: VecDeque::new(),
            fast_read: i64::MIN,
            trf: fast::batch::BatchDetector::default(),
        }
    }

    /// The volume-shelf module's +20 % runs (`crate::zones::ZoneBoard::take_entries`), made into
    /// "Run +20%" rows ([`run`]) at the next [`RocketBoard::tick`]. The market hands them over
    /// under the core lock right before the tick, so a row appears with its mark slot's decision.
    /// The volume-shelf module's new `in_shelf` entries (`crate::zones::ZoneBoard::take_shelf_entries`),
    /// read at the next [`RocketBoard::tick`]: a stock with a Runners row gets a
    /// [`NoticeKind::Shelf`] notice, any other stock nothing (the push is about Runners stocks).
    pub fn add_shelf_entries(&mut self, entries: Vec<(Arc<str>, crate::zones::Event)>) {
        if !self.enabled {
            return;
        }
        self.shelves.extend(entries);
        let over = self.shelves.len().saturating_sub(1024);
        self.shelves.drain(..over);
    }

    pub fn add_runs(&mut self, runs: Vec<(Arc<str>, crate::zones::Run)>) {
        if !self.enabled {
            return;
        }
        self.runs.extend(runs);
        let over = self.runs.len().saturating_sub(4096);
        self.runs.drain(..over);
    }

    /// The trading date whose running facts ([`running::facts`]) the market should load.
    pub fn take_running_facts_request(&mut self) -> Option<NaiveDate> {
        self.running_facts_wanted.take()
    }

    /// Installs a trading date's running facts.
    pub fn set_running_facts(&mut self, date: NaiveDate, facts: HashMap<String, running::Fact>) {
        if self.date.is_none_or(|d| d == date) {
            self.running_facts = facts;
            self.running_facts_date = Some(date);
        }
    }

    /// What the board holds, for the memory report (`Market::memory_report`): rows, 15 s tape
    /// symbols, fast-move tapes and the bytes those tapes hold (estimate), running facts.
    pub fn cost(&self) -> Value {
        let fast_bytes = self.fast.capacity() * (std::mem::size_of::<(Arc<str>, FastSym)>() + 8)
            + self.fast.len() * fast::FastTape::heap_bytes()
            + self.fast_touched.capacity() * std::mem::size_of::<(i64, Arc<str>)>();
        json!({
            "alerts": self.alerts.len(),
            "tape_symbols": self.tape.syms.len(),
            "fast_tapes": self.fast.len(),
            "fast_touched": self.fast_touched.len(),
            "fast_bytes": fast_bytes,
            "running_facts": self.running_facts.len(),
            "pending_log": self.pending.len(),
            "n1": self.n1.as_ref().map(|n| n.cost()),
            "f1u": self.c4.as_ref().map(|n| n.cost()),
            "x_halt": self.xhalt.as_ref().map(|n| n.cost()),
            "xfloat": self.xfloat.as_ref().map(|n| n.cost()),
            "gap_ctx": self.gap_ctx.as_ref().map(|n| n.cost()),
            "rw2": self.rw2.as_ref().map(|n| n.cost()),
            "bgood": self.bgood.as_ref().map(|n| n.cost()),
        })
    }

    /// Read-only startup/adoption counters, also exposed through the market's history status.
    pub fn readiness(&self) -> Value {
        let unrestored = self.tape.syms.iter().filter(|s| s.unrestored).count();
        let unavailable = self.tape.syms.iter().filter(|s| s.unavailable).count();
        let withheld = self
            .tape
            .syms
            .iter()
            .filter(|s| s.unrestored || s.unavailable)
            .count();
        json!({
            "symbols": self.tape.syms.len(), "unrestored": unrestored,
            "unavailable": unavailable, "withheld": withheld,
            "running_facts_ready": self.date.is_some() && self.running_facts_date == self.date,
        })
    }

    /// Called atomically with the engine/quote/pressure adoption, never from the ingest.
    pub(crate) fn adopt_tape(
        &mut self,
        symbol: &str,
        other: &Tape,
        unavailable: bool,
        date: NaiveDate,
    ) {
        self.tape.adopt(symbol, other, unavailable.then_some(date));
        if let Some(indices) = self.track_symbols.get(symbol) {
            for &i in indices {
                if let Some(e) = &mut self.alerts[i].track.exact
                    && e.restored
                    && !e.complete
                {
                    e.rebuild_ready = !unavailable;
                    if unavailable {
                        e.unknown_reason = Some("authoritative_history_incomplete".into());
                    }
                }
            }
        }
        // No provisional score may survive to become a later adaptive block maximum.
        self.block_max.remove(symbol);
    }

    /// Turns on the buying-burst detector ([`burst`]) with `policy` (a no-op when the board or
    /// `BURST_ALERTS` is off). Only the live market calls this: a replay never alerts on bursts.
    pub fn enable_burst(&mut self, policy: burst::BurstPolicy) {
        if self.enabled && policy.enabled {
            self.burst = Some(burst::BurstDetector::new(policy));
        }
    }

    pub fn burst(&self) -> Option<&burst::BurstDetector> {
        self.burst.as_ref()
    }

    /// The trading date whose ADV30 the burst detector wants loaded (once per date).
    pub fn take_burst_adv_request(&mut self) -> Option<NaiveDate> {
        self.burst.as_mut()?.take_adv_request()
    }

    pub fn set_burst_adv(&mut self, date: NaiveDate, adv: HashMap<String, f64>) {
        if let Some(b) = self.burst.as_mut() {
            b.set_adv(date, adv);
        }
    }

    /// Turns on the N1 shadow detector ([`crate::n1_live`]); a no-op on a disabled board. Only
    /// the live market calls this (`N1_LIVE`, on by default): a replay never alerts on it.
    pub fn enable_n1(&mut self) {
        if self.enabled {
            self.n1 = Some(crate::n1_live::N1Live::new());
        }
    }

    pub fn n1(&self) -> Option<&crate::n1_live::N1Live> {
        self.n1.as_ref()
    }

    /// Turns on Engine A T2-c4's additions ([`crate::c4_live`]); a no-op on a disabled board.
    /// Only the live market calls this (`C4_LIVE`, on by default).
    pub fn enable_c4(&mut self) {
        if self.enabled {
            self.c4 = Some(crate::c4_live::F1uLive::new());
        }
    }

    pub fn c4(&self) -> Option<&crate::c4_live::F1uLive> {
        self.c4.as_ref()
    }

    /// Turns on the v2 finalists x-gap-1 / x-ctx-1 ([`crate::gap_ctx`]); a no-op on a disabled
    /// board. Only the live market calls this (`GAP_CTX_LIVE`, on by default).
    pub fn enable_gap_ctx(&mut self) {
        if self.enabled {
            self.gap_ctx = Some(crate::gap_ctx::GapCtxLive::new());
        }
    }

    /// Turns on the pre-open Watch card ([`crate::prewatch`]); a no-op on a disabled board or
    /// without x-gap's facts table (which carries P5).
    pub fn enable_prewatch(&mut self) {
        if self.enabled && self.gap_ctx.is_some() {
            self.prewatch.enable();
        }
    }

    pub fn prewatch(&self) -> &crate::prewatch::WatchBoard {
        &self.prewatch
    }

    /// Checks the Watch card's stocks that printed since the last tick: `float` and `c1` from the
    /// market (the stock-context engine and the quote board), P5 and a fallback C1 from the x-gap
    /// facts table of the same trading date. Returns a `prewatch.snapshot` when a card changed.
    pub fn prewatch_tick(
        &mut self,
        now: i64,
        float_source: bool,
        mut market: impl FnMut(&str) -> (Option<f64>, Option<f64>),
    ) -> Option<String> {
        if !self.prewatch.enabled() {
            return None;
        }
        let gap_ctx = self.gap_ctx.as_ref();
        self.prewatch.tick(now, float_source, |s| {
            let (float, c1) = market(s);
            let facts = gap_ctx.and_then(|g| g.facts(s));
            crate::prewatch::Inputs {
                float,
                c1: c1.or_else(|| facts.and_then(|f| f.c1)),
                big_day: facts
                    .and_then(|f| f.big_day)
                    .and_then(|(d, run)| Some((crate::prewatch::date_of_day_num(d)?, run))),
            }
        });
        self.prewatch.take_update()
    }

    pub fn gap_ctx(&self) -> Option<&crate::gap_ctx::GapCtxLive> {
        self.gap_ctx.as_ref()
    }

    /// The trading date whose x-gap / x-ctx table the market should load (once per date).
    pub fn take_gap_ctx_request(&mut self) -> Option<NaiveDate> {
        self.gap_ctx.as_mut()?.take_table_request()
    }

    pub fn set_gap_ctx_table(&mut self, table: crate::gap_ctx::Table) {
        if let Some(n) = self.gap_ctx.as_mut() {
            n.set_table(table);
        }
    }

    /// The finished session's time-of-day file for the market to write (`crate::gap_ctx`).
    pub fn take_gap_ctx_tod(&mut self) -> Option<(NaiveDate, Value)> {
        self.gap_ctx.as_mut()?.take_tod()
    }

    /// Turns on the v2 rework-2 finalists rw2-vwapr-1 / rw2-level-1 ([`crate::rw2_live`]); a
    /// no-op on a disabled board. Only the live market calls this (`RW2_LIVE`, on by default).
    pub fn enable_rw2(&mut self) {
        if self.enabled {
            self.rw2 = Some(crate::rw2_live::Rw2Live::new());
        }
    }

    pub fn rw2(&self) -> Option<&crate::rw2_live::Rw2Live> {
        self.rw2.as_ref()
    }

    /// The trading date whose rw2 table the market should load (once per date).
    pub fn take_rw2_request(&mut self) -> Option<NaiveDate> {
        self.rw2.as_mut()?.take_table_request()
    }

    pub fn set_rw2_table(&mut self, table: crate::rw2_live::Table) {
        if let Some(n) = self.rw2.as_mut() {
            n.set_table(table);
        }
    }

    /// The finished session's HI20 presence file for the market to write (`crate::rw2_live`).
    pub fn take_rw2_member(&mut self) -> Option<(NaiveDate, Value)> {
        self.rw2.as_mut()?.take_member()
    }

    /// Turns on ec-1 ([`crate::early_climb`]); a no-op on a disabled board. Both markets.
    pub fn enable_early_climb(&mut self) {
        if self.enabled {
            self.early_climb = Some(crate::early_climb::EarlyClimb::new());
        }
    }

    /// The facts table a board before this one read (a replay's seek), for ec-1 only.
    pub fn keep_early_climb_facts(&mut self, table: Arc<crate::n1_live::FactsTable>) {
        if let Some(n) = self.early_climb.as_mut() {
            n.set_facts(table);
        }
    }

    pub fn early_climb_on(&self) -> bool {
        self.early_climb.is_some()
    }

    /// Turns on research v2's x-halt-1 ([`crate::xhalt_live`]); a no-op on a disabled board.
    /// Only the live market calls this (`XHALT_LIVE`, on by default).
    pub fn enable_xhalt(&mut self) {
        if self.enabled {
            self.xhalt = Some(crate::xhalt_live::XHaltLive::new());
        }
    }

    pub fn xhalt(&self) -> Option<&crate::xhalt_live::XHaltLive> {
        self.xhalt.as_ref()
    }

    /// Turns on research v2's x-float-1 ([`crate::xfloat_live`]); a no-op on a disabled board.
    /// Only the live market calls this (`XFLOAT_LIVE`, on by default).
    pub fn enable_xfloat(&mut self) {
        if self.enabled {
            self.xfloat = Some(crate::xfloat_live::XFloatLive::new());
        }
    }

    pub fn xfloat(&self) -> Option<&crate::xfloat_live::XFloatLive> {
        self.xfloat.as_ref()
    }

    /// x-float-1 decides on the clock (each bar 50 ms after it ends), against the float and
    /// previous close `inputs` gives for a symbol with a bar due (`crate::xfloat_live::inputs`).
    /// Apart from [`RocketBoard::tick`] because those come from the stock-context engine and the
    /// quote board, which the board does not own; the market calls it right after the tick.
    pub fn xfloat_tick(&mut self, now: i64, inputs: impl Fn(&str) -> crate::xfloat_live::Inputs) {
        if !self.enabled {
            return;
        }
        if let Some(n) = self.xfloat.as_mut() {
            n.tick(now, inputs);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
    }

    /// Turns on research v2 b-good ([`crate::bgood`]); a no-op on a disabled board. Only the live
    /// market calls this (`BGOOD_LIVE`, on by default).
    pub fn enable_bgood(&mut self) {
        if self.enabled {
            self.bgood = Some(crate::bgood::BGoodLive::new());
        }
    }

    pub fn bgood(&self) -> Option<&crate::bgood::BGoodLive> {
        self.bgood.as_ref()
    }

    /// The notices the market is offering, for b-good's alert context and b-good-1's tags
    /// ([`crate::bgood::BGoodLive::record_alert`]).
    pub fn bgood_record(&mut self, notices: &[Notice]) {
        if let Some(b) = self.bgood.as_mut() {
            for n in notices {
                b.record_alert(n);
            }
        }
    }

    /// b-good-1 tags due for their quotes, the date whose b-good inputs to load, and a finished
    /// day's time-of-day file: what the market takes after each tick.
    pub fn take_bgood_work(
        &mut self,
    ) -> (
        Vec<crate::bgood::TagRequest>,
        Option<NaiveDate>,
        Option<crate::bgood::TodDay>,
    ) {
        match self.bgood.as_mut() {
            Some(b) => (
                b.take_tag_requests(),
                b.take_inputs_request(),
                b.take_tod_day(),
            ),
            None => (Vec::new(), None, None),
        }
    }

    /// The AI panel's work after a tick (`crate::bgood::BGoodLive::take_ai_work`).
    pub fn take_ai_work(&mut self, want_frame: bool) -> crate::bgood::AiWork {
        match self.bgood.as_mut() {
            Some(b) => b.take_ai_work(want_frame),
            None => crate::bgood::AiWork::default(),
        }
    }

    /// The AI panel's track record, read off the lock.
    pub fn set_ai_history(&mut self, h: crate::ai::panel::History) {
        if let Some(b) = self.bgood.as_mut() {
            b.set_ai_history(h);
        }
    }

    pub fn set_bgood_inputs(&mut self, inputs: crate::bgood::Inputs) {
        if let Some(b) = self.bgood.as_mut() {
            b.set_inputs(inputs);
        }
    }

    /// The trading date whose N1 / F1u / x-halt-1 / x-float-1 facts the market should load (once
    /// per date; they share one table: x-halt-1 its C1 and types, x-float-1 its types).
    pub fn take_n1_facts_request(&mut self) -> Option<NaiveDate> {
        let a = self.n1.as_mut().and_then(|n| n.take_facts_request());
        let b = self.c4.as_mut().and_then(|n| n.take_facts_request());
        let c = self.xhalt.as_mut().and_then(|n| n.take_facts_request());
        let d = self.xfloat.as_mut().and_then(|n| n.take_facts_request());
        let e = self
            .early_climb
            .as_mut()
            .and_then(|n| n.take_facts_request());
        a.or(b).or(c).or(d).or(e)
    }

    pub fn set_n1_facts(&mut self, table: Arc<crate::n1_live::FactsTable>) {
        if let Some(n) = self.early_climb.as_mut() {
            n.set_facts(table.clone());
        }
        if let Some(n) = self.n1.as_mut() {
            n.set_facts_shared(table.clone());
        }
        if let Some(n) = self.xfloat.as_mut() {
            n.set_facts(table.clone());
        }
        if let Some(n) = self.c4.as_mut() {
            n.set_facts(table.clone());
        }
        if let Some(n) = self.xhalt.as_mut() {
            n.set_facts(table);
        }
    }

    /// A halt started or resumed (`chart.halt`), for F1u's halt rules and x-halt-1 (which types
    /// the halt by `reason`, the feed's own code).
    pub fn apply_halt_span(
        &mut self,
        symbol: &str,
        start_ns: i64,
        end_ns: Option<i64>,
        reason: &str,
    ) {
        if let Some(n) = self.c4.as_mut() {
            n.apply_halt(symbol, start_ns, end_ns);
        }
        if let Some(n) = self.xhalt.as_mut() {
            n.apply_halt(symbol, start_ns, end_ns, reason);
        }
    }

    /// T2-c4's HALT add-on for a Halt watcher gauge notice (`crate::c4_live::halt_addon`).
    pub fn halt_addon(&self, n: &Notice) -> Option<Notice> {
        self.c4.as_ref()?.halt_addon(n)
    }

    /// A restart's history load: the detector to rebuild one symbol's day in, when bursts are
    /// on (`burst` module docs, "After a restart").
    pub fn burst_rebuilder(&self) -> Option<burst::BurstDetector> {
        self.burst
            .as_ref()
            .map(|_| burst::BurstDetector::rebuilder())
    }

    /// Adopts a symbol's rebuilt burst state ([`burst::BurstDetector::adopt`]).
    pub fn adopt_burst(&mut self, symbol: &str, rebuilt: burst::BurstDetector, now: i64) {
        if let Some(b) = self.burst.as_mut() {
            b.adopt(symbol, rebuilt, now);
        }
    }

    /// Whether a print of a symbol not loaded yet needs its history for bursts: the detector
    /// does not gate a symbol before its day is rebuilt, so one printing in its band must not
    /// wait for the background preload.
    pub fn burst_wants_history(&self, t: &market_events::Trade) -> bool {
        self.enabled && self.burst.is_some() && burst::in_wide_band(t.price.micros())
    }

    fn runners(&self) -> impl Iterator<Item = &Alert> {
        self.alerts.iter().filter(|a| a.kind == AlertKind::Runner)
    }

    /// Off: takes no prints, ticks nothing.
    pub fn disabled() -> Self {
        Self::new(false, Arc::new(PlaceholderB2), Policy::default())
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    pub fn last_cost(&self) -> Option<Cost> {
        self.last_cost
    }

    /// Changes whenever an alert or an outcome does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The market clock of the last [`RocketBoard::tick`] (0 before the first), for the market's
    /// tests of when the board decides.
    #[cfg(test)]
    pub(crate) fn decision_ns(&self) -> i64 {
        self.decision_ns
    }

    /// The effective threshold mode.
    pub fn mode(&self) -> Threshold {
        match self.policy.threshold {
            Some(t) => t,
            None => match self.scorer.fixed_threshold() {
                Some(x) => Threshold::Fixed(x),
                None => Threshold::Budget,
            },
        }
    }

    fn cap(&self) -> usize {
        let n = self.policy.budget as usize;
        match self.mode() {
            Threshold::Budget => n,
            Threshold::Fixed(_) => (5 * n).max(50),
        }
        .min(MAX_ALERTS_PER_DAY)
    }

    /// One print with the chart engine's verdict ([`features::Tape::apply_trade`]). O(1).
    pub fn apply_trade(&mut self, t: &market_events::Trade, counted: crate::quotes::Counted) {
        if self.enabled {
            self.tape.apply_trade(t, counted);
            self.track_trade(t, counted);
            if let Some(b) = self.burst.as_mut() {
                b.apply_trade(t, counted);
            }
            self.fast_apply(t, counted);
            if let Some(n) = self.n1.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.early_climb.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.c4.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.xhalt.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.xfloat.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.gap_ctx.as_mut() {
                n.apply_trade(t, counted);
            }
            self.prewatch.apply_trade(t, counted);
            if let Some(n) = self.rw2.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.bgood.as_mut() {
                n.apply_trade(t, counted);
            }
        }
    }

    /// One print into its symbol's fast-move tape ([`fast`]). O(1): two map lookups, a ring
    /// slot, and a queue push on the symbol's first print of a second.
    fn fast_apply(&mut self, t: &market_events::Trade, counted: crate::quotes::Counted) {
        if !self.policy.fast {
            return;
        }
        // Every print, whatever its session, band or verdict: the detector reads the market's
        // venue-D traffic as a whole.
        let filtered = self.policy.fast_batch != FastBatch::Off;
        let batch_print = filtered && self.trf.observe(t.event_ts.0, &t.exchange, &t.conditions);
        if !counted.ohlc && !counted.volume {
            return;
        }
        let Some(session) = t.session else { return };
        if session.kind == market_events::session::SessionKind::Overnight {
            return;
        }
        let price = t.price.to_f64();
        if !self.fast.contains_key(t.symbol.as_str()) {
            if !(FAST_WIDE_BAND.0..=FAST_WIDE_BAND.1).contains(&price) {
                return;
            }
            let name: Arc<str> = Arc::from(t.symbol.as_str());
            self.fast.insert(
                name.clone(),
                FastSym {
                    name,
                    tape: fast::FastTape::default(),
                    filtered: filtered.then(fast::FastTape::default),
                    printed: i64::MIN,
                    read: i64::MIN,
                    fired_ns: None,
                    filtered_fired_ns: None,
                },
            );
        }
        let Some(s) = self.fast.get_mut(t.symbol.as_str()) else {
            return;
        };
        let ts = t.event_ts.0;
        s.tape
            .apply(ts, price, t.size, counted.ohlc, counted.volume);
        if !batch_print && let Some(f) = s.filtered.as_mut() {
            f.apply(ts, price, t.size, counted.ohlc, counted.volume);
        }
        let sec = ts.div_euclid(SEC_NS);
        if sec > s.printed {
            s.printed = sec;
            self.fast_touched.push_back((sec, s.name.clone()));
            if self.fast_touched.len() > FAST_TOUCHED_MAX {
                self.fast_touched.pop_front();
            }
        }
    }

    /// A print of a symbol whose history is not loaded yet (`crate::history::hold_unloaded`):
    /// precursor/running scoring waits for adoption; the independent fast path needs no history.
    pub fn apply_unrestored_trade(
        &mut self,
        t: &market_events::Trade,
        counted: crate::quotes::Counted,
    ) {
        if self.enabled {
            self.tape.apply_unrestored_trade(t, counted);
            self.track_trade(t, counted);
            if let Some(b) = self.burst.as_mut() {
                b.apply_trade_unrestored(t, counted);
            }
            // Provisional like the rest; the fast tape needs no history (module docs, [`fast`]).
            self.fast_apply(t, counted);
            // N1 too (only after a restart, a day it never notifies: crate::n1_live).
            if let Some(n) = self.n1.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.early_climb.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.c4.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.xhalt.as_mut() {
                n.apply_trade(t, counted);
            }
            if let Some(n) = self.gap_ctx.as_mut() {
                n.apply_trade(t, counted);
            }
            self.prewatch.apply_trade(t, counted);
            if let Some(n) = self.rw2.as_mut() {
                n.apply_trade(t, counted);
            }
            // b-good likewise (a day started mid-session never sends: crate::bgood).
            if let Some(n) = self.bgood.as_mut() {
                n.apply_trade(t, counted);
            }
        }
    }

    /// A trading halt started (`true`) or ended for `symbol` (the chart engine's `chart.halt`).
    pub fn set_halted(&mut self, symbol: &str, halted: bool, resumed_at: Option<i64>) {
        if !self.enabled {
            return;
        }
        let changed = if halted {
            self.halted.insert(symbol.to_string())
        } else {
            self.halted.remove(symbol)
        };
        if let Some(at) = resumed_at {
            self.resumed_at
                .entry(symbol.to_string())
                .and_modify(|t| *t = (*t).max(at))
                .or_insert(at);
        }
        if changed && self.alerts.iter().any(|a| &*a.symbol == symbol) {
            self.revision += 1;
        }
    }

    /// Whether a trading halt is in force for `symbol` (any symbol, not only flagged ones).
    pub fn is_halted(&self, symbol: &str) -> bool {
        self.halted.contains(symbol)
    }

    /// `symbol`'s Runners context today for the Favorites panel (crate::favorites): its first
    /// entry (path and time, ms), its latest, how many paths fired, and the latest row's shown
    /// momentum state at `last`. `None` when no Runners path flagged it today.
    pub fn symbol_context(&self, symbol: &str, last: Option<f64>) -> Option<Value> {
        let mut mine = self.alerts.iter().filter(|a| &*a.symbol == symbol);
        let first = mine.next()?;
        let (mut earliest, mut latest, mut entries) = (first, first, 1 + first.also.len());
        for a in mine {
            entries += 1 + a.also.len();
            if a.at_ns < earliest.at_ns {
                earliest = a;
            }
            if a.at_ns > latest.at_ns {
                latest = a;
            }
        }
        let live = last.filter(|p| p.is_finite() && *p > 0.0);
        let (state, _) = latest.track.shown(live, self.halted.contains(symbol));
        Some(json!({
            "kind": earliest.kind.as_str(),
            "at": earliest.at_ns / 1_000_000,
            "latest_kind": latest.kind.as_str(),
            "latest_at": latest.at_ns / 1_000_000,
            "entries": entries,
            "state": state.as_str(),
        }))
    }

    fn admission_ready(&self, symbol: &str, b: &Barrier) -> bool {
        !self.halted.contains(symbol)
            && self
                .resumed_at
                .get(symbol)
                .is_none_or(|resume| b.at_ns - BAR_NS >= *resume)
    }

    /// Today's flagged symbols when they changed since the last call (sorted, deduplicated), each
    /// with the time of its first row today: what the stock-context engine runs the micro-pullback
    /// for (`stock_context::Engine::set_watched`), and when the pullback notices' 30-minute window
    /// starts (`crate::cue_notices`). The time is the row's own, which the forward log restores
    /// after a restart; stamping it with the clock of the tick that first saw the row (as before)
    /// restarted every window at the deploy.
    pub fn take_watch(&mut self) -> Option<Vec<(String, i64)>> {
        let mut first: std::collections::BTreeMap<&str, i64> = std::collections::BTreeMap::new();
        for a in &self.alerts {
            let t = first.entry(&a.symbol).or_insert(a.at_ns);
            *t = (*t).min(a.at_ns);
        }
        let v: Vec<(String, i64)> = first.into_iter().map(|(s, t)| (s.to_string(), t)).collect();
        if v == self.watch_sent {
            return None;
        }
        self.watch_sent = v.clone();
        Some(v)
    }

    /// The forward-log lines produced since the last take, by trading date.
    pub fn take_log(&mut self) -> Vec<(NaiveDate, String)> {
        std::mem::take(&mut self.pending)
    }

    /// Records row `alert_id`'s fire-time spread (`crate::spread`). An id that is not a row of
    /// today's board is ignored, so a late answer after a day roll cannot attach to anything.
    /// `thin`: less traded in the five minutes before than `market_providers::dip::MIN_DOLLARS_5M`.
    pub fn set_spread(&mut self, alert_id: &str, bp: i32, thin: bool) {
        if self.alerts.iter().any(|a| a.id == alert_id) {
            self.spreads.insert(alert_id.to_owned(), (bp, thin));
        }
    }

    /// Marks row `alert_id` as having had no live quote at fire time (`crate::spread`). Same
    /// rule as [`RocketBoard::set_spread`]: an id not on today's board is ignored.
    pub fn set_no_quote(&mut self, alert_id: &str) {
        if self.alerts.iter().any(|a| a.id == alert_id) {
            self.no_quote.insert(alert_id.to_owned());
        }
    }

    /// Row `alert_id`'s tape mark and trend tag (`crate::tape`). Same rule as
    /// [`RocketBoard::set_spread`]: an id not on today's board is ignored.
    pub fn set_layers(
        &mut self,
        alert_id: &str,
        tape: Option<crate::tape::TapeMark>,
        trend: Option<crate::tape::TrendTag>,
    ) {
        if self.alerts.iter().any(|a| a.id == alert_id) {
            self.layers.insert(alert_id.to_owned(), (tape, trend));
        }
    }

    /// Marks row `alert_id` high confidence (`crate::bgood`). An id that is not a row of today's
    /// board (a cue's or a shadow detector's notice) is ignored.
    pub fn set_confidence(&mut self, alert_id: &str) {
        if self.alerts.iter().any(|a| a.id == alert_id) {
            self.confident.insert(alert_id.to_owned());
        }
    }

    /// Row `alert_id`'s latest notice was (`true`) or was not spiking (`crate::alerts::spike`).
    /// Same rule as [`RocketBoard::set_confidence`]: an id not on today's board is ignored.
    /// Returns whether the row changed.
    pub fn set_spike(&mut self, alert_id: &str, spiking: bool) -> bool {
        if !spiking {
            return self.spiking.remove(alert_id);
        }
        self.alerts.iter().any(|a| a.id == alert_id) && self.spiking.insert(alert_id.to_owned())
    }

    /// The new flags and breakouts since the last take (module docs, "Phone pushes").
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Tests: a notice as if the board had produced it.
    #[cfg(test)]
    pub(crate) fn inject_notice(&mut self, n: Notice) {
        self.notice(n);
    }

    fn notice(&mut self, mut n: Notice) {
        // T2-c4's prune POST<1 (crate::c4_live::prunes_post1): the notice only; the row stays.
        if self.c4.is_some() && crate::c4_live::prunes_post1(&n) {
            tracing::info!(symbol = %n.symbol, kind = n.kind.as_str(), price = n.price, "runners notice pruned (T2-c4 POST<1)");
            return;
        }
        self.add_crossing(&mut n);
        if self.notices.len() < MAX_NOTICES {
            self.notices.push(n);
        }
    }

    /// A row's own entry notice gets the stock's crossing line ([`crossing`]), decided once per
    /// stock and day: the first entry is the only one that can be "just crossed", and a later
    /// path on the same row is a follow-up. Logged, so a restart keeps the row's line.
    fn add_crossing(&mut self, n: &mut Notice) {
        let entry = matches!(
            n.kind,
            NoticeKind::New
                | NoticeKind::Burst
                | NoticeKind::Running
                | NoticeKind::Run
                | NoticeKind::Fast
        );
        if !entry || n.detail.is_some() || self.crossings.contains_key(n.symbol.as_str()) {
            return;
        }
        let text = self
            .tape
            .sym(&n.symbol)
            .and_then(|s| crossing::line(s, n.at_ns, n.price, self.t0, self.ord));
        self.crossings
            .insert(Arc::from(n.symbol.as_str()), text.clone());
        let Some(text) = text else { return };
        if let Some(date) = self.date {
            self.pending.push((
                date,
                json!({"kind": "crossing", "v": 1, "date": date.to_string(), "id": n.alert_id,
                    "symbol": n.symbol, "text": text})
                .to_string(),
            ));
        }
        n.detail = Some(NoticeDetail::Crossing(text));
    }

    /// The median of the last five days' ideal thresholds for this scorer.
    fn prior(&self) -> Option<f64> {
        let mut v: Vec<f64> = self
            .priors
            .iter()
            .rev()
            .filter(|(_, s, ver, t)| {
                s == self.scorer.id() && ver == self.scorer.version() && t.is_finite()
            })
            .take(5)
            .map(|p| p.3)
            .collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 2])
    }

    fn flush_block(&mut self) {
        let n = self.policy.budget.max(1) as usize;
        self.top.extend(self.block_max.drain().map(|(_, v)| v));
        self.top.sort_by(|a, b| b.total_cmp(a));
        self.top.truncate(n);
    }

    fn kth(&self, k: usize) -> Option<f64> {
        let mut vals: Vec<f64> = self.top.clone();
        vals.extend(self.block_max.values().copied());
        vals.sort_by(|a, b| b.total_cmp(a));
        vals.get(k.max(1) - 1).copied()
    }

    fn compute_threshold(&self, slot: i64) -> f64 {
        match self.mode() {
            Threshold::Fixed(t) => t,
            Threshold::Budget => {
                let n = f64::from(self.policy.budget.max(1));
                let e = (slot + 1) as f64 / NSLOT as f64;
                let today = self.kth((n * e).ceil() as usize);
                let est = match (self.prior(), today) {
                    (Some(p), Some(t)) => {
                        let w = (e * 2.0).min(1.0);
                        p * (1.0 - w) + t * w
                    }
                    (Some(p), None) => p,
                    (None, Some(t)) if slot >= 240 => t,
                    _ => f64::INFINITY,
                };
                est.max(self.scorer.floor())
            }
        }
    }

    /// The day ended (20:00 ET) or a new one began: settle what is open and write the day line.
    fn finish_day(&mut self, now: i64) {
        let Some(date) = self.date else { return };
        if self.day_written {
            return;
        }
        self.day_written = true;
        for i in 0..self.alerts.len() {
            if !self.alerts[i].outcome.settled {
                self.alerts[i].outcome.settled = true;
                self.alerts[i].outcome.partial = true;
                let line = self.alerts[i].outcome_line(date, now);
                self.pending.push((date, line));
            }
            if !self.alerts[i].track.logged_final {
                self.alerts[i].track.logged_final = true;
                let line = self.alerts[i].later_line(date, now, true);
                self.pending.push((date, line));
            }
        }
        self.flush_block();
        let ideal = self
            .top
            .get(self.policy.budget.max(1) as usize - 1)
            .copied();
        let s = self.summary(date);
        self.pending.push((
            date,
            json!({
                "kind": "day", "v": 1, "date": date.to_string(), "alerts": s.alerts,
                "hits10": s.hits10, "hits30": s.hits30,
                "ran_later": self.runners().filter(|a| a.ran_later()).count(),
                // Every source's rows that day: the owner's row budget across the four paths.
                "rows": self.rows_by_kind(),
                "ideal_threshold": ideal.and_then(finite),
                "strategy": self.scorer.id(), "version": self.scorer.version(),
                "admission_gate": "restored-facts-halt-v1", "build": crate::COMMIT,
            })
            .to_string(),
        ));
        if let Some(t) = ideal.and_then(finite) {
            self.priors.push((
                date,
                self.scorer.id().to_string(),
                self.scorer.version().to_string(),
                t,
            ));
        }
        self.revision += 1;
    }

    /// Today's rows by source: `{runner, burst, running, run, fast}`.
    fn rows_by_kind(&self) -> Value {
        let n = |k: AlertKind| self.alerts.iter().filter(|a| a.kind == k).count();
        json!({
            "runner": n(AlertKind::Runner), "burst": n(AlertKind::Burst),
            "running": n(AlertKind::Running), "run": n(AlertKind::Run),
            "fast": n(AlertKind::Fast),
        })
    }

    fn summary(&self, date: NaiveDate) -> DaySummary {
        DaySummary {
            date,
            alerts: self.runners().count() as u32,
            hits10: self.runners().filter(|a| a.hit10()).count() as u32,
            hits30: self.runners().filter(|a| a.hit30()).count() as u32,
        }
    }

    fn roll(&mut self, date: NaiveDate, now: i64) {
        if let Some(prev) = self.date {
            self.finish_day(now);
            let s = self.summary(prev);
            self.days.retain(|d| d.date != prev);
            self.days.push(s);
            let skip = self.days.len().saturating_sub(log::HISTORY_DAYS);
            self.days.drain(..skip);
        }
        let (t0, ord) = self.tape.day(date);
        self.date = Some(date);
        self.t0 = t0;
        self.ord = ord;
        self.processed = 0;
        self.alerts.clear();
        self.crossings.clear();
        self.spreads.clear();
        self.no_quote.clear();
        self.layers.clear();
        self.confident.clear();
        self.spiking.clear();
        self.track_symbols.clear();
        self.last_alert.clear();
        // Official open halts can cross dates. Only the pressure board's matching resume ends one.
        self.block = None;
        self.block_max.clear();
        self.top.clear();
        self.day_written = false;
        self.threshold = f64::INFINITY;
        // The 1 s tapes keep 64 s: nothing worth carrying into a new day, and the map would
        // otherwise keep every symbol that ever printed.
        self.fast.clear();
        self.fast_touched.clear();
        self.fast_read = i64::MIN;
        // The batch detector is kept: the silence before a TRF opening spans the night.
        self.revision += 1;
        if self.running_facts_date != Some(date) {
            self.running_facts.clear();
            self.running_facts_date = None;
            self.running_facts_wanted = Some(date);
        }
    }

    /// Processes the latest completed 15 s barrier at the market clock `now` (epoch ns), if it
    /// was not processed yet: scores, alerts, outcomes. Returns true when the alerts or their
    /// outcomes changed. `prev_close` is the quote board's previous close.
    pub fn tick(&mut self, now: i64, prev_close: impl Fn(&str) -> Option<f64>) -> bool {
        if !self.enabled {
            return false;
        }
        let rev = self.revision;
        let clock = now;
        self.decision_ns = clock;
        // The tape may already hold prints a little past the clock (a replay at speed, a clock
        // frame behind the feed). The barrier is the slot before the one the newest print is in,
        // so a print past the barrier is always in the slot in progress, never in a finished
        // one; a print stamped implausibly far ahead (over a minute) cannot drag it along.
        let now = now.max(self.tape.latest_ts.min(now + MIN_NS));
        let date = market_events::session::trading_date(UnixNanos(now));
        if self.date != Some(date) {
            self.roll(date, now);
        }
        // Bursts run on the clock itself: a 5 s boundary is checked 1 s after it, with the
        // prints that arrived by then (`burst` module docs).
        self.burst_tick(clock, &prev_close);
        let mut slot = (now - self.t0).div_euclid(BAR_NS) - 1;
        if slot < 0 {
            // Before 04:00:15 ET no barrier is due, and from 20:00 ET the date has already moved
            // on, but the v2 detectors that read their inputs at 03:30 ET and cut their
            // per-session files at 20:00 ET still need the clock. Returning before them here
            // (until 2026-11-26) meant they first saw the day at 04:00:15, asked for their table
            // in the same pass that decided the first bar, and spent every day silent ("a bar
            // was due before the day's facts were loaded"); the files of a day were written only
            // at the next 04:00, so every evening deploy lost them.
            self.tick_input_detectors(clock);
            return self.revision != rev;
        }
        let end_of_day = slot >= NSLOT - 1 && now >= self.t0 + NSLOT * BAR_NS;
        slot = slot.min(NSLOT - 1);
        let b = Barrier::new(self.t0, self.ord, slot);
        if b.key > self.processed {
            self.processed = b.key;
            self.barrier(&b, &prev_close);
        }
        // After the barrier, so an R2 flag or a running entry at the run's own slot keeps its row.
        self.run_entries();
        self.shelf_notices();
        // Last: the other four paths keep their row when they fire at the same tick.
        if self.policy.fast {
            self.fast_tick(now);
        }
        // The N1 shadow decides on the clock itself (each bar 2 s after it ends) and only adds
        // its own notices: no row, no crossing line, nothing the paths above read.
        if let Some(n) = self.n1.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        // ec-1, the same way (crate::early_climb).
        if let Some(n) = self.early_climb.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        // T2-c4's F1u, the same way (crate::c4_live).
        if let Some(n) = self.c4.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        // Research v2's x-halt-1, the same way (crate::xhalt_live): only the symbols with a halt
        // waiting are looked at.
        if let Some(n) = self.xhalt.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        self.tick_input_detectors(clock);
        if end_of_day {
            self.finish_day(now);
        }
        self.revision != rev
    }

    /// The v2 detectors that load a table for the day at 03:30 ET and write per-session files at
    /// 20:00 ET, on the clock itself at every pass, whatever the barrier ([`Self::tick`]):
    /// x-gap-1 / x-ctx-1 (`crate::gap_ctx`: each bar 50 ms after it ends), rw2-vwapr-1 /
    /// rw2-level-1 (`crate::rw2_live`: each bar, and each 30 s hold, 50 ms after it ends) and
    /// b-good-2's picks (`crate::bgood`; its b-good-1 tags leave through `take_bgood_work`).
    fn tick_input_detectors(&mut self, clock: i64) {
        if let Some(n) = self.gap_ctx.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        if let Some(n) = self.rw2.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
        if let Some(n) = self.bgood.as_mut() {
            n.tick(clock);
            for x in n.take_notices() {
                if self.notices.len() < MAX_NOTICES {
                    self.notices.push(x);
                }
            }
        }
    }

    /// Each input-driven v2 detector's readiness for the health endpoint, keyed by detector id
    /// (`crate::readiness`; both ids of a pair share their module's state).
    pub fn detector_readiness(&self) -> Value {
        let mut m = serde_json::Map::new();
        let mut put = |ids: &[&str], r: crate::readiness::Readiness| {
            for id in ids {
                m.insert((*id).to_string(), r.to_json());
            }
        };
        if let Some(n) = self.gap_ctx.as_ref() {
            put(&crate::gap_ctx::DETECTORS, n.readiness());
        }
        if let Some(n) = self.rw2.as_ref() {
            put(&crate::rw2_live::DETECTORS, n.readiness());
        }
        if let Some(n) = self.bgood.as_ref() {
            put(
                &[crate::bgood::TAG_ID, crate::bgood::PICK_ID],
                n.readiness(),
            );
        }
        Value::Object(m)
    }

    /// The burst detector's due checks: new burst rows (log line, phone notice), the open
    /// outcomes' progress, the settled outcomes (log line).
    fn burst_tick(&mut self, now: i64, prev_close: &dyn Fn(&str) -> Option<f64>) {
        let Some(det) = self.burst.as_mut() else {
            return;
        };
        let new = det.tick(now, prev_close);
        let settled = det.take_settled();
        let per_day = det.policy().per_day;
        let Some(date) = self.date else { return };
        for a in new {
            let p = &a.pass;
            let slot = (a.at_ns - self.t0).div_euclid(BAR_NS).clamp(0, NSLOT - 1);
            let row = BurstRow {
                boundary_ns: p.t_ns,
                start_ns: p.ep_start_ns,
                start_price: p.ep_ref,
                gain_pct: a.gain_pct(),
                move_pct: a.move_pct(),
                rate_x: p.rate_x,
                new_highs: p.new_highs,
                sweeps: p.sweeps,
                buy_pct: p.buy15 * 100.0,
                seq: Some(a.seq),
                outcome: burst::Outcome::new(a.seq, a.at_ns, a.price),
            };
            let alert = Alert {
                id: format!("{date}-{}-b{}", p.symbol, p.hi),
                symbol: p.symbol.clone(),
                at_ns: a.at_ns,
                price: a.price,
                score: p.score,
                threshold: a.threshold,
                reasons: a.reasons(),
                strategy: burst::STRATEGY.to_string(),
                version: burst::VERSION.to_string(),
                // The Runners strict outcome (a +30 % rocket mark) does not apply: settled from
                // the start so it never writes one. The burst's own is `BurstRow::outcome`.
                outcome: Outcome {
                    checked: features::key_of(self.ord, slot),
                    high: f64::NAN,
                    low: f64::NAN,
                    mark: None,
                    settled: true,
                    partial: false,
                },
                // Burst's live `s.last` is built directly from integer Price, not model input.
                track: self.new_track(
                    &p.symbol,
                    a.at_ns,
                    a.price,
                    breakout::original_micros(a.price),
                ),
                kind: AlertKind::Burst,
                burst: Some(Box::new(row)),
                also: Vec::new(),
            };
            self.pending
                .push((date, alert.burst_line(date, per_day, &p.x)));
            self.notice(Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::Burst,
                alert_id: alert.id.clone(),
                symbol: alert.symbol.to_string(),
                at_ns: alert.at_ns,
                price: alert.price,
                from_flag_pct: a.gain_pct().map(round2),
                reasons: alert.reasons.clone(),
                since_start_min: Some((a.at_ns - p.ep_start_ns) as f64 / MIN_NS as f64),
                exec_ns: None,
                detail: None,
            });
            if self.alerts.len() < 2 * MAX_ALERTS_PER_DAY {
                self.push_alert(alert);
            }
            self.revision += 1;
        }
        // Open outcomes: the latest progress onto the rows.
        let det = self.burst.as_ref().expect("checked above");
        for a in &mut self.alerts {
            let Some(b) = a.burst.as_deref_mut() else {
                continue;
            };
            if b.outcome.settled {
                continue;
            }
            if let Some(seq) = b.seq
                && let Some(o) = det.outcome(&a.symbol, seq)
                && *o != b.outcome
            {
                b.outcome = o.clone();
                self.revision += 1;
            }
        }
        for s in settled {
            let Some(a) = self.alerts.iter_mut().find(|a| {
                a.symbol == s.symbol
                    && a.burst
                        .as_deref()
                        .is_some_and(|b| b.seq == Some(s.outcome.seq))
            }) else {
                continue;
            };
            if let Some(b) = a.burst.as_deref_mut() {
                b.outcome = s.outcome.clone();
            }
            if let Some(line) = a.burst_outcome_line(date, s.settled_ns) {
                self.pending.push((date, line));
            }
            self.revision += 1;
        }
    }

    fn barrier(&mut self, b: &Barrier, prev_close: &dyn Fn(&str) -> Option<f64>) {
        let start = Instant::now();
        let mut cands: Vec<(f64, Features)> = Vec::new();
        let mut running: Vec<(Arc<str>, running::Entry)> = Vec::new();
        let mut live = 0usize;
        let scorer = self.scorer.clone();
        for s in self.tape.syms.iter_mut() {
            if !features::settle(s, b) {
                continue;
            }
            let s: &features::Sym = s;
            live += 1;
            if s.unrestored || s.unavailable {
                continue;
            }
            if self.running_facts_date == self.date
                && let Some(x) = features::run_inputs(s, b)
                && let Some(e) = running::decide_at(
                    &x,
                    self.running_facts.get(&*s.symbol),
                    b.session == Some(market_events::session::SessionKind::Pre),
                )
            {
                running.push((s.symbol.clone(), e));
            }
            if let Some(f) = features::features(s, b, || prev_close(&s.symbol))
                && let Some(sc) = scorer.score(&f)
                && sc.is_finite()
            {
                cands.push((sc, f));
            }
        }
        let scored = cands.len();
        // Block maxima for the adaptive threshold (module docs).
        let block = b.slot / 120;
        if self.block != Some(block) {
            self.flush_block();
            self.block = Some(block);
        }
        for (sc, f) in &cands {
            let e = self.block_max.entry(f.symbol.clone()).or_insert(*sc);
            if *sc > *e {
                *e = *sc;
            }
        }
        self.threshold = self.compute_threshold(b.slot);
        cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        let date = self.date.expect("rolled before a barrier");
        let mode = match self.mode() {
            Threshold::Budget => "budget",
            Threshold::Fixed(_) => "fixed",
        };
        for (sc, f) in cands {
            if sc < self.threshold || self.runners().count() >= self.cap() {
                break;
            }
            if !self.admission_ready(&f.symbol, b) {
                continue;
            }
            if self
                .last_alert
                .get(&f.symbol)
                .is_some_and(|t| b.at_ns - t < DEDUP_NS)
            {
                continue;
            }
            let a = Alert {
                id: format!("{date}-{}-{}", f.symbol, b.slot),
                symbol: f.symbol.clone(),
                at_ns: b.at_ns,
                price: f.price,
                score: sc,
                threshold: self.threshold,
                reasons: scorer.reasons(&f),
                strategy: scorer.id().to_string(),
                version: scorer.version().to_string(),
                outcome: Outcome {
                    checked: b.key,
                    high: f64::NAN,
                    low: f64::NAN,
                    mark: None,
                    settled: false,
                    partial: false,
                },
                track: self.new_track(
                    &f.symbol,
                    b.at_ns,
                    f.price,
                    self.tape
                        .sym(&f.symbol)
                        .and_then(|s| features::exact_close(s, b.key)),
                ),
                kind: AlertKind::Runner,
                burst: None,
                also: Vec::new(),
            };
            let notice = Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::New,
                alert_id: a.id.clone(),
                symbol: a.symbol.to_string(),
                at_ns: a.at_ns,
                price: a.price,
                from_flag_pct: Some(0.0),
                reasons: a.reasons.clone(),
                since_start_min: None,
                // Unset on purpose: a flag has no triggering print, and a bar end is not an
                // execution time (`flag_provenance` carries the bar-age proxy instead).
                exec_ns: None,
                detail: None,
            };
            let provenance = flag_provenance(&f, &notice.event_id());
            self.pending
                .push((date, a.alert_line(date, mode, Some(provenance))));
            self.last_alert.insert(f.symbol.clone(), b.at_ns);
            self.notice(notice);
            self.push_alert(a);
            self.revision += 1;
        }
        self.running_entries(b, date, running);
        self.outcomes(b, date);
        self.last_cost = Some(Cost {
            elapsed: start.elapsed(),
            symbols: live,
            scored,
        });
    }

    /// New running rows ([`running`]) at barrier `b`: the strongest move first (gain over the
    /// symbol's requirement), none for a symbol with a row today, at most
    /// [`running::MAX_PER_DAY`].
    fn running_entries(
        &mut self,
        b: &Barrier,
        date: NaiveDate,
        mut entries: Vec<(Arc<str>, running::Entry)>,
    ) {
        entries.sort_by(|x, y| (y.1.gain / y.1.req).total_cmp(&(x.1.gain / x.1.req)));
        for (symbol, e) in entries {
            if !self.admission_ready(&symbol, b) {
                continue;
            }
            // A stock with a row: new evidence on that row, not a second one.
            let reasons = e.reasons();
            let mv = (Some(round2(e.gain * 100.0)), None);
            if self.follow_up(
                &symbol,
                AlertKind::Running,
                b.at_ns,
                e.price,
                &reasons,
                mv,
                None,
            ) {
                continue;
            }
            let today = self
                .alerts
                .iter()
                .filter(|a| a.kind == AlertKind::Running)
                .count();
            if today >= running::MAX_PER_DAY || self.alerts.len() >= 2 * MAX_ALERTS_PER_DAY {
                break;
            }
            let a = Alert {
                id: format!("{date}-{symbol}-r{}", b.slot),
                symbol: symbol.clone(),
                at_ns: b.at_ns,
                price: e.price,
                score: e.gain / e.req,
                threshold: 1.0,
                reasons: e.reasons(),
                strategy: running::STRATEGY.to_string(),
                version: running::VERSION.to_string(),
                // The Runners strict outcome (a +30 % rocket mark) does not apply: settled from
                // the start, like a burst row's.
                outcome: Outcome {
                    checked: b.key,
                    high: f64::NAN,
                    low: f64::NAN,
                    mark: None,
                    settled: true,
                    partial: false,
                },
                track: self.new_track(
                    &symbol,
                    b.at_ns,
                    e.price,
                    self.tape
                        .sym(&symbol)
                        .and_then(|s| features::exact_close(s, b.key)),
                ),
                kind: AlertKind::Running,
                burst: None,
                also: Vec::new(),
            };
            self.pending.push((date, a.running_line(date, &e)));
            self.notice(Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::Running,
                alert_id: a.id.clone(),
                symbol: a.symbol.to_string(),
                at_ns: a.at_ns,
                price: a.price,
                from_flag_pct: Some(round2(e.gain * 100.0)),
                reasons: a.reasons.clone(),
                // Minutes since the hour's low: the notice calls a young move a fresh leg.
                since_start_min: Some(f64::from(e.low_age_s) / 60.0),
                exec_ns: None,
                detail: None,
            });
            self.push_alert(a);
            self.revision += 1;
        }
    }

    /// New "Run +20%" rows ([`run`]) from the runs handed over ([`RocketBoard::add_runs`]): in the
    /// order they were decided, none for a symbol with a row today, at most [`run::MAX_PER_DAY`].
    /// A run from another day is dropped.
    fn run_entries(&mut self) {
        let Some(date) = self.date else {
            self.runs.clear();
            return;
        };
        for (symbol, r) in std::mem::take(&mut self.runs) {
            let slot = (r.plus20_ns - self.t0).div_euclid(BAR_NS) - 1;
            if !(0..NSLOT).contains(&slot) {
                continue; // another day's
            }
            // A stock with a row: new evidence on that row (the early fire and its 15 s
            // confirmation are one run: the second finds the path already on the row).
            let reasons = run::reasons(&r);
            if self.follow_up(
                &symbol,
                AlertKind::Run,
                r.plus20_ns,
                r.close,
                &reasons,
                (
                    Some(round2(run::gain(&r) * 100.0)),
                    Some((r.plus20_ns - r.start_ns) as f64 / MIN_NS as f64),
                ),
                Some(r.exec_ns),
            ) {
                continue;
            }
            let today = self
                .alerts
                .iter()
                .filter(|a| a.kind == AlertKind::Run)
                .count();
            if today >= run::MAX_PER_DAY || self.alerts.len() >= 2 * MAX_ALERTS_PER_DAY {
                break;
            }
            let a = Alert {
                id: format!("{date}-{symbol}-g{slot}"),
                symbol: symbol.clone(),
                at_ns: r.plus20_ns,
                price: r.close,
                score: run::score(&r),
                threshold: 1.0,
                reasons: run::reasons(&r),
                strategy: run::STRATEGY.to_string(),
                version: run::VERSION.to_string(),
                // The Runners strict outcome (a +30 % rocket mark) does not apply: settled from
                // the start, like a running row. Tracked from the mark slot on.
                outcome: Outcome {
                    checked: features::key_of(self.ord, slot),
                    high: f64::NAN,
                    low: f64::NAN,
                    mark: None,
                    settled: true,
                    partial: false,
                },
                // ZoneBoard Run.close is the original normalized source price.
                track: self.new_track(
                    &symbol,
                    r.plus20_ns,
                    r.close,
                    breakout::original_micros(r.close),
                ),
                kind: AlertKind::Run,
                burst: None,
                also: Vec::new(),
            };
            self.pending.push((date, a.run_line(date, &r)));
            self.notice(Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::Run,
                alert_id: a.id.clone(),
                symbol: a.symbol.to_string(),
                at_ns: a.at_ns,
                price: a.price,
                from_flag_pct: Some(round2(run::gain(&r) * 100.0)),
                reasons: a.reasons.clone(),
                since_start_min: Some((r.plus20_ns - r.start_ns) as f64 / MIN_NS as f64),
                exec_ns: Some(r.exec_ns),
                detail: None,
            });
            self.push_alert(a);
            self.revision += 1;
        }
    }

    /// The fast-move rule ([`fast::decide`]) for the seconds that ended since the last tick (at
    /// most the last 3), each read only for the symbols that printed in the 2 s before it, then
    /// their rows. `now` is the board's clock (the market clock, or the newest print when the
    /// clock is behind the feed).
    fn fast_tick(&mut self, now: i64) {
        let Some(date) = self.date else { return };
        let end = now.div_euclid(SEC_NS) - 1;
        if end < self.fast_read.saturating_sub(5) {
            // The clock went back (a replay restarted): read from now on.
            self.fast_read = i64::MIN;
            self.trf.reset();
        }
        let mode = self.policy.fast_batch;
        if mode != FastBatch::Off {
            self.trf.tick(end);
            for w in self.trf.take_closed() {
                self.pending.push((date, trf_batch_line(date, &w)));
            }
        }
        let in_batch = self.trf.in_batch();
        let mut shadow: Vec<String> = Vec::new();
        let from = self.fast_read.saturating_add(1).max(end - 2);
        let (day0, day1) = (self.t0, self.t0 + NSLOT * BAR_NS);
        let mut fires: Vec<(Arc<str>, i64, fast::FastEntry)> = Vec::new();
        for sec in from..=end {
            while self.fast_touched.front().is_some_and(|x| x.0 < sec - 2) {
                self.fast_touched.pop_front();
            }
            if !(day0..day1).contains(&(sec * SEC_NS)) {
                continue;
            }
            for (_, name) in &self.fast_touched {
                let Some(s) = self.fast.get_mut(name) else {
                    continue;
                };
                if s.read >= sec || sec - s.printed > 2 {
                    continue;
                }
                s.read = sec;
                let at = sec * SEC_NS;
                // Each tape's rule with its own refractory ([`FastSym`]).
                let fire = |tape: &mut fast::FastTape, fired: &mut Option<i64>| {
                    let e = tape.inputs_settled(sec).and_then(|x| fast::decide(&x))?;
                    if fired.is_some_and(|f| at - f < fast::REFRACTORY_NS) {
                        return None;
                    }
                    *fired = Some(at);
                    Some(e)
                };
                let unfiltered = fire(&mut s.tape, &mut s.fired_ns);
                let filtered = match s.filtered.as_mut() {
                    Some(f) => fire(f, &mut s.filtered_fired_ns),
                    None => None,
                };
                if mode != FastBatch::Off {
                    let variants = [
                        (
                            "unfiltered",
                            unfiltered,
                            mode == FastBatch::Shadow,
                            s.filtered_fired_ns,
                        ),
                        ("filtered", filtered, mode == FastBatch::On, s.fired_ns),
                    ];
                    for (variant, e, alerting, other) in variants {
                        if let Some(e) = e {
                            shadow.push(fast_shadow_line(
                                date,
                                &s.name,
                                sec,
                                variant,
                                alerting,
                                in_batch,
                                &e,
                                other.map(|f| f.div_euclid(SEC_NS)),
                            ));
                        }
                    }
                }
                let alerting = if mode == FastBatch::On {
                    filtered
                } else {
                    unfiltered
                };
                if let Some(e) = alerting {
                    fires.push((s.name.clone(), sec, e));
                }
            }
        }
        self.fast_read = self.fast_read.max(end);
        for line in shadow {
            self.pending.push((date, line));
        }
        self.fast_entries(date, fires);
    }

    /// New "Fast move" rows ([`fast`]): in the order they fired, none for a symbol with a row
    /// today, at most [`fast::MAX_PER_DAY`].
    fn fast_entries(&mut self, date: NaiveDate, fires: Vec<(Arc<str>, i64, fast::FastEntry)>) {
        for (symbol, sec, e) in fires {
            // The row is at the end of the second that fired it.
            let at_ns = (sec + 1) * SEC_NS;
            // A stock with a row: new evidence on that row, not a second one.
            let reasons = e.reasons();
            if self.follow_up(
                &symbol,
                AlertKind::Fast,
                at_ns,
                e.price,
                &reasons,
                (Some(round2(e.gain * 100.0)), Some(e.secs as f64 / 60.0)),
                Some(sec * SEC_NS),
            ) {
                continue;
            }
            let today = self
                .alerts
                .iter()
                .filter(|a| a.kind == AlertKind::Fast)
                .count();
            if today >= fast::MAX_PER_DAY || self.alerts.len() >= 2 * MAX_ALERTS_PER_DAY {
                break;
            }
            let slot = ((at_ns - self.t0).div_euclid(BAR_NS) - 1).clamp(0, NSLOT - 1);
            let need = fast::ARMS
                .iter()
                .find(|a| a.secs == e.secs)
                .map_or(e.gain, |a| a.gain);
            let a = Alert {
                id: format!("{date}-{symbol}-f{sec}"),
                symbol: symbol.clone(),
                at_ns,
                price: e.price,
                // The held move over the arm's requirement (>= 1).
                score: e.gain / need,
                threshold: 1.0,
                reasons: e.reasons(),
                strategy: fast::STRATEGY.to_string(),
                version: fast::VERSION.to_string(),
                // The Runners strict outcome (a +30 % rocket mark) does not apply: settled from
                // the start, like a run row.
                outcome: Outcome {
                    checked: features::key_of(self.ord, slot),
                    high: f64::NAN,
                    low: f64::NAN,
                    mark: None,
                    settled: true,
                    partial: false,
                },
                // FastTape stores source Price::to_f64 without feature narrowing.
                track: self.new_track(&symbol, at_ns, e.price, breakout::original_micros(e.price)),
                kind: AlertKind::Fast,
                burst: None,
                also: Vec::new(),
            };
            self.pending.push((date, a.fast_line(date, sec, &e)));
            self.notice(Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::Fast,
                alert_id: a.id.clone(),
                symbol: a.symbol.to_string(),
                at_ns,
                price: a.price,
                from_flag_pct: Some(round2(e.gain * 100.0)),
                reasons: a.reasons.clone(),
                since_start_min: Some(e.secs as f64 / 60.0),
                // The second it fired: the start of the push's latency log.
                exec_ns: Some(sec * SEC_NS),
                detail: None,
            });
            self.push_alert(a);
            self.revision += 1;
        }
    }

    /// The shelf entries handed over ([`RocketBoard::add_shelf_entries`]) as notices: one per
    /// entry (the shelf module makes at most one entry per shelf), only for a stock with a row
    /// today, none from another day. Held / lost outcomes are never handed over.
    fn shelf_notices(&mut self) {
        let shelves = std::mem::take(&mut self.shelves);
        if self.date.is_none() {
            return;
        }
        let day = (self.t0, self.t0 + NSLOT * BAR_NS);
        for (symbol, e) in shelves {
            if !(day.0..=day.1).contains(&e.t_ns) {
                continue;
            }
            let Some(a) = self.alerts.iter().rev().find(|a| a.symbol == symbol) else {
                continue;
            };
            let n = Notice {
                spread_bp: None,
                no_quote: false,
                kind: NoticeKind::Shelf,
                alert_id: format!("{}-z{}", a.id, e.t_ns / SEC_NS),
                symbol: symbol.to_string(),
                at_ns: e.t_ns,
                price: e.entry,
                from_flag_pct: a.track.pct(e.entry).map(round2),
                reasons: Vec::new(),
                since_start_min: None,
                exec_ns: None,
                detail: Some(NoticeDetail::Shelf { lo: e.lo, hi: e.hi }),
            };
            self.notice(n);
        }
    }

    /// A path firing on a stock that already has a row today (module docs, "Follow-ups"). True
    /// when the stock has a row: the caller then adds none. The first time this path fires on
    /// that row it is recorded there ([`Alert::also`], the secondary chip), logged (an `also`
    /// line, so a restart keeps the chip) and leaves a [`NoticeKind::FollowUp`] notice; the
    /// row's own path, or a path already on it, adds nothing.
    #[allow(clippy::too_many_arguments)]
    fn follow_up(
        &mut self,
        symbol: &str,
        path: AlertKind,
        at_ns: i64,
        price: f64,
        reasons: &[String],
        // The path's own move (% and minutes), as its own row's notice carries it.
        mv: (Option<f64>, Option<f64>),
        exec_ns: Option<i64>,
    ) -> bool {
        // The newest row (a stock can have an R2 flag and burst rows).
        let Some(i) = self.alerts.iter().rposition(|a| &*a.symbol == symbol) else {
            return false;
        };
        let Some(date) = self.date else { return true };
        let a = &mut self.alerts[i];
        if a.kind == path || a.also.iter().any(|x| x.kind == path) {
            return true;
        }
        // "after" names the latest evidence before this one: the last follow-up, else the row.
        let (first, first_at_ns) = a
            .also
            .last()
            .map_or((a.kind, a.at_ns), |x| (x.kind, x.at_ns));
        a.also.push(Also {
            kind: path,
            at_ns,
            price,
        });
        let line = json!({
            "kind": "also", "v": 1, "id": a.id, "date": date.to_string(),
            "symbol": &*a.symbol, "path": path.as_str(), "at_ns": at_ns, "price": price,
            "reasons": reasons,
        })
        .to_string();
        let n = Notice {
            spread_bp: None,
            no_quote: false,
            kind: NoticeKind::FollowUp,
            alert_id: format!("{}-{}", a.id, path.as_str()),
            symbol: symbol.to_string(),
            at_ns,
            price,
            from_flag_pct: mv.0,
            reasons: reasons.to_vec(),
            since_start_min: mv.1,
            exec_ns,
            detail: Some(NoticeDetail::FollowUp {
                path,
                first,
                first_at_ns,
            }),
        };
        self.pending.push((date, line));
        self.notice(n);
        self.revision += 1;
        true
    }

    /// Advances every alert through barrier `b`: the strict outcome while it is open (module
    /// docs, "Outcomes"), the later-move outcomes and the momentum state until the day ends
    /// ([`track`]).
    fn outcomes(&mut self, b: &Barrier, date: NaiveDate) {
        let (t0, ord) = (self.t0, self.ord);
        let base = features::key_of(ord, 0);
        // This barrier's breakouts, sent after every row has stepped: one per stock (below).
        let mut breakouts: Vec<(usize, Notice)> = Vec::new();
        for i in 0..self.alerts.len() {
            if self.alerts[i].track.logged_final {
                continue;
            }
            let before = (
                self.alerts[i].outcome.clone(),
                self.alerts[i].track.high_day,
                self.alerts[i].track.later,
            );
            let at = self.alerts[i].at_ns;
            let settled = self.alerts[i].outcome.settled;
            // A symbol with no state yet (a restart before its first print or history load):
            // leave `checked` where it is so the bars since the alert are read once they exist.
            let Some(s) = self.tape.sym(&self.alerts[i].symbol) else {
                continue;
            };
            let bars = features::bars_between(s, self.alerts[i].outcome.checked, b.key);
            let mut new: Vec<track::NewBar> = Vec::with_capacity(bars.len());
            for (key, close, high, low) in bars {
                let end = end_of(t0, ord, key);
                new.push((key, end, close, high, low));
                if settled {
                    continue;
                }
                let o = &mut self.alerts[i].outcome;
                if end <= at + GAIN_WINDOW_NS {
                    o.high = if o.high.is_nan() {
                        high
                    } else {
                        o.high.max(high)
                    };
                    o.low = if o.low.is_nan() { low } else { o.low.min(low) };
                }
                if o.mark.is_none()
                    && let Some((start, l)) = features::mark_at(s, key)
                {
                    o.mark = Some(Mark {
                        start_ns: end_of(t0, ord, start),
                        mark_ns: end,
                        start_price: l,
                    });
                }
            }
            let strict = self.alerts[i].outcome.mark;
            let a = &mut self.alerts[i];
            let previous_exact_high = a.track.exact.as_ref().map(|e| {
                (
                    e.high_price_micros,
                    e.complete,
                    e.checked_key >= e.creation_key,
                )
            });
            a.track.reconcile(s, b.key, self.decision_ns, t0, ord);
            a.track.clock_boundary(b.at_ns, self.decision_ns);
            a.track.bars(&new, |key, end| {
                // The strict mark is the first mark after the alert too.
                if let Some(m) = strict.filter(|m| m.mark_ns <= end) {
                    return Some(m);
                }
                features::mark_at(s, key).map(|(start, l)| Mark {
                    start_ns: end_of(t0, ord, start),
                    mark_ns: end,
                    start_price: l,
                })
            });
            a.track.exact_bars(b.key, self.decision_ns);
            let w = features::window(s, b.key, base);
            let x = track::Inputs {
                key: b.key,
                at_ns: b.at_ns,
                price: w.map_or(f64::NAN, |w| w.price),
                vwap: w.map_or(f64::NAN, |w| w.vwap),
                bar_traded: w.is_some_and(|w| w.bar_traded),
                bar_high: w.map_or(f64::NAN, |w| w.bar_high),
                bar_vol: w.map_or(0.0, |w| w.bar_vol),
                vol12: w.map_or(0.0, |w| w.vol12),
                pace_slot: w.map_or(0.0, |w| w.pace_slot),
                min_lows: w.map_or([f64::NAN; 3], |w| w.min_lows),
                close_1m: w.map_or(f64::NAN, |w| w.close_1m),
                halted: self.halted.contains(&*a.symbol),
            };
            if let Some(tr) = a.track.step(&x) {
                a.track.transitions += 1;
                if a.track.transitions <= track::MAX_TRANSITIONS {
                    let line = a.state_line(date, &tr);
                    self.pending.push((date, line));
                }
                let breakout = (tr.to == MState::BreakingOut
                    && tr.from != MState::BreakingOut
                    && a.track.fresh_breakout(&x))
                .then(|| Notice {
                    spread_bp: None,
                    no_quote: false,
                    kind: NoticeKind::Breakout,
                    alert_id: a.id.clone(),
                    symbol: a.symbol.to_string(),
                    at_ns: tr.at_ns,
                    price: tr.price,
                    from_flag_pct: a.track.pct(tr.price).map(round2),
                    reasons: a.reasons.clone(),
                    since_start_min: None,
                    exec_ns: a
                        .track
                        .exact
                        .as_ref()
                        .and_then(|e| e.fresh.map(|f| f.high.exec_ns)),
                    detail: a
                        .track
                        .exact
                        .as_ref()
                        .and_then(|e| {
                            e.notice(
                                breakout::BarContext {
                                    key: b.key,
                                    end_ns: b.at_ns,
                                    // Feature bars close in arrival order. Until chronological
                                    // source close provenance is retained, leave it unknown.
                                    close_price_micros: None,
                                    volume: x.bar_vol,
                                    pace_slot: x.pace_slot,
                                },
                                breakout::DecisionContext {
                                    evaluated_ns: self.decision_ns,
                                    flag_at_ns: a.at_ns,
                                    admission: self.admission,
                                },
                            )
                        })
                        .map(|evidence| NoticeDetail::Breakout(Box::new(evidence))),
                });
                if let Some(n) = breakout {
                    breakouts.push((i, n));
                }
                self.revision += 1;
            }
            let a = &mut self.alerts[i];
            a.outcome.checked = b.key;
            let exact_changed = previous_exact_high
                != a.track.exact.as_ref().map(|e| {
                    (
                        e.high_price_micros,
                        e.complete,
                        e.checked_key >= e.creation_key,
                    )
                });
            if a.track.exact.is_some()
                && (exact_changed || self.decision_ns - a.track.checkpoint_ns >= 15 * MIN_NS)
            {
                if let Some(e) = &mut a.track.exact {
                    // Persist the whole board's decision cutoff, including admissions for
                    // other symbols, so a restored counter exceeds every persisted decision.
                    e.admission_cutoff = e.admission_cutoff.max(self.admission);
                }
                a.track.checkpoint_ns = self.decision_ns;
                self.pending.push((
                    date,
                    json!({
                        "kind": "breakout_track", "v": 1, "id": a.id,
                        "date": date.to_string(), "breakout_track": a.track.snapshot(),
                    })
                    .to_string(),
                ));
            }
            if !settled && b.at_ns >= at + SETTLE_NS {
                a.outcome.settled = true;
                let line = a.outcome_line(date, b.at_ns);
                self.pending.push((date, line));
            }
            if !a.track.logged_2h && b.at_ns >= at + track::LATER_WINDOW_NS {
                a.track.logged_2h = true;
                let line = a.later_line(date, b.at_ns, false);
                self.pending.push((date, line));
            }
            if (a.outcome.clone(), a.track.high_day, a.track.later) != before {
                self.revision += 1;
            }
        }
        // A stock can have several rows (an R2 flag again after 30 minutes, a buying burst on a
        // stock that already has a row), each with its own tracker over the same bars, so they
        // turn `breaking_out` on the same barrier. The notice's event id carries the row id, so
        // the delivery's per-event dedupe saw distinct events and pushed the one breakout once
        // per row (CHSN 2026-11-03: every breakout twice after its burst row at 14:01:11, PARA
        // up to seven times). The breakout is the stock's: one per stock per barrier, on its
        // newest row (the row a follow-up goes to); the rows keep their own state and log lines.
        let alerts = &self.alerts;
        let newest = |i: usize| (alerts[i].at_ns, i);
        let mut keep: HashMap<&str, usize> = HashMap::new();
        for (i, n) in &breakouts {
            keep.entry(n.symbol.as_str())
                .and_modify(|k| {
                    if newest(*i) > newest(*k) {
                        *k = *i;
                    }
                })
                .or_insert(*i);
        }
        let keep: HashSet<usize> = keep.into_values().collect();
        for (i, n) in breakouts {
            if keep.contains(&i) {
                self.notice(n);
            }
        }
    }

    /// Restores today's alerts and the record from the forward log (a restart).
    pub fn restore(&mut self, today: NaiveDate, loaded: Loaded) {
        self.days = loaded.days;
        self.priors = loaded.thresholds;
        if self.date != Some(today) {
            self.roll(today, 0);
            // A roll from "nothing" must not write a day line for no day.
            self.pending.clear();
        }
        let base = features::key_of(self.ord, 0);
        let mut later = loaded.later;
        let mut states = loaded.states;
        let today_rows = loaded
            .today
            .into_iter()
            .map(|(v, o)| (AlertKind::Runner, v, o));
        let burst_rows = loaded
            .bursts
            .into_iter()
            .map(|(v, o)| (AlertKind::Burst, v, o));
        let running_rows = loaded
            .running
            .into_iter()
            .map(|v| (AlertKind::Running, v, None));
        let run_rows = loaded.runs.into_iter().map(|v| (AlertKind::Run, v, None));
        let fast_rows = loaded.fasts.into_iter().map(|v| (AlertKind::Fast, v, None));
        for (kind, v, o) in today_rows
            .chain(burst_rows)
            .chain(running_rows)
            .chain(run_rows)
            .chain(fast_rows)
        {
            let is_burst = kind == AlertKind::Burst;
            let (Some(symbol), Some(at_ns)) = (
                v.get("symbol").and_then(Value::as_str),
                v.get("alert_ns").and_then(Value::as_i64),
            ) else {
                continue;
            };
            let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN);
            let slot = ((at_ns - self.t0).div_euclid(BAR_NS) - 1).clamp(0, NSLOT - 1);
            let symbol: Arc<str> = Arc::from(symbol);
            let mut outcome = Outcome {
                checked: base + slot as u32,
                high: f64::NAN,
                low: f64::NAN,
                mark: None,
                settled: false,
                partial: false,
            };
            let price = f("price");
            let o_vals = o.clone();
            if let Some(o) = o.as_ref().filter(|_| kind == AlertKind::Runner) {
                let g = |k: &str| o.get(k).and_then(Value::as_f64);
                outcome.settled = true;
                outcome.partial = o.get("partial").and_then(Value::as_bool) == Some(true);
                outcome.high = g("max_gain_pct").map_or(f64::NAN, |p| price * (1.0 + p / 100.0));
                outcome.low = g("max_drawdown_pct").map_or(f64::NAN, |p| price * (1.0 + p / 100.0));
                if let (Some(s), Some(m)) = (
                    o.get("start_ns").and_then(Value::as_i64),
                    o.get("mark_ns").and_then(Value::as_i64),
                ) {
                    outcome.mark = Some(Mark {
                        start_ns: s,
                        mark_ns: m,
                        start_price: g("start_price").unwrap_or(f64::NAN),
                    });
                }
            }
            let str_of = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let a = Alert {
                id: str_of("id"),
                symbol: symbol.clone(),
                at_ns,
                price,
                score: f("score"),
                threshold: f("threshold"),
                reasons: v
                    .get("reasons")
                    .and_then(Value::as_array)
                    .map(|r| {
                        r.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
                strategy: str_of("strategy"),
                version: str_of("version"),
                outcome,
                track: Track::new(at_ns, price),
                kind: AlertKind::Runner,
                burst: None,
                also: Vec::new(),
            };
            let mut a = a;
            a.track = Track::new(at_ns, price);
            a.track.resumed = true;
            // The bars since the alert are re-read from the ring (the last 64 minutes); what
            // the logged lines knew is the floor (track docs; `resumed` says so).
            let pct_px = |p: Option<f64>| p.map_or(f64::NAN, |p| price * (1.0 + p / 100.0));
            let og = |k: &str| {
                o_vals
                    .as_ref()
                    .and_then(|o| o.get(k))
                    .and_then(Value::as_f64)
            };
            let (h30, l30) = (og("max_gain_pct"), og("max_drawdown_pct"));
            a.track.high_2h = pct_px(h30);
            a.track.low_2h = pct_px(l30);
            a.track.high_day = pct_px(h30);
            if let Some(l) = later.remove(&a.id) {
                let g = |k: &str| l.get(k).and_then(Value::as_f64);
                a.track.high_2h = pct_px(g("max_gain_2h_pct"));
                a.track.low_2h = pct_px(g("max_drawdown_2h_pct"));
                a.track.high_day = pct_px(g("max_gain_session_pct"));
                a.track.logged_2h = true;
                a.track.logged_final = l.get("final").and_then(Value::as_bool) == Some(true);
                if let (Some(s), Some(m)) = (
                    l.get("later_start_ns").and_then(Value::as_i64),
                    l.get("later_mark_ns").and_then(Value::as_i64),
                ) {
                    a.track.later = Some(Mark {
                        start_ns: s,
                        mark_ns: m,
                        start_price: f64::NAN,
                    });
                }
            }
            if a.track.later.is_none() {
                a.track.later = a.outcome.mark;
            }
            if let Some((st, n)) = states.remove(&a.id) {
                if let Some(m) = st.get("to").and_then(Value::as_str).and_then(MState::parse) {
                    a.track.state = m;
                }
                if let Some(t) = st.get("at_ns").and_then(Value::as_i64) {
                    a.track.since_ns = t;
                }
                a.track.transitions = n;
            }
            if let Some(snapshot) = v.get("breakout_track")
                && let Some(admission) = a.track.restore_exact(snapshot)
            {
                self.admission = self.admission.max(admission);
            }
            if matches!(kind, AlertKind::Running | AlertKind::Run | AlertKind::Fast) {
                // Its strict outcome never applies (`running_entries`, `run_entries`,
                // `fast_entries`).
                a.kind = kind;
                a.outcome.settled = true;
                if self.alerts.len() < 2 * MAX_ALERTS_PER_DAY {
                    self.alerts.push(a);
                }
                continue;
            }
            if is_burst {
                self.restore_burst(&mut a, &v, o.as_ref());
                if self.alerts.len() < 2 * MAX_ALERTS_PER_DAY {
                    self.alerts.push(a);
                }
                continue;
            }
            let e = self.last_alert.entry(symbol).or_insert(at_ns);
            *e = (*e).max(at_ns);
            if self.alerts.len() < MAX_ALERTS_PER_DAY {
                self.alerts.push(a);
            }
        }
        self.alerts.sort_by_key(|a| a.at_ns);
        self.track_symbols.clear();
        for (i, a) in self.alerts.iter().enumerate() {
            self.track_symbols
                .entry(a.symbol.clone())
                .or_default()
                .push(i);
        }
        // The rows' follow-ups (`also` lines): their chips come back, and the same path firing
        // again after the restart finds itself on the row and announces nothing.
        for a in &mut self.alerts {
            for v in loaded.also.get(&a.id).into_iter().flatten() {
                let (Some(kind), Some(at_ns)) = (
                    v.get("path")
                        .and_then(Value::as_str)
                        .and_then(AlertKind::parse),
                    v.get("at_ns").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                if kind != a.kind && !a.also.iter().any(|x| x.kind == kind) {
                    a.also.push(Also {
                        kind,
                        at_ns,
                        price: v.get("price").and_then(Value::as_f64).unwrap_or(f64::NAN),
                    });
                }
            }
        }
        // The rows' crossing lines as logged; a restored row without one stays without (its
        // first entry was decided before the restart, never again from a shorter tape).
        for (symbol, text) in loaded.crossings {
            self.crossings
                .insert(Arc::from(symbol.as_str()), Some(text));
        }
        for a in &self.alerts {
            self.crossings.entry(a.symbol.clone()).or_insert(None);
        }
        self.revision += 1;
    }

    /// A burst row back from its `burst` line (and `burst_outcome` line, once settled). An open
    /// one is followed again from now on, `partial` (the detector's tracker was lost).
    fn restore_burst(&mut self, a: &mut Alert, v: &Value, o: Option<&Value>) {
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        let price = a.price;
        let mut out = burst::Outcome::new(0, a.at_ns, price);
        let mut seq = None;
        if let Some(o) = o {
            let b = |k: &str| o.get(k).and_then(Value::as_bool) == Some(true);
            let g = |k: &str| o.get(k).and_then(Value::as_f64);
            out.settled = true;
            out.partial = b("partial");
            // The logged facts, re-expressed as touches in the right order.
            for (x, k) in ["cont10", "cont20", "cont30"].into_iter().enumerate() {
                if b(k) {
                    out.t_up[x] = Some(a.at_ns + 1);
                }
            }
            if b("stopped") {
                out.t_stop = Some(a.at_ns + 2);
            }
            out.mfe_p = g("mfe_pct").map_or(price, |p| price * (1.0 + p / 100.0));
            out.mae_at_mfe = g("mae_pct").map_or(price, |p| price * (1.0 + p / 100.0));
        } else if let Some(det) = self.burst.as_mut() {
            seq = det.restore_alert(&a.symbol, a.at_ns, price, a.at_ns);
            if let Some(s) = seq {
                out = det.outcome(&a.symbol, s).cloned().unwrap_or(out);
            }
        }
        a.kind = AlertKind::Burst;
        // The Runners strict outcome never applies to a burst row (`burst_tick`).
        a.outcome.settled = true;
        a.outcome.checked = features::key_of(
            self.ord,
            (a.at_ns - self.t0).div_euclid(BAR_NS).clamp(0, NSLOT - 1),
        );
        a.burst = Some(Box::new(BurstRow {
            boundary_ns: v
                .get("boundary_ns")
                .and_then(Value::as_i64)
                .unwrap_or(a.at_ns - burst::SETTLE_NS),
            start_ns: v.get("start_ns").and_then(Value::as_i64).unwrap_or(a.at_ns),
            start_price: f("start_price").unwrap_or(f64::NAN),
            gain_pct: f("gain_pct"),
            move_pct: f("move_pct"),
            rate_x: f("rate_x").unwrap_or(f64::NAN),
            new_highs: f("new_highs").unwrap_or(0.0),
            sweeps: f("sweeps").unwrap_or(0.0),
            buy_pct: f("buy_pct").unwrap_or(f64::NAN),
            seq,
            outcome: out,
        }));
    }

    /// The panel as a `rocket.snapshot` / `rocket.update` frame. `quote` gives a symbol's last
    /// price and previous close, `levels` its micro-pullback levels when the stock-context engine
    /// runs ([`Levels`]).
    pub fn frame(
        &self,
        kind: &str,
        t: Option<i64>,
        quote: impl Fn(&str) -> Quote,
        levels: impl Fn(&str) -> Option<Value>,
    ) -> String {
        let body = self.body(&quote, &levels);
        let mut v = json!({ "type": kind, "t": t });
        if let (Some(m), Value::Object(b)) = (v.as_object_mut(), body) {
            m.extend(b);
        }
        v.to_string()
    }

    /// The panel's rows as they are listed: each one's shown state once, the most relevant
    /// [`ROWS`] of them ([`row_rank`]), newest first.
    fn shown_rows(&self, quote: &dyn Fn(&str) -> Quote) -> Vec<(usize, Quote, MState, bool)> {
        let mut shown: Vec<(usize, Quote, MState, bool)> = self
            .alerts
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let q = quote(&a.symbol);
                let live = q.0.filter(|p| p.is_finite() && *p > 0.0);
                let (state, provisional) = a.track.shown(live, self.halted.contains(&*a.symbol));
                (i, q, state, provisional)
            })
            .collect();
        let newest = |x: &(usize, Quote, MState, bool), y: &(usize, Quote, MState, bool)| {
            self.alerts[y.0]
                .at_ns
                .cmp(&self.alerts[x.0].at_ns)
                .then(y.0.cmp(&x.0))
        };
        if shown.len() > ROWS {
            shown.sort_by(|x, y| row_rank(x.2).cmp(&row_rank(y.2)).then(newest(x, y)));
            shown.truncate(ROWS);
        }
        shown.sort_by(newest);
        shown
    }

    /// Each flagged symbol's row as the Movers and Ross rows show it ([`RunnerRef`]): the first
    /// one the panel lists for it, i.e. its newest, at market time `now_ns`. The clients joined
    /// the panel themselves, on every render, in every panel. Empty with the board off.
    pub fn runner_refs(
        &self,
        now_ns: i64,
        quote: &dyn Fn(&str) -> Quote,
    ) -> HashMap<String, RunnerRef> {
        let mut out = HashMap::new();
        if !self.enabled {
            return out;
        }
        for (i, (last, _), _, _) in self.shown_rows(quote) {
            let a = &self.alerts[i];
            out.entry(a.symbol.to_string()).or_insert_with(|| {
                // The age from the ms the wire carries, as the Runners rows are stamped.
                let at_ms = a.at_ns / 1_000_000;
                RunnerRef {
                    kind: a.kind.as_str(),
                    at_ms,
                    price: a.price,
                    flame: (a.kind == AlertKind::Burst).then(|| {
                        crate::time_marks::flame_lit(a.price, last, now_ns - at_ms * 1_000_000)
                    }),
                }
            });
        }
        out
    }

    /// The frame without its type and clock: what decides whether an update is due.
    pub fn body(&self, quote: &dyn Fn(&str) -> Quote, levels: Levels<'_>) -> Value {
        let today = self.date.map(|d| self.summary(d));
        let known = self
            .runners()
            .filter(|a| a.outcome.settled || a.hit10())
            .count();
        let rows: Vec<Value> = self
            .shown_rows(quote)
            .into_iter()
            .map(|(i, (last, pc), state, provisional)| {
                let a = &self.alerts[i];
                let t = &a.track;
                let live = last.filter(|p| p.is_finite() && *p > 0.0);
                let now = live.unwrap_or(t.price);
                let high = t.high().max(live.unwrap_or(0.0));
                let from_high = (high > 0.0 && now.is_finite()).then(|| (now / high - 1.0) * 100.0);
                let move_1m =
                    (t.close_1m > 0.0 && now.is_finite()).then(|| (now / t.close_1m - 1.0) * 100.0);
                json!({
                    "id": a.id, "s": &*a.symbol, "at": a.at_ns / 1_000_000,
                    "p": a.price, "last": last, "pc": pc,
                    "score": (a.score * 100.0).round() / 100.0,
                    "reasons": a.reasons,
                    "outcome": {
                        "state": a.state(),
                        "gain": a.max_gain_pct().map(round2),
                        "drawdown": a.max_drawdown_pct().map(round2),
                        "partial": a.outcome.partial,
                        "gain_2h": a.max_gain_2h_pct().map(round2),
                        "drawdown_2h": a.max_drawdown_2h_pct().map(round2),
                        "gain_session": a.max_gain_session_pct().map(round2),
                        "rocket_later": t.later.is_some(),
                        "ran_later": a.ran_later(),
                    },
                    "state": state.as_str(),
                    "breakout_tracking": t.tracking_status(),
                    "state_since": t.since_ns / 1_000_000,
                    "provisional": provisional,
                    "from_flag_pct": t.pct(now).map(round2),
                    "from_high_pct": from_high.map(round2),
                    "move_1m_pct": move_1m.map(round2),
                    "pullback_depth_pct": (state == MState::Pullback)
                        .then(|| from_high.map(|x| round2(-x)))
                        .flatten(),
                    "levels": levels(&a.symbol),
                    "kind": a.kind.as_str(),
                    "burst": a.burst.as_deref().map(burst_json),
                    "crossing": self.crossings.get(&a.symbol).cloned().flatten(),
                    "spread_bp": self.spreads.get(&a.id).map(|s| s.0),
                    "thin": self.spreads.get(&a.id).filter(|s| s.1).map(|_| true),
                    "no_quote": self.no_quote.contains(&a.id).then_some(true),
                    "tape": self.layers.get(&a.id).and_then(|l| l.0.as_ref()),
                    "trend": self.layers.get(&a.id).and_then(|l| l.1.as_ref()),
                    "confidence": self.confident.contains(&a.id).then_some("high"),
                    "spike": self.spiking.contains(&a.id).then_some(true),
                    "also": a.also.iter().map(|x| json!({
                        "kind": x.kind.as_str(), "at": x.at_ns / 1_000_000,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let mode = match self.mode() {
            Threshold::Budget => "budget",
            Threshold::Fixed(_) => "fixed",
        };
        let mut rows = rows;
        for r in &mut rows {
            // A Runners flag carries no `burst` (older clients never saw the key).
            if let Some(m) = r.as_object_mut()
                && m.get("burst").is_some_and(Value::is_null)
            {
                m.remove("burst");
            }
            // A row without a crossing line carries no `crossing` (older clients never saw it).
            if let Some(m) = r.as_object_mut()
                && m.get("crossing").is_some_and(Value::is_null)
            {
                m.remove("crossing");
            }
            // A row with no fire-time spread carries no `spread_bp` (older clients never saw it).
            if let Some(m) = r.as_object_mut()
                && m.get("spread_bp").is_some_and(Value::is_null)
            {
                m.remove("spread_bp");
            }
            // Only a thinly traded row says so.
            if let Some(m) = r.as_object_mut()
                && m.get("thin").is_some_and(Value::is_null)
            {
                m.remove("thin");
            }
            // A row without a tape mark or trend tag carries neither key (older clients never
            // saw them; crate::tape).
            if let Some(m) = r.as_object_mut() {
                for k in ["tape", "trend"] {
                    if m.get(k).is_some_and(Value::is_null) {
                        m.remove(k);
                    }
                }
            }
            // Only a row with no live quote carries `no_quote` (always `true` when present).
            if let Some(m) = r.as_object_mut()
                && m.get("no_quote").is_some_and(Value::is_null)
            {
                m.remove("no_quote");
            }
            // Likewise a row without follow-ups carries no `also`.
            if let Some(m) = r.as_object_mut()
                && m.get("also")
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty)
            {
                m.remove("also");
            }
        }
        let mut v = json!({
            "enabled": self.enabled,
            "strategy": {
                "id": self.scorer.id(), "version": self.scorer.version(),
                "placeholder": self.scorer.placeholder(),
                "entry_band_micros": [features::SCORING_BAND_MICROS.0, features::SCORING_BAND_MICROS.1],
            },
            "mode": mode,
            "budget": self.policy.budget,
            "threshold": finite(self.threshold).map(|x| (x * 1000.0).round() / 1000.0),
            "today": {
                "date": self.date.map(|d| d.to_string()),
                "alerts": today.as_ref().map_or(0, |s| s.alerts),
                "hits": today.as_ref().map_or(0, |s| s.hits10),
                "hits30": today.as_ref().map_or(0, |s| s.hits30),
                "known": known,
                "ran_later": self.runners().filter(|a| a.ran_later()).count(),
            },
            "ran_later_pct": track::RAN_LATER_PCT,
            "days": self.days,
            "rows": rows,
        });
        // The N1 shadow's fires today (crate::n1_live): only while there are some, so an older
        // client, and a day without any, sees the frame it always did.
        if let Some(shadow) = self.n1.as_ref().and_then(|n| n.frame())
            && let Some(m) = v.as_object_mut()
        {
            m.insert("shadow".into(), shadow);
        }
        if let Some(b) = self.burst.as_ref()
            && let Some(m) = v.as_object_mut()
        {
            let p = b.policy();
            m.insert(
                "burst".into(),
                json!({
                    "enabled": true,
                    "threshold": (p.threshold * 10_000.0).round() / 10_000.0,
                    "per_day": p.per_day,
                    "today": self.alerts.iter().filter(|a| a.kind == AlertKind::Burst).count(),
                    "typical": {
                        "mfe30_med_pct": burst::TYPICAL_MFE30_MED_PCT,
                        "mae_med_pct": burst::TYPICAL_MAE_MED_PCT,
                        "cont10_pct": burst::TYPICAL_CONT10_PCT,
                        "cont20_pct": burst::TYPICAL_CONT20_PCT,
                        "fires_after_min": [burst::TYPICAL_FIRES_AFTER_MIN.0, burst::TYPICAL_FIRES_AFTER_MIN.1],
                    },
                }),
            );
        }
        v
    }
}

/// A burst row's `burst` object on the wire (packages/shared/src/rocket.ts).
fn burst_json(b: &BurstRow) -> Value {
    let o = &b.outcome;
    let c = o.cont();
    json!({
        "start": b.start_ns / 1_000_000,
        "start_price": finite(b.start_price),
        "gain_pct": b.gain_pct.map(round2),
        "move_pct": b.move_pct.map(round2),
        "rate_x": round2(b.rate_x),
        "new_highs": b.new_highs,
        "sweeps": b.sweeps,
        "buy_pct": round2(b.buy_pct),
        "outcome": {
            "state": o.state(),
            "c10": c[0], "c20": c[1], "c30": c[2],
            "stopped": o.stopped(),
            "mfe": finite(o.mfe_pct()).map(round2),
            "mae": finite(o.mae_pct()).map(round2),
            "settled": o.settled,
        },
    })
}

/// The frame for a market whose board is off (`ROCKET_WATCH=0`).
pub fn disabled_frame(kind: &str) -> String {
    json!({
        "type": kind, "t": null, "enabled": false, "strategy": null, "mode": "budget",
        "budget": 0, "threshold": null,
        "today": {"date": null, "alerts": 0, "hits": 0, "hits30": 0, "known": 0, "ran_later": 0},
        "ran_later_pct": track::RAN_LATER_PCT, "days": [], "rows": [],
    })
    .to_string()
}

/// The lowest price the precursor (R2) and Burst models were trained on: both studies used
/// $0.15–$25 and both take log price as a feature. The live floor is $0.10 since 75d6418, so an
/// alert below this scores an input outside the training data (a tree model treats it like the
/// lowest price it saw). Recorded on every alert line, so the scorecard and later studies can
/// separate these alerts instead of mixing them into the validated range (review, 2026-10-28).
pub const MODEL_TRAINING_MIN_PRICE: f64 = 0.15;

fn below_training_range(price: f64) -> bool {
    price.is_finite() && price < MODEL_TRAINING_MIN_PRICE
}

#[cfg(test)]
mod order_parity;
#[cfg(test)]
mod tests;
