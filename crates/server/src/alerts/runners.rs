//! Runners phone pushes (owner, 2026-10-22): the Runners board's new flags and breakouts reach
//! the phone while the app is closed. He missed CJMB (+95 % in ~30 minutes at 08:05 ET) because
//! the only Runners signal was on screen, or a local banner while the dashboard was open.
//!
//! The pipeline is the price alerts' own ([`super::push`]): same registered phones, same Expo
//! sender, batching, retries and token clean-up. What is Runners-specific lives here:
//!
//! - **What:** a [`Notice`] from the LIVE market's board (`crate::rocket`, "Phone pushes"): a new
//!   flag, a flagged row turning `breaking_out`, a new buying burst (`crate::rocket::burst`), a
//!   running entry (`crate::rocket::running`), a "Run +20%" entry (`crate::rocket::run`) or a
//!   "Fast move" entry (`crate::rocket::fast`). The
//!   market offers it to the alerts task with `try_send` after the core lock is released, so
//!   ingest and the board never wait on a push. A replay market never offers one.
//! - **Text** ([`message`]): the evidence in one line, short enough for a lock screen. Title
//!   "SYM · <source> · $price" ("Buying burst", "Running", "Run +20%", "Fast move"); body the %
//!   move and its
//!   window, then for a burst the research's odds ("typ. +13% max in 30 min, 1 in 4 reach +20%
//!   before −5%", the panel's Bursts line). The body always ends with a reference line of its
//!   own, "Alert $2.41 · +5% = $2.53" ([`LIMIT_REF_PCT`]; owner, 2026-10-23), and the push
//!   carries the "runners" category ([`CATEGORY_ID`]) whose "Copy ticker" button the phone
//!   registers. One text for every surface: the phone push, the desktop and web `runners.notice`
//!   and the watch (which mirrors the phone).
//! - **Who:** each registered phone opts in per kind, on the device record
//!   (`push-devices.json`, sent in `push.register`): new flags ON by default, breakouts OFF,
//!   bursts, running, run and fast-move entries ON (owner, 2026-10-22: "I don't wanna lose opportunities
//!   because I'm away from my phone").
//!   Per device rather than synced because it is about which phone makes noise, exactly like the
//!   token itself.
//! - **Every panel event backed by evidence** (owner, 2026-10-23), through this same pipeline
//!   and text: a Runners stock entering a volume shelf ([`NoticeKind::Shelf`], `crate::zones`;
//!   held / lost outcomes never notify), a later Runners path on a stock that already has a row
//!   ([`NoticeKind::FollowUp`], `crate::rocket` "Follow-ups"), a Ross or Signals MP5 episode
//!   reaching "Crossing" (on) or "At trigger" (off) (`crate::cue_notices`, which also explains
//!   the Ross/Signals dedupe: one episode is one notice, the Ross kind, wanted through either
//!   switch) and a Halt watcher gauge appearing ([`NoticeKind::Halt`], off). The data's `kind`
//!   is [`data_kind`] (`ross.crossing`, `signals.trigger`, `halt.watch`, …), every push the
//!   same "runners" category.
//! - **Exchange halts** (plan "halt sounds", 2026-11-16): a covered stock's Halted and Resumed
//!   ([`NoticeKind::Halted`], [`NoticeKind::Resumed`], both on; `halt.halted` / `halt.resumed`)
//!   come from `super::halts` and take this same delivery and these same limits; their text is
//!   `trading_message`'s, without the reference line.
//! - **Every distinct event is delivered** (owner, 2026-10-30: "I don't want to keep missing
//!   alerts because they weren't delivered to my phone"). Each notice with an
//!   [`crate::rocket::Notice::event_id`] not sent before goes to every recipient whose switch for
//!   its kind is on. There is no per-stock gap and no merging. TNMG 2026-10-30 lost two: a
//!   Follow-up at 7:49:45 held as `symbol_limit` ("same stock notified moments earlier") 13 s
//!   after its pullback notice, and a breakout ("15s new high since alert") at 7:19:30 held as
//!   `merged`, within 30 s of its flag. This reverses, for phone delivery, the 2026-10-26 WFF
//!   decision (Running, Fast move and Breakout within 14 s merged into one push) and drops the
//!   per-stock gaps of 2026-10-23 (10 minutes, 2 for new evidence). A burst on one stock stacks on
//!   the phone instead: iOS groups a stock's pushes by `threadId` (`super::push`); Android groups
//!   an app's notifications itself (Expo's push API has no Android group field, and its `tag` and
//!   `collapseId` REPLACE a notification, which is exactly the loss this rule forbids).
//! - **Limits**, checked in this order (the first that applies holds it back; logged, never
//!   sent later). These are the only ones:
//!   0. this event was sent already (persisted, so a restart cannot repeat one) → `duplicate`;
//!   1. no recipient opted in for this kind → `no_device`;
//!   2. the price alerts' quiet hours (`alerts.prefs`, ET wall time, the owner's own setting) →
//!      `quiet_hours`;
//!   3. the notice is over [`MAX_AGE_MS`] (3 minutes) old, i.e. a catch-up after a stall →
//!      `stale`;
//!   4. only with "Hide repeat alerts" on (`alerts.prefs` `hideRepeats`, owner 2026-11-22,
//!      **default off**): the same stock was already sent on this path less than
//!      [`REPEAT_WINDOW_MS`] (5 minutes) before this notice's event time → `repeat`. Exchange
//!      halts and resumptions are never repeats (they are safety notices, not alerts). The last
//!      send per stock is kept whether the setting is on or not, so turning it on mid-session
//!      applies at once. It measures against what was *sent*, so a held notice never starts a
//!      window. Research v2 (W2-REPORT §3) found this cuts alerts by 38 % at a loss of
//!      precision: repeats land on real runners. It is the 2026-10-30 rule's one opt-in exception.
//!
//!   5. (4a) "Group repeat alerts" (`alerts.prefs` `groupRepeats`, owner 2026-11-25, **default on**):
//!      a later notice of the same stock, of the same [`group_family`], in the same part of the
//!      session ([`session_part`]: pre-market, regular, after hours) as one already sent ->
//!      `grouped`. The first of each family per part still rings; the rest reach the desktop and
//!      web as a silent `runners.grouped` frame ([`grouped_frame`]) that updates the stock's card
//!      (count and latest). AKAN 11-24: 47 pushes, and the actionable one (the 09:33 breakout,
//!      +70 % still ahead) was the first regular-session breakout, which this keeps; the 33
//!      trigger / crossing repeats after it are what it folds. New flags, bursts, running, run,
//!      fast-move rows, exchange halts and the research streams are never grouped (each is one
//!      per stock per day, or a safety notice, already). `false` restores the 2026-10-30 rule.
//!      New high (owner, 2026-11-25, after STAK): a notice the grouping would hold still rings
//!      when its price is at least [`GROUP_NEW_HIGH_PCT`] above the last one of its key that was
//!      actually sent, and that one becomes the key's new reference. STAK 11-25 ran $2.91 ->
//!      $6.60 in 13 minutes and the phone got only the $2.91 breakout. 15 % was picked up front,
//!      not tuned (research rules: nothing from 2026-10-21 on may tune it).
//!
//!   Before all of them, on both paths and in the practice market alike: an exchange-traded fund's
//!   setup alert ([`fund_held`]) -> `fund`. A 2x single-stock ETF repeats its stock's move, often
//!   as two or three alerts in the same second. Of the 9,810 pushes of 2026-11-25..12-24, 617
//!   were these: 4.9 % reached +10 % before -5 % against 19.7 % for companies, and none of the 494
//!   stock-days that went on to gain 20 % is lost without them. Its bursts, runs, halts and model
//!   picks still ring, and every one stays on the panels and in the ledger.
//!
//!   On the phone only, after those: a spread of 5 % or more at the alert ([`wide_held`]) ->
//!   `wide_spread` (owner, 2026-12-26). Bought at the ask and sold at the bid those lost about 8 %
//!   (5-10 %) and 19 % (wider) each over the same 9,810 pushes. A stock's first alert of the day
//!   rings whatever its spread ([`RunnersDelivery::first_today`]; owner, the same day): with "At
//!   trigger" off the phone too, 35 of 486 stock-days that ran 20 % within half an hour of an
//!   alert had no phone alert at all; this leaves 1, for 303 pushes a day instead of 267. The
//!   desktop, web, panels and ledger keep every held one. An early burst (eb-1) is never held so:
//!   it is a heads-up on a thin stock, and its text states the spread.
//!
//!   None of these looks at the anti-spike guard (`super::spike`): "Warn on sudden spikes"
//!   (`alerts.prefs` `warnSpikes`, default on) only marks a notice, it holds nothing (owner,
//!   2026-11-28; a phone hold `spike` was built first and never shipped).
//!
//!   Ledger lines written before 2026-10-30 may also say `symbol_limit` or `merged`; the
//!   Insights log still words them.
//!
//!   There is NO daily cap (owner, 2026-10-23: "always send out notifications as long as the
//!   evidence of such events supports it"). Volume is bounded by the detectors themselves (one
//!   row per stock per day per path, one follow-up per path per row, one pullback setup per stock
//!   per day); the day's count is still kept (`sent_today`) for the logs and the scorecard.
//!
//! - **Desktop and web** (owner, 2026-10-23: the phone's notifications there too): every notice
//!   is decided a second time for the open desktop and web clients ([`desk_frame`]), with the
//!   same limits but its own memory (`runners-desk.json`). Their "devices" are the connections
//!   that sent `runners.notify` with this kind on (`super::DeskKinds`, the phone's defaults); a
//!   Send goes to every socket as a `runners.notice` frame carrying [`message`]'s title and body,
//!   and each client shows it as a system notification if its own switch is on. Each event is its
//!   own notification there too (the frame's `id` is its tag); nothing updates or replaces an
//!   earlier one.
//!
//! - **Latency** (target: under 5 s from the triggering trade to Expo): a Runners push skips the
//!   push task's batch window ([`super::push`]) and, once Expo took it, logs `runners push:
//!   latency` with `exec_ns` (the triggering print, when the source knows it: a "Run +20%" row),
//!   `decided_ns` (the board's row), `queued_ns` (handed to the push task) and `expo_ns`, and the
//!   three legs in ms. Where the sources decide: a "Run +20%" row within about a second of the
//!   print that makes it (`crate::zones`, "Early fire"; 1–2 s with the 2-print guard), a burst
//!   at 5 s boundaries checked 1 s after (up to ~6 s after the print), a running entry and an R2
//!   flag at 15 s barriers (up to ~15 s after the print), a fast move at the end of its second.
//!   The board decides each ~50 ms after that moment (`crate::market::ROCKET_SETTLE`, the
//!   rocket task; it was 250 ms to 1.25 s on the 1 Hz broadcast tick), so `board_to_queue` is
//!   that plus the alerts task.
//!
//!   The count and the events already sent are kept in `runners-push.json` beside the devices,
//!   so a redeploy cannot send an event twice. They are separate from the price alerts' phone
//!   budget: a busy Runners morning must not silence a price alert the owner set himself.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::model::Prefs;
use crate::rocket::{AlertKind, Notice, NoticeDetail, NoticeKind};

/// A notice older than this when it reaches the task is not pushed (`stale`): it can only be a
/// catch-up after a stall (a blocked task, a restart replaying a queue), and news about a move
/// minutes ago is noise on a lock screen. The slowest normal path decides well inside it: a
/// running entry, an R2 flag or a breakout at a 15 s barrier (up to ~16 s after the print), a
/// burst ~6 s, a Run +20% row ~2 s, a pullback or crossing at its transition (module docs,
/// "Latency").
pub const MAX_AGE_MS: i64 = 3 * 60_000;
/// "Hide repeat alerts" (module docs, "Limits" 4): a notice this soon after the last one sent for
/// the same stock on the same path is a repeat. Research v2's 5 minutes.
pub const REPEAT_WINDOW_MS: i64 = 5 * 60_000;
const FILE: &str = "runners-push.json";
/// The desktop and web notifications' own memory ([`desk_frame`]): kept apart from the phones'
/// so a notice the phones held (none opted in) still reaches an open desktop, and the reverse;
/// the limits themselves are the same.
pub const DESK_FILE: &str = "runners-desk.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Send,
    Held(Hold),
}

/// Why a notice was not sent (module docs, "Limits"). Older ledger lines also carry
/// `symbol_limit` and `merged`, the per-stock gap and merge removed on 2026-10-30; the Insights
/// log still words them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    NoDevice,
    QuietHours,
    Stale,
    /// This event was already sent (its [`crate::rocket::Notice::event_id`]).
    Duplicate,
    /// Its detector is switched off at runtime (`super::detectors`): it still ran and
    /// is ledgered as a would-be alert.
    SwitchedOff,
    /// rw-mp5-1's G9 gate failed on this Signals crossing, or the day was not watched whole
    /// (`crate::mp5_gate`; the ledger line's `gate` says which).
    Mp5Gate,
    /// rw-mp5-1: a B0 alert of the same stock came within 5 s of this Signals crossing
    /// (`crate::mp5_gate`), the same move already told.
    Mp5Dedup,
    /// "Hide repeat alerts" was on and the same stock was sent within [`REPEAT_WINDOW_MS`]
    /// (module docs, "Limits" 4).
    Repeat,
    /// "Group repeat alerts" (default on): the same stock's same [`group_family`] was already
    /// sent in this [`session_part`] (module docs, "Limits" 4a). Folded into its card.
    Grouped,
    /// A setup alert on an exchange-traded fund ([`fund_held`]).
    Fund,
    /// Phone only: the spread at the alert is as wide as the move it hopes for ([`wide_held`]).
    WideSpread,
}

/// Whether the phone stays quiet for a fire-time spread this wide (owner, 2026-12-26; module docs,
/// "Limits"), unless it is the stock's first alert of the day. An unknown spread is not a wide one.
pub fn wide_held(spread_bp: Option<i32>) -> bool {
    spread_bp.is_some_and(|bp| bp >= WIDE_SPREAD_BP)
}

/// Whether a notice of `kind` is held for an exchange-traded fund (module docs, "Limits").
/// `name` is the asset's; without one it is treated as a company.
pub fn fund_held(kind: NoticeKind, name: Option<&str>) -> bool {
    matches!(
        kind,
        NoticeKind::SignalsTrigger
            | NoticeKind::SignalsCrossing
            | NoticeKind::Fast
            | NoticeKind::Breakout
            | NoticeKind::Pullback
            | NoticeKind::PullbackCrossing
            | NoticeKind::FollowUp
    ) && name.is_some_and(market_events::universe::is_fund_name)
}

impl Hold {
    pub fn code(self) -> &'static str {
        match self {
            Hold::NoDevice => "no_device",
            Hold::QuietHours => "quiet_hours",
            Hold::Stale => "stale",
            Hold::Duplicate => "duplicate",
            Hold::SwitchedOff => "switched_off",
            Hold::Mp5Gate => "mp5_gate",
            Hold::Mp5Dedup => "mp5_dedup",
            Hold::Repeat => "repeat",
            Hold::Grouped => "grouped",
            Hold::Fund => "fund",
            Hold::WideSpread => "wide_spread",
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// The ET trading day the count belongs to, `YYYY-MM-DD`.
    #[serde(default)]
    day: String,
    #[serde(default)]
    sent: u32,
    /// Today's events already sent ([`crate::rocket::Notice::event_id`]): never twice. (A file
    /// written before 2026-10-30 also has the gaps' `last_by_symbol`, `last_by_kind` and the
    /// merge's `first_push`; serde skips them.)
    #[serde(default)]
    sent_ids: HashSet<String>,
    /// Today's last sent event time (epoch ms) per stock, for "Hide repeat alerts". Its own
    /// name: the pre-2026-10-30 `last_by_symbol` had another shape.
    #[serde(default)]
    repeat_last: std::collections::HashMap<String, i64>,
    /// Today's sent `SYMBOL|family|part` keys ("Group repeat alerts"): the first of each rang.
    #[serde(default)]
    grouped_first: HashSet<String>,
    /// Today's price of the last notice actually sent per `SYMBOL|family|part` key: the
    /// reference a grouped notice must clear by [`GROUP_NEW_HIGH_PCT`] to ring anyway. A key
    /// sent before this field existed has none, so it stays grouped as before.
    #[serde(default)]
    grouped_ref: std::collections::HashMap<String, f64>,
    /// Today's notices per stock that were sent or grouped: the card's count.
    #[serde(default)]
    count_by_symbol: std::collections::HashMap<String, u32>,
}

/// The Runners side's memory: today's count and the events already sent, persisted.
#[derive(Debug, Default)]
pub struct RunnersDelivery {
    dir: Option<PathBuf>,
    file: &'static str,
    s: Saved,
}

impl RunnersDelivery {
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// The phones' memory (`runners-push.json`).
    pub fn open(dir: &Path) -> Self {
        Self::open_file(dir, FILE)
    }

    /// The same memory under another file ([`DESK_FILE`] for the desktop and web notices).
    pub fn open_file(dir: &Path, file: &'static str) -> Self {
        let s = std::fs::read(dir.join(file))
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .unwrap_or_default();
        RunnersDelivery {
            dir: Some(dir.to_owned()),
            file,
            s,
        }
    }

    fn save(&self) {
        let Some(dir) = &self.dir else { return };
        let file = self.file;
        let res = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            let tmp = dir.join(format!("{file}.tmp"));
            std::fs::write(
                &tmp,
                serde_json::to_vec(&self.s).map_err(std::io::Error::other)?,
            )?;
            std::fs::rename(&tmp, dir.join(file))
        })();
        if let Err(e) = res {
            tracing::warn!(error = %e, "runners push: save failed");
        }
    }

    pub fn sent_today(&self, today: NaiveDate) -> u32 {
        if self.s.day == today.to_string() {
            self.s.sent
        } else {
            0
        }
    }

    /// The decision for one notice (module docs, "Limits"). `devices` = recipients that want its
    /// kind; `at` = when it happened, `now` = now (epoch ms); `today` / `et_minute` = the ET day
    /// and minute of the day at `now`. A Send goes to every one of the `devices`.
    #[allow(clippy::too_many_arguments)]
    pub fn decide(
        &mut self,
        event_id: &str,
        devices: usize,
        prefs: &Prefs,
        at: i64,
        now: i64,
        today: NaiveDate,
        et_minute: u32,
    ) -> Decision {
        self.decide_for(
            event_id, None, None, None, devices, prefs, at, now, today, et_minute,
        )
    }

    /// [`RunnersDelivery::decide`] for a notice of stock `repeat_of`, which "Hide repeat alerts"
    /// may hold (module docs, "Limits" 4); `None` is never a repeat (a halt notice). `family` is
    /// its [`group_family`]: with a stock and "Group repeat alerts" on, a family already sent in
    /// this [`session_part`] is held `grouped` (4a), unless its `price` is a new high: at least
    /// [`GROUP_NEW_HIGH_PCT`] above the price of the last one of that key that was sent.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_for(
        &mut self,
        event_id: &str,
        repeat_of: Option<&str>,
        family: Option<&str>,
        price: Option<f64>,
        devices: usize,
        prefs: &Prefs,
        at: i64,
        now: i64,
        today: NaiveDate,
        et_minute: u32,
    ) -> Decision {
        let day = today.to_string();
        if self.s.day != day {
            self.s.day = day;
            self.s.sent = 0;
            // An event belongs to its day.
            self.s.sent_ids.clear();
            self.s.repeat_last.clear();
            self.s.grouped_first.clear();
            self.s.grouped_ref.clear();
            self.s.count_by_symbol.clear();
        }
        if self.s.sent_ids.contains(event_id) {
            return Decision::Held(Hold::Duplicate);
        }
        if devices == 0 {
            return Decision::Held(Hold::NoDevice);
        }
        if prefs.quiet.is_some_and(|q| q.contains(et_minute)) {
            return Decision::Held(Hold::QuietHours);
        }
        if now - at > MAX_AGE_MS {
            return Decision::Held(Hold::Stale);
        }
        let group_key = match (repeat_of, family) {
            (Some(sym), Some(f)) => Some(format!("{sym}|{f}|{}", session_part(et_minute))),
            _ => None,
        };
        let price = price.filter(|p| p.is_finite() && *p > 0.0);
        if prefs.group_repeats
            && let Some(k) = &group_key
            && self.s.grouped_first.contains(k)
            && !is_new_high(price, self.s.grouped_ref.get(k).copied())
        {
            if let Some(sym) = repeat_of {
                *self.s.count_by_symbol.entry(sym.to_owned()).or_insert(0) += 1;
            }
            // Marked as handled: the same event must not ring later either.
            self.s.sent_ids.insert(event_id.to_owned());
            self.save();
            return Decision::Held(Hold::Grouped);
        }
        if prefs.hide_repeats
            && let Some(sym) = repeat_of
            && self
                .s
                .repeat_last
                .get(sym)
                .is_some_and(|&last| (0..REPEAT_WINDOW_MS).contains(&(at - last)))
        {
            return Decision::Held(Hold::Repeat);
        }
        if let Some(sym) = repeat_of {
            let last = self.s.repeat_last.entry(sym.to_owned()).or_insert(at);
            *last = (*last).max(at);
            *self.s.count_by_symbol.entry(sym.to_owned()).or_insert(0) += 1;
        }
        if let Some(k) = group_key {
            // The last sent price is the reference (a sent new high moves it up).
            match price {
                Some(p) => self.s.grouped_ref.insert(k.clone(), p),
                None => self.s.grouped_ref.remove(&k),
            };
            self.s.grouped_first.insert(k);
        }
        self.s.sent += 1;
        self.s.sent_ids.insert(event_id.to_owned());
        self.save();
        Decision::Send
    }
}

impl RunnersDelivery {
    /// Nothing about `symbol` has been sent on `today` yet. ([`Self::count_for`] alone still holds
    /// yesterday's until the first decision of a new day.)
    pub fn first_today(&self, symbol: &str, today: NaiveDate) -> bool {
        self.s.day != today.to_string() || self.count_for(symbol) == 0
    }

    /// Today's notices for `symbol` that were sent or grouped (the card's count; 0 = none yet).
    pub fn count_for(&self, symbol: &str) -> u32 {
        self.s.count_by_symbol.get(symbol).copied().unwrap_or(0)
    }
}

/// "Group repeat alerts" new high (module docs, "Limits" 4a; owner 2026-11-25 after STAK): a
/// notice the grouping would hold still rings when its price is at least this many percent above
/// the last sent one of its stock, family and session part. Picked up front, never tuned.
pub const GROUP_NEW_HIGH_PCT: f64 = 15.0;

/// `price` clears the key's last sent `reference` by [`GROUP_NEW_HIGH_PCT`]; false when either
/// is unknown.
fn is_new_high(price: Option<f64>, reference: Option<f64>) -> bool {
    match (price, reference) {
        (Some(p), Some(r)) if r > 0.0 => p >= r * (1.0 + GROUP_NEW_HIGH_PCT / 100.0),
        _ => false,
    }
}

/// The "Group repeat alerts" family of a notice kind (module docs, "Limits" 4a), `None` for the
/// kinds that are never grouped: one row per stock per day already (new flag, burst, running,
/// run, fast move), exchange halts (safety notices) and the research streams (their own
/// once-per-day rules).
pub fn group_family(kind: NoticeKind) -> Option<&'static str> {
    use NoticeKind as K;
    match kind {
        K::Breakout => Some("breakout"),
        K::FollowUp => Some("followup"),
        K::RossCrossing
        | K::SignalsCrossing
        | K::RossTrigger
        | K::SignalsTrigger
        | K::Pullback
        | K::PullbackCrossing => Some("mp5"),
        K::Shelf => Some("shelf"),
        K::Halt => Some("halt.watch"),
        _ => None,
    }
}

/// The part of the ET session a minute of the day falls in, for "Group repeat alerts": the
/// pre-market (before 09:30), the regular session (09:30-16:00) and after hours. A stock's first
/// breakout of the regular session rings even after a pre-market one.
pub fn session_part(et_minute: u32) -> &'static str {
    match et_minute {
        m if m < 9 * 60 + 30 => "pre",
        m if m < 16 * 60 => "regular",
        _ => "after",
    }
}

/// The silent `runners.grouped` frame for a notice "Group repeat alerts" folded (module docs,
/// "Limits" 4a): the same fields as [`desk_frame`] plus the stock's `count` today. A client
/// updates that stock's card with it (latest text, count) and never notifies; older clients
/// ignore the type.
pub fn grouped_frame(n: &Notice, count: u32) -> String {
    counted(desk_frame(n), "runners.grouped", count)
}

/// [`desk_frame`] with the stock's `count` today (this notice included): the card's "n alerts
/// today". Additive; older clients ignore it.
pub fn desk_frame_counted(n: &Notice, count: u32) -> String {
    counted(desk_frame(n), "runners.notice", count)
}

fn counted(frame: String, kind: &str, count: u32) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(&frame) else {
        return frame;
    };
    v["type"] = Value::from(kind);
    v["count"] = Value::from(count);
    v.to_string()
}

/// The reference line's step above the alert price, in percent (owner, 2026-10-23). A Fast-move
/// push for YMAT said $2.41 within 1.4 s of the move; a limit at $2.48 never filled while the
/// stock ran to $3.55+ in about a minute. The line ("Alert $2.41 · +5% = $2.53") saves working
/// out, under time pressure, a price that is still marketable a few seconds later. It is a
/// reference, not advice: the text never says "buy" or "limit", and StockWatcher never places
/// orders.
pub const LIMIT_REF_PCT: f64 = 5.0;

/// The longest body a Runners notification carries. Android shows all of it once expanded
/// (BigTextStyle); a lock screen or a watch cuts it anyway. Past this, [`message`] drops the
/// evidence's last clauses, never the reference line.
pub const MAX_BODY_CHARS: usize = 110;

/// The notification category of every Runners push (Expo `categoryId`, set in
/// `super::push::expo_message`): the phone registers it at startup with its "Copy ticker" action
/// (apps/mobile src/notifications/copyTicker.ts `RUNNERS_CATEGORY_ID`; the two must match).
pub const CATEGORY_ID: &str = "runners";

/// `p` on its instrument's tick: $0.0001 below $1, $0.01 from $1 (Reg NMS Rule 612's minimum
/// quoting increments). Half up; the snap to a millionth of a tick first absorbs the binary error
/// that would otherwise round 24.50 × 1.05 = 25.725 down to $25.72.
fn on_tick(p: f64) -> f64 {
    let tick = if p >= 1.0 { 0.01 } else { 0.0001 };
    let ticks = ((p / tick) * 1e6).round() / 1e6;
    ticks.round() * tick
}

/// "Alert $2.41 · +5% = $2.53": the alert price and [`LIMIT_REF_PCT`] above it, both on tick
/// (the second on its own tick: $0.9999 → $1.05).
pub fn price_line(price: f64) -> String {
    let at = on_tick(price);
    let up = on_tick(at * (1.0 + LIMIT_REF_PCT / 100.0));
    format!(
        "Alert {} · +{LIMIT_REF_PCT:.0}% = {}",
        dollars(at),
        dollars(up)
    )
}

/// A spread this wide is as big as the reference move itself ([`LIMIT_REF_PCT`], in bp).
const WIDE_SPREAD_BP: i32 = (LIMIT_REF_PCT * 100.0) as i32;

/// The evidence, then the reference line on a line of its own (separate in the expanded
/// notification on Android, Windows and the browser). Evidence too long for [`MAX_BODY_CHARS`]
/// loses its last " · " clauses first (a burst's research odds), down to its first.
///
/// The fire-time spread (`crate::spread`, owner 2026-11-19) ends the reference line when it is
/// known: "Alert $2.41 · +5% = $2.53 · spread 1.6%". It belongs beside the price because it is
/// what buying at that price costs (about 2.85 pp a round trip on these names, against +0.2 % of
/// edge); it outranks the evidence's last clauses for the room. Unknown, it is simply absent.
///
/// From [`WIDE_SPREAD_BP`] the "+5% =" price is gone and the line says why: "Alert $10.50 · spread
/// 47.9% eats a +5% move". Bought at the ask and sold at the bid, the stock would have to rise by
/// the whole spread to break even, so a price 5 % up was a target that still lost money. One push
/// in eight is this wide (1,275 of 9,810, 2026-11-25..12-24).
fn with_price_line(evidence: String, price: f64, spread_bp: Option<i32>) -> String {
    // No price known (never expected from the board): no line rather than "$0.0000".
    if !(price.is_finite() && price > 0.0) {
        return evidence;
    }
    let mut line = price_line(price);
    if let Some(bp) = spread_bp {
        let spread = spread_pct(bp);
        if bp >= WIDE_SPREAD_BP {
            line = format!(
                "Alert {} · spread {spread} eats a +{LIMIT_REF_PCT:.0}% move",
                dollars(on_tick(price))
            );
        } else {
            line.push_str(" · spread ");
            line.push_str(&spread);
        }
    }
    let room = MAX_BODY_CHARS.saturating_sub(line.chars().count() + 1);
    let mut ev = evidence;
    while ev.chars().count() > room {
        match ev.rfind(" · ") {
            Some(i) => ev.truncate(i),
            None => break,
        }
    }
    if ev.is_empty() {
        line
    } else {
        format!("{ev}\n{line}")
    }
}

/// A spread in basis points as a percentage, as every client shows it (packages/shared
/// `spread.ts` `spreadPct`, the same rule): two decimals under 1 % ("0.42%"), where the cost
/// bands' 100 bp edge sits, one from 1 % ("2.1%").
pub fn spread_pct(bp: i32) -> String {
    let p = f64::from(bp) / 100.0;
    if bp < 100 {
        format!("{p:.2}%")
    } else {
        format!("{p:.1}%")
    }
}

/// "$2.45", "$0.4321".
fn dollars(p: f64) -> String {
    if p >= 1.0 {
        format!("${p:.2}")
    } else {
        format!("${p:.4}")
    }
}

/// A price as the Runners notices print it ("$1.86" for 1.855: on its tick, half away from
/// zero, then cents at or above $1 and four places below). The Insights ticker page shows each
/// row's price this way when the notice's title does not carry one, so a row never disagrees with
/// the push it stands for.
pub fn notice_price(p: f64) -> String {
    dollars(on_tick(p))
}

/// The `kind` in the push's data (apps/mobile src/notifications/route.ts reads it).
pub fn data_kind(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::New => "runners.new",
        NoticeKind::Breakout => "runners.breakout",
        NoticeKind::Burst => "runners.burst",
        NoticeKind::Running => "runners.running",
        NoticeKind::Run => "runners.run",
        NoticeKind::Fast => "runners.fast",
        NoticeKind::Shelf => "runners.shelf",
        NoticeKind::FollowUp => "runners.followup",
        NoticeKind::RossCrossing => "ross.crossing",
        NoticeKind::SignalsCrossing => "signals.crossing",
        NoticeKind::RossTrigger => "ross.trigger",
        NoticeKind::SignalsTrigger => "signals.trigger",
        NoticeKind::Halt => "halt.watch",
        // One switch for both stages; the data's `stage` tells them apart.
        NoticeKind::Pullback | NoticeKind::PullbackCrossing => "runners.pullback",
        // Exchange halts (`super::halts`): not a Runners kind, but the same delivery and frame.
        NoticeKind::Halted => "halt.halted",
        NoticeKind::Resumed => "halt.resumed",
        // The N1 shadow (`crate::n1_live`): its own namespace, so nothing reads it as a
        // production Runners path.
        NoticeKind::N1 => "shadow.n1",
        // T2-c4 (`crate::c4_live`): F1u is a research detector like N1; the HALT add-on is the
        // Halt watcher's own gauge, so it stays in the halt namespace.
        NoticeKind::F1u => "shadow.f1u",
        NoticeKind::HaltBull => "halt.bull",
        // Research v2's x-halt-1 (`crate::xhalt_live`): about an exchange halt's reopen, so the
        // halt namespace, apart from the plain `halt.resumed` status notice.
        NoticeKind::ResumedUp => "halt.resumed_up",
        // Research v2 (outputs/stockwatcher-research-v2, owner 2026-11-22): its own namespace,
        // so each shipped finalist is counted apart in the ledger and the Insights log.
        NoticeKind::XFloat => "v2.xfloat",
        // The v2 research finalists (`crate::gap_ctx`): their own namespace, so nothing reads
        // them as a production Runners path.
        NoticeKind::XGap => "v2.xgap",
        NoticeKind::XCtx => "v2.xctx",
        // The v2 rework-2 finalists (`crate::rw2_live`), in the same namespace.
        NoticeKind::VwapReclaim => "v2.vwapr",
        NoticeKind::LevelBreak => "v2.level",
        // research v2 b-good-2 (`crate::bgood`): a model's pick, not a Runners path.
        NoticeKind::BGood => "model.pick",
        // contest round 2's l-stack-1 (`crate::lstack`): a model's pick too, so the same data
        // kind (clients show it as a model pick); `data.detector` tells the two apart.
        NoticeKind::LStack => "model.pick",
        // ec-1 (`crate::early_climb`): its own label, under the model-picks switch.
        NoticeKind::EarlyClimb => "v2.early",
        // wk-1 (`crate::early_climb::waking`), under the same switch.
        NoticeKind::Waking => "v2.wake",
        NoticeKind::FlatBurst => "v2.flatburst",
        NoticeKind::Flag => "v2.flag",
        NoticeKind::ThinBurst => "v2.thinburst",
    }
}

/// "$112K", "$1.4M": a window's dollars for a lock screen.
fn money(d: f64) -> String {
    if d >= 1e6 {
        format!("${:.1}M", d / 1e6)
    } else {
        format!("${:.0}K", (d / 1e3).round())
    }
}

/// "8.2M", "950K": a share count for a lock screen.
fn share_count(n: f64) -> String {
    if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else {
        format!("{:.0}K", (n / 1e3).round())
    }
}

/// "+18.2% in 6 min" (under a minute: "in 45 s").
fn moved(p: f64, min: f64) -> String {
    let min = min.max(0.0);
    if min < 1.0 {
        format!("{p:+.1}% in {:.0} s", min * 60.0)
    } else {
        format!("{p:+.1}% in {:.0} min", min.round())
    }
}

/// Title, body and data of the push for one notice (module docs, "Text"): the ONE place every
/// surface's text comes from (phone, watch, desktop, web). The data's `symbol` is what a tap or
/// click opens the chart for.
pub fn message(n: &Notice) -> (String, String, Value) {
    match n.kind {
        NoticeKind::New
        | NoticeKind::Breakout
        | NoticeKind::Burst
        | NoticeKind::Running
        | NoticeKind::Run
        | NoticeKind::Fast => runner_message(n),
        NoticeKind::Halted | NoticeKind::Resumed => trading_message(n),
        _ => panel_message(n),
    }
}

/// "5 min", "45 s", "1 h 12 min": a halt's length.
fn duration(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", (s + 30) / 60)
    } else {
        let m = (s + 30) / 60;
        format!("{} h {} min", m / 60, m % 60)
    }
}

/// An exchange halt or resumption (`super::halts`; plan "halt sounds", 2026-11-16):
/// "XLAB · Halted · $2.76" over "LULD pause · +42.3% on the day", and "XLAB · Resumed · $3.10"
/// over "Halted 5 min · +12.3% from $2.76". No reference line: there is no entry to price, the
/// news is the trading state. A fact the server does not know is left out, never guessed. The
/// data's `sound` is the event's default sound key (a phone's push carries its own choice).
fn trading_message(n: &Notice) -> (String, String, Value) {
    let halted = n.kind == NoticeKind::Halted;
    let title = format!(
        "{} · {}{}",
        n.symbol,
        if halted { "Halted" } else { "Resumed" },
        title_price(n.price)
    );
    let t = match &n.detail {
        Some(NoticeDetail::Trading(t)) => Some(t),
        _ => None,
    };
    let mut parts: Vec<String> = Vec::new();
    if halted {
        parts.push(t.map_or_else(|| "Trading halt".to_owned(), |t| t.reason.clone()));
        if let Some(p) = t.and_then(|t| t.day_pct).filter(|p| p.is_finite()) {
            parts.push(format!("{p:+.1}% on the day"));
        }
    } else if let Some(t) = t {
        if let Some(ms) = t.halted_ms {
            parts.push(format!("Halted {}", duration(ms)));
        }
        if t.no_print {
            parts.push("no print yet".to_owned());
        } else if let Some(h) = t.halt_price.filter(|h| h.is_finite() && *h > 0.0)
            && n.price.is_finite()
            && n.price > 0.0
        {
            let h = on_tick(h);
            parts.push(format!(
                "{:+.1}% from {}",
                (on_tick(n.price) / h - 1.0) * 100.0,
                dollars(h)
            ));
        }
    }
    if parts.is_empty() {
        parts.push("Trading resumed".to_owned());
    }
    let mut data = json!({
        "symbol": n.symbol,
        "kind": data_kind(n.kind),
        "alert_id": n.alert_id,
        "sound": t.map_or(if halted { super::halts::DEFAULT_HALTED_SOUND } else { super::halts::DEFAULT_RESUMED_SOUND }, |t| t.sound),
    });
    if t.is_some_and(|t| t.test) {
        data["test"] = Value::Bool(true);
    }
    (title, parts.join(" · "), data)
}

/// " · $2.45", or nothing without a usable price.
fn title_price(price: f64) -> String {
    if price.is_finite() && price > 0.0 {
        format!(" · {}", dollars(on_tick(price)))
    } else {
        String::new()
    }
}

/// "3 min ago", "40 s ago".
fn ago(from_ns: i64, to_ns: i64) -> String {
    let s = (to_ns - from_ns).max(0) / 1_000_000_000;
    if s < 60 {
        format!("{s} s ago")
    } else {
        format!("{} min ago", (s + 30) / 60)
    }
}

/// "$0.38–0.42", "$2.10–2.25": a range on its tick, trailing zeros trimmed to cents.
fn range(lo: f64, hi: f64) -> String {
    let fmt = |p: f64| {
        let p = on_tick(p);
        let mut s = if p >= 1.0 {
            format!("{p:.2}")
        } else {
            format!("{p:.4}")
        };
        while s.ends_with('0') && s.len() - s.find('.').unwrap_or(s.len()) > 3 {
            s.pop();
        }
        s
    };
    format!("${}–{}", fmt(lo), fmt(hi))
}

/// The lowest shelf price the shelf research measured ($0.15–$25): below it no historical odds
/// are quoted (review of 75d6418, 2026-10-28).
const SHELF_ODDS_MIN: f64 = 0.15;

/// The volume shelves' honest base rate (`crate::zones::HELD_PCT` / `LOST_PCT`): "about 1 in 3
/// hold, 1 in 2 fail". The bake-off's rate over all entries, never a forecast for this one.
pub fn shelf_odds() -> String {
    use crate::zones::{HELD_PCT, LOST_PCT};
    format!(
        "about 1 in {:.0} hold, 1 in {:.0} fail",
        (100.0 / HELD_PCT).round().max(1.0),
        (100.0 / LOST_PCT).round().max(1.0)
    )
}

/// The newer kinds' text (owner, 2026-10-23): follow-ups, shelf entries, Ross and Signals
/// crossings and at-trigger stages, Halt watcher gauges. Descriptive: a stage or an observation,
/// never "buy" or "sell".
fn panel_message(n: &Notice) -> (String, String, Value) {
    let s = &n.symbol;
    let p = title_price(n.price);
    let mut data = json!({
        "symbol": n.symbol,
        "kind": data_kind(n.kind),
        "alert_id": n.alert_id,
    });
    let (title, body) = match (n.kind, &n.detail) {
        // "YMAT · Run +20% (after Fast move 3 min ago) · $2.71", the path's own evidence below.
        (
            NoticeKind::FollowUp,
            Some(NoticeDetail::FollowUp {
                path,
                first,
                first_at_ns,
            }),
        ) => {
            let title = format!(
                "{s} · {} (after {} {}){p}",
                path.label(),
                first.label(),
                ago(*first_at_ns, n.at_ns)
            );
            let own = match path {
                AlertKind::Running => Some(NoticeKind::Running),
                AlertKind::Run => Some(NoticeKind::Run),
                AlertKind::Fast => Some(NoticeKind::Fast),
                _ => None,
            };
            // The path's own body (its reasons), as its own push would say it.
            let body = own.map_or_else(
                || n.reasons.first().cloned().unwrap_or_default(),
                |k| {
                    let (_, b, _) = runner_message(&Notice {
                        kind: k,
                        price: f64::NAN,
                        detail: None,
                        ..n.clone()
                    });
                    b
                },
            );
            (title, body)
        }
        // "In volume shelf $0.38–0.42 · about 1 in 3 hold, 1 in 2 fail". The odds come from the
        // shelf research on $0.15+ shelves; the floor moved to $0.10 (75d6418) without measuring
        // the added range, so below $0.15 the push says so instead, as Bursts already do.
        (NoticeKind::Shelf, Some(NoticeDetail::Shelf { lo, hi })) => (
            format!("{s} · Volume shelf{p}"),
            if *lo >= SHELF_ODDS_MIN {
                format!("In volume shelf {} · {}", range(*lo, *hi), shelf_odds())
            } else {
                format!(
                    "In volume shelf {} · historical odds unavailable at this price",
                    range(*lo, *hi)
                )
            },
        ),
        (
            NoticeKind::RossCrossing
            | NoticeKind::SignalsCrossing
            | NoticeKind::RossTrigger
            | NoticeKind::SignalsTrigger,
            Some(NoticeDetail::Cue(c)),
        ) => {
            data["also_signals"] = json!(c.also_signals);
            let panel = match n.kind {
                NoticeKind::RossCrossing | NoticeKind::RossTrigger => "Ross",
                _ => "Signals",
            };
            let crossing = matches!(
                n.kind,
                NoticeKind::RossCrossing | NoticeKind::SignalsCrossing
            );
            let stage = if crossing { "Crossing" } else { "At trigger" };
            let trig = c.trigger.filter(|t| t.is_finite() && *t > 0.0);
            let body = match (crossing, trig) {
                (true, Some(t)) => format!(
                    "Above the {} pullback trigger · bar close pending",
                    dollars(on_tick(t))
                ),
                (true, None) => "Above the pullback trigger · bar close pending".into(),
                (false, Some(t)) if n.price.is_finite() && n.price > 0.0 => format!(
                    "{:.1}% below the {} pullback trigger",
                    ((t / n.price - 1.0) * 100.0).max(0.0),
                    dollars(on_tick(t))
                ),
                (false, _) => "Near the pullback trigger".into(),
            };
            let both = if c.also_signals {
                " · also on Signals"
            } else {
                ""
            };
            (
                format!("{s} · {panel} · {stage}{p}"),
                format!("{body}{both}"),
            )
        }
        // "Trigger $3.42 · stop $3.21 · dipped 6.1% (31% of the move) · volume in dip 0.4×":
        // only the episode's own facts, in that order, so the clause trimming drops the dip's
        // volume first and the levels last.
        (NoticeKind::Pullback, Some(NoticeDetail::Pullback(f))) => {
            data["stage"] = json!("setup");
            data["mp5_wick"] = json!(f.wick);
            let mut parts = Vec::new();
            if let Some(t) = f.trigger {
                parts.push(format!("Trigger {}", dollars(on_tick(t))));
            }
            if let Some(st) = f.stop {
                parts.push(format!("stop {}", dollars(on_tick(st))));
            }
            match (f.dip_pct, f.retraced_pct) {
                (Some(d), Some(r)) => parts.push(format!("dipped {d:.1}% ({r:.0}% of the move)")),
                (Some(d), None) => parts.push(format!("dipped {d:.1}%")),
                _ => {}
            }
            if let Some(v) = f.dip_volume_ratio {
                parts.push(format!("volume in dip {v:.1}×"));
            }
            (format!("{s} · Pullback setting up{p}"), parts.join(" · "))
        }
        (NoticeKind::PullbackCrossing, Some(NoticeDetail::Pullback(f))) => {
            data["stage"] = json!("crossing");
            data["mp5_wick"] = json!(f.wick);
            data["also_signals"] = json!(f.also_signals);
            let body = match f.trigger {
                Some(t) => format!(
                    "Above the {} pullback trigger · bar close pending",
                    dollars(on_tick(t))
                ),
                None => "Above the pullback trigger · bar close pending".into(),
            };
            let both = if f.also_signals {
                " · also on Signals"
            } else {
                ""
            };
            (
                format!("{s} · Pullback · Crossing{p}"),
                format!("{body}{both}"),
            )
        }
        // "Upper band $2.80 · ~45 s at this pace · buying pressure, halt risk 72/100": the band
        // price and the countdown first, so the owner can place an order ahead of the halt
        // (owner, 2026-11-03), and they survive the body's length cap, which drops the last
        // clauses first. The countdown is left out when the price is not moving toward the band.
        (
            NoticeKind::Halt | NoticeKind::HaltBull,
            Some(NoticeDetail::Halt {
                bull,
                risk,
                band,
                secs,
            }),
        ) => {
            let (edge, who) = if *bull {
                ("Upper", "buying")
            } else {
                ("Lower", "selling")
            };
            let mut parts = vec![if band.is_finite() && *band > 0.0 {
                format!("{edge} band {}", dollars(on_tick(*band)))
            } else {
                format!("{edge} LULD band")
            }];
            match secs {
                Some(0) => parts.push("at the band".into()),
                Some(t) => parts.push(format!("{} at this pace", crate::pressure::eta_text(*t))),
                None => {}
            }
            parts.push(format!("{who} pressure, halt risk {risk}/100"));
            // T2-c4's HALT add-on (crate::c4_live): the same gauge, named for its side.
            let name = if n.kind == NoticeKind::HaltBull {
                "Halt risk · buying"
            } else {
                "Halt watcher"
            };
            (format!("{s} · {name}{p}"), parts.join(" · "))
        }
        // "ABCD · F1 · first pullback · $2.51" / "+30% leg $2.00→$2.60, pulled back to $2.45 ·
        // crossed $2.50 · Engine A research": the impulse, the dip and the level it crossed, then
        // the reference line. Research precision was ~7 % (+10 % before −5 %), never "buy".
        (NoticeKind::F1u, Some(NoticeDetail::F1u(x))) => {
            data["config"] = json!(crate::c4_live::logic::CONFIG);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            data["trigger"] = json!(x.trigger);
            data["low"] = json!(x.l0);
            let leg = if x.l0 > 0.0 {
                (x.h0 / x.l0 - 1.0) * 100.0
            } else {
                0.0
            };
            let parts = [
                format!(
                    "{leg:+.0}% leg {}→{}, pulled back to {}",
                    dollars(on_tick(x.l0)),
                    dollars(on_tick(x.h0)),
                    dollars(on_tick(x.lp))
                ),
                format!("crossed {}", dollars(on_tick(x.trigger))),
                "Engine A research".to_owned(),
            ];
            (format!("{s} · F1 · first pullback{p}"), parts.join(" · "))
        }
        // "YMAT · Resumed up · $2.71" / "Reopened +3.4% over $2.62 halt price · ran +18% into the
        // LULD pause · v2 research": what the reopen did against the halt price, the run-in that
        // qualified it, then the reference line (the length cap drops "v2 research" first). Research precision was 25.5 %
        // (good-v1) against 20.3 % for the live set (crate::xhalt_live), never "buy".
        (NoticeKind::ResumedUp, Some(NoticeDetail::ResumedUp(x))) => {
            data["config"] = json!(crate::xhalt_live::logic::CONFIG);
            data["version"] = json!(crate::xhalt_live::logic::VERSION);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            data["halt_at"] = json!(x.halt_ns / 1_000_000);
            data["halt_price"] = json!(x.halt_px);
            data["run_in"] = json!(x.run_in);
            let over = if x.halt_px > 0.0 {
                (n.price / x.halt_px - 1.0) * 100.0
            } else {
                0.0
            };
            let reason = if x.reason.is_empty() {
                "halt"
            } else {
                x.reason.as_str()
            };
            let parts = [
                format!(
                    "Reopened {over:+.1}% over {} halt price",
                    dollars(on_tick(x.halt_px))
                ),
                format!("ran {:+.0}% into the {reason}", x.run_in * 100.0),
                "v2 research".to_owned(),
            ];
            (format!("{s} · Resumed up{p}"), parts.join(" · "))
        }
        // "YMAT · Float rotation · $2.71" / "31% of its 8.2M float traded today · +15% on the
        // $2.36 close · new high": the three conditions that fired it (crate::xfloat_live), then
        // the reference line. Research: 25 % of its alerts were GOOD on Train, never "buy".
        (NoticeKind::XFloat, Some(NoticeDetail::XFloat(x))) => {
            data["config"] = json!(crate::xfloat_live::logic::CONFIG);
            data["detector"] = json!(crate::xfloat_live::logic::DETECTOR);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            data["float"] = json!(x.float);
            data["rotation_pct"] = json!((x.rotation * 1000.0).round() / 10.0);
            data["gain_pct"] = json!((x.gain * 1000.0).round() / 10.0);
            let parts = [
                format!(
                    "{:.0}% of its {} float traded today",
                    (x.rotation * 100.0).floor(),
                    share_count(x.float)
                ),
                format!(
                    "{:+.0}% on the {} close",
                    x.gain * 100.0,
                    dollars(on_tick(x.c1))
                ),
                "new high".to_owned(),
            ];
            (format!("{s} · Float rotation{p}"), parts.join(" · "))
        }
        // "YMAT · N1 · shadow · $2.71" / "+6.4% off the 3-min low $2.55 · $112K in 3 min, 14×
        // usual · research shadow": what the window did, then the reference line. Labelled a
        // shadow everywhere: research precision was ~11 % (crate::n1_live), never "buy".
        (NoticeKind::N1, Some(NoticeDetail::N1(x))) => {
            data["shadow"] = json!(true);
            data["config"] = json!(crate::n1_live::logic::CONFIG);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            data["gain_pct"] = json!((x.gain * 1000.0).round() / 10.0);
            data["low"] = json!(x.low);
            let usual = x.rel.map_or(String::new(), |r| format!(", {r:.0}× usual"));
            let parts = [
                format!(
                    "{:+.1}% off the 3-min low {}",
                    x.gain * 100.0,
                    dollars(on_tick(x.low))
                ),
                format!("{} in 3 min{usual}", money(x.dollars)),
                "research shadow".to_owned(),
            ];
            (format!("{s} · N1 · shadow{p}"), parts.join(" · "))
        }
        // "ABCD · Pre-market high · $1.20" / "+20% gap · new high over $1.05 · $130K since 4:00,
        // 5-min 12× usual · v2 research": the gap, the level it made, then the volume behind it.
        // Research precision was ~22 % (+10 % before −5 %), never "buy".
        (NoticeKind::XGap, Some(NoticeDetail::GapCtx(x))) => {
            gap_ctx_data(&mut data, x);
            let parts = [
                format!(
                    "{:+.0}% gap · new high over {}",
                    x.gap * 100.0,
                    dollars(on_tick(x.level))
                ),
                format!("{} since 4:00{}", money(x.cum), usual_5min(x.rvol)),
                "v2 research".to_owned(),
            ];
            (format!("{s} · Pre-market high{p}"), parts.join(" · "))
        }
        // "ABCD · Day 2 · above yesterday's high · $3.01" / "Ran +45% yesterday · crossed $3.00 ·
        // $175K today, 5-min 12× usual · v2 research". Research precision ~23 %.
        (NoticeKind::XCtx, Some(NoticeDetail::GapCtx(x))) => {
            gap_ctx_data(&mut data, x);
            let ran = x.prev_run.map_or("Ran 30%+ yesterday".to_owned(), |r| {
                format!("Ran {:+.0}% yesterday", r * 100.0)
            });
            let parts = [
                ran,
                format!("crossed {}", dollars(on_tick(x.level))),
                format!("{} today{}", money(x.cum), usual_5min(x.rvol)),
                "v2 research".to_owned(),
            ];
            (
                format!("{s} · Day 2 · above yesterday's high{p}"),
                parts.join(" · "),
            )
        }
        // "ABCD · VWAP reclaim · $2.06" / "3.1% flush, VWAP $2.00 reclaimed 30 s · +37% today ·
        // 5-min 4× usual · v2 research": the flush, the reclaim and the in-play gain behind
        // it (crate::rw2_live). Research precision ~22 %, never "buy".
        (NoticeKind::VwapReclaim, Some(NoticeDetail::Rw2(x))) => {
            rw2_data(&mut data, x);
            let flush = x
                .flush_depth
                .map_or("Flush".to_owned(), |f| format!("{:.1}% flush", f * 100.0));
            let usual = x
                .rvol
                .map_or(String::new(), |r| format!(" · 5-min {r:.0}× usual"));
            let parts = [
                format!("{flush}, VWAP {} reclaimed 30 s", dollars(on_tick(x.level))),
                format!("{:+.0}% today{usual}", x.gain * 100.0),
                "v2 research".to_owned(),
            ];
            (format!("{s} · VWAP reclaim{p}"), parts.join(" · "))
        }
        // "ABCD · 20-day high break · $1.31" / "Held 60 s over 20-day high $1.20 · +31% on
        // $1.00 · 5-min 25× usual · v2 research" (crate::rw2_live). Research precision ~21 %.
        (NoticeKind::LevelBreak, Some(NoticeDetail::Rw2(x))) => {
            rw2_data(&mut data, x);
            let close =
                x.c1.map_or(String::new(), |c| format!(" on {}", dollars(on_tick(c))));
            let usual = x
                .rvol
                .map_or(String::new(), |r| format!(" · 5-min {r:.0}× usual"));
            let parts = [
                format!("Held 60 s over 20-day high {}", dollars(on_tick(x.level))),
                format!("{:+.0}%{close}{usual}", x.gain * 100.0),
                "v2 research".to_owned(),
            ];
            (format!("{s} · 20-day high break{p}"), parts.join(" · "))
        }
        // "YMAT · Model pick · $2.71" / "Model score 0.43 · pick 3 today · research v2 model": a
        // stock the b-good-2 model scored above its threshold (`crate::bgood`). The score is the
        // model's probability that the move is GOOD (good-v1), shown as the research reports it;
        // about 1 in 7 picks was GOOD on Validation, so the text never calls it a trade.
        (NoticeKind::BGood, Some(NoticeDetail::BGood(x))) => {
            data["detector"] = json!(crate::bgood::PICK_ID);
            data["version"] = json!(x.version);
            data["score"] = json!((x.prob as f64 * 100.0).round() / 100.0);
            data["nth"] = json!(x.nth);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            let parts = [
                format!("Model score {:.2}", x.prob),
                format!("pick {} today", x.nth),
                "research v2 model".to_owned(),
            ];
            (format!("{s} · Model pick{p}"), parts.join(" · "))
        }
        // "YMAT · Model pick · $2.71" / "Model score 0.31 · from a Signals trigger · pick 3 today ·
        // stack model": l-stack-1 (`crate::lstack`) picked one of the stack's own unsent notices.
        // About 1 in 4 picks hit +10 % first on the development days, so never called a trade.
        (NoticeKind::LStack, Some(NoticeDetail::LStack(x))) => {
            data["detector"] = json!(crate::lstack::ID);
            data["version"] = json!(x.version);
            data["lane"] = json!(x.lane.to_string());
            data["source"] = json!(x.source.as_str());
            data["score"] = json!((x.prob as f64 * 100.0).round() / 100.0);
            data["nth"] = json!(x.nth);
            let from = match x.source {
                NoticeKind::SignalsTrigger => "a Signals trigger",
                NoticeKind::Halt => "a Halt watcher gauge",
                NoticeKind::Breakout => "a breakout",
                NoticeKind::Run => "a Run +20% row",
                _ => "a stack notice",
            };
            let parts = [
                format!("Model score {:.2}", x.prob),
                format!("from {from}"),
                format!("pick {} today", x.nth),
                "stack model".to_owned(),
            ];
            (format!("{s} · Model pick{p}"), parts.join(" · "))
        }
        // "YMAT · Early climb · $2.71" / "+11% in 14 min from its low · $62K in 5 min · model score
        // 0.27": ec-1 (`crate::early_climb`). About 1 in 6 reach +10 % before -5 %, like the other
        // alerts, so the text never calls it a trade.
        (NoticeKind::EarlyClimb, Some(NoticeDetail::EarlyClimb(x))) => {
            data["detector"] = json!(crate::early_climb::ID);
            data["version"] = json!(crate::early_climb::VERSION);
            data["score"] = json!((x.prob as f64 * 100.0).round() / 100.0);
            data["gain"] = json!((x.gain * 1000.0).round() / 1000.0);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            let parts = [
                format!(
                    "{:+.0}% in {:.0} min from its low",
                    x.gain * 100.0,
                    x.minutes.max(1.0)
                ),
                format!("{} in 5 min", money(x.dollars5)),
                format!("model score {:.2}", x.prob),
            ];
            (format!("{s} · Early climb{p}"), parts.join(" · "))
        }
        // "YMAT · Waking up · $2.71" / "+6% in 45 min after a long flat stretch · volume 5x and
        // building": wk-1 (`crate::early_climb::waking`). An early look, never called a trade.
        // fb-1: "Burst from flat" / "+5% in 4 min out of a very flat stretch · volume ...".
        (kind @ (NoticeKind::Waking | NoticeKind::FlatBurst), Some(NoticeDetail::Waking(x))) => {
            let burst = kind == NoticeKind::FlatBurst;
            let (id, version, name, from) = if burst {
                (
                    crate::early_climb::BURST_ID,
                    crate::early_climb::BURST_VERSION,
                    "Burst from flat",
                    "out of a very flat stretch",
                )
            } else {
                (
                    crate::early_climb::WAKE_ID,
                    crate::early_climb::WAKE_VERSION,
                    "Waking up",
                    "after a long flat stretch",
                )
            };
            data["detector"] = json!(id);
            data["version"] = json!(version);
            data["gain"] = json!((x.rise * 1000.0).round() / 1000.0);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            let volume = if x.volume >= 20.0 {
                "20x+".to_owned()
            } else {
                format!("{:.0}x", x.volume)
            };
            let parts = [
                format!("{:+.0}% in {} min {from}", x.rise * 100.0, x.minutes),
                format!("volume {volume} and building"),
            ];
            (format!("{s} · {name}{p}"), parts.join(" · "))
        }
        // "YMAT · Early burst, thin volume · $2.71" / "+6% in 3 min · only $2.8K traded so far": eb-1
        // (`crate::early_climb::waking`). 2 in 3 touch -5 %: it says what makes it risky.
        (NoticeKind::ThinBurst, Some(NoticeDetail::Waking(x))) => {
            data["detector"] = json!(crate::early_climb::THIN_ID);
            data["version"] = json!(crate::early_climb::THIN_VERSION);
            data["gain"] = json!((x.rise * 1000.0).round() / 1000.0);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            let body = format!(
                "{:+.0}% in {} min · only ${:.1}K traded so far",
                x.rise * 100.0,
                x.minutes,
                x.dollars / 1e3
            );
            (format!("{s} · Early burst, thin volume{p}"), body)
        }
        // "YMAT · Flag break · $2.71" / "+22% climb, then 6 min of rest that gave back 28% · volume
        // 3x on the break": fl-1 (`crate::early_climb::waking`). About 1 in 4 reach +10 % before
        // -5 %, so never called a trade.
        (NoticeKind::Flag, Some(NoticeDetail::Flag(x))) => {
            data["detector"] = json!(crate::early_climb::FLAG_ID);
            data["version"] = json!(crate::early_climb::FLAG_VERSION);
            data["gain"] = json!((x.pole * 1000.0).round() / 1000.0);
            data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
            let volume = if x.volume >= 20.0 {
                "20x+".to_owned()
            } else {
                format!("{:.1}x", x.volume)
            };
            let parts = [
                format!(
                    "{:+.0}% climb, then {} min of rest that gave back {:.0}%",
                    x.pole * 100.0,
                    x.minutes,
                    x.dip * 100.0
                ),
                format!("volume {volume} on the break"),
            ];
            (format!("{s} · Flag break{p}"), parts.join(" · "))
        }
        // A notice without its facts (never expected): its name and price only.
        _ => (
            format!("{s} · {}{p}", n.kind.as_str().replace('_', " ")),
            String::new(),
        ),
    };
    (title, with_price_line(body, n.price, n.spread_bp), data)
}

/// The data fields of an x-gap / x-ctx push (`crate::gap_ctx`): which detector, its version and
/// the numbers behind the text, for the clients and the ledger.
fn gap_ctx_data(data: &mut Value, x: &crate::gap_ctx::GapCtxNotice) {
    data["detector"] = json!(x.detector);
    data["detector_version"] = json!(x.version);
    data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
    data["gap_pct"] = json!((x.gap * 1000.0).round() / 10.0);
    data["level"] = json!(x.level);
    data["session"] = json!(x.session);
}

/// The data fields of an rw2 push (`crate::rw2_live`): which detector, its version and the
/// numbers behind the text, for the clients and the ledger.
fn rw2_data(data: &mut Value, x: &crate::rw2_live::Rw2Notice) {
    data["detector"] = json!(x.detector);
    data["detector_version"] = json!(x.version);
    data["emitted_at"] = json!(x.emitted_ns / 1_000_000);
    data["gain_pct"] = json!((x.gain * 1000.0).round() / 10.0);
    data["level"] = json!(x.level);
    data["session"] = json!(x.session);
}

/// ", 5-min 12× usual" (nothing for a bucket with no usual volume: a zero baseline).
fn usual_5min(rvol: Option<f64>) -> String {
    rvol.map_or(String::new(), |r| format!(", 5-min {r:.0}× usual"))
}

fn runner_message(n: &Notice) -> (String, String, Value) {
    let p = dollars(on_tick(n.price));
    let s = &n.symbol;
    if let (NoticeKind::Breakout, Some(NoticeDetail::Breakout(e))) = (n.kind, &n.detail) {
        let price = |micros: i64| {
            let mut text = format!("${}.{:06}", micros / 1_000_000, micros % 1_000_000);
            while text.ends_with('0') && text.len() - text.find('.').expect("decimal") > 3 {
                text.pop();
            }
            text
        };
        let pace = match e.volume_ratio {
            Some(ratio) => format!("{ratio:.1}× prior pace"),
            None => "prior pace unavailable".into(),
        };
        let measured = format!(
            "High {} > {} · {:.0} shares/15s · {pace}",
            price(e.high_price_micros),
            price(e.reference_price_micros),
            e.volume
        );
        return (
            format!("{s} · 15s new high since alert · {p}"),
            with_price_line(measured, n.price, n.spread_bp),
            json!({"symbol":s,"kind":data_kind(n.kind),"alert_id":n.alert_id,
                "event_id":n.event_id(),"breakout":e,"entry_context":n.reasons}),
        );
    }
    let title = match n.kind {
        NoticeKind::New => format!("Runners: {s} {p}"),
        NoticeKind::Breakout => format!("{s} breaking out {p}"),
        NoticeKind::Burst => format!("{s} · Buying burst · {p}"),
        NoticeKind::Running => format!("{s} · Running · {p}"),
        NoticeKind::Run => format!("{s} · Run +20% · {p}"),
        NoticeKind::Fast => format!("{s} · Fast move · {p}"),
        _ => format!("{s} {p}"),
    };
    let data = json!({
        "symbol": n.symbol,
        "kind": data_kind(n.kind),
        "alert_id": n.alert_id,
    });
    let first = n.reasons.first().cloned();
    let body = match n.kind {
        // "+18.2% in 6 min · typ. +13% max in 30 min, 1 in 4 reach +20% before −5%": how far
        // the burst already went, and what typically remains.
        NoticeKind::Burst => {
            let mv = match (n.from_flag_pct, n.since_start_min) {
                (Some(x), Some(m)) => moved(x, m),
                (Some(x), None) => format!("{x:+.1}% in the burst"),
                _ => "Heavy buying on the tape".into(),
            };
            // The move only. The research odds ("typ. +13% max in 30 min, 1 in 4 reach +20% before
            // −5%") were dropped with the dashboard's Bursts caption (owner, 2026-11-02/03): older
            // figures the 5-year strategy test replaces.
            mv
        }
        // "+22.0% in 5 min off $1.00 · 25+ trades and $25k+": the leg and its liquidity.
        NoticeKind::Run => {
            let mv = match (n.from_flag_pct, n.since_start_min) {
                (Some(x), Some(m)) => moved(x, m),
                _ => first.clone().unwrap_or_else(|| "+20% leg".into()),
            };
            let off = n
                .reasons
                .first()
                .and_then(|r| r.split(" off ").nth(1))
                .map(|x| format!(" off {x}"))
                .unwrap_or_default();
            format!("{mv}{off} · 25+ trades, $25k+")
        }
        // "+8.4% in 60 s · 52 trades, $71k": the held move, its window and the trading in it
        // (`crate::rocket::fast::FastEntry::reasons`).
        NoticeKind::Fast => {
            let mv = match (n.from_flag_pct, n.since_start_min) {
                (Some(x), Some(m)) => format!("{x:+.1}% in {:.0} s", (m * 60.0).max(0.0)),
                _ => first.clone().unwrap_or_else(|| "Fast move".into()),
            };
            match n.reasons.get(1).and_then(|r| r.split(" in ").next()) {
                Some(t) => format!("{mv} · {t}"),
                None => mv,
            }
        }
        // "+15.3% in 60 min · $120k in 5 min · late in the move": the move off the hour's low,
        // its money, and an honest qualifier (owner, 2026-10-26): a Running entry fires after
        // about 80% of the hour's move with about 10% follow-through, against Burst's ~50% and
        // ~40% (research/post-alert-timing, lateness on 267 days).
        NoticeKind::Running => {
            let mut parts: Vec<String> = Vec::new();
            match n.from_flag_pct {
                Some(x) => parts.push(format!("{x:+.1}% in 60 min")),
                None => parts.extend(first.clone()),
            }
            parts.extend(n.reasons.iter().find(|r| r.contains(" in 5 min")).cloned());
            if parts.is_empty() {
                parts.push("Running on the tape".into());
            }
            // "Late" is true of a move that has been building for most of the hour; a move off a low
            // under FRESH_LEG_MIN old is a new leg (INO 2026-10-30: the 4:32 spike faded to $0.59 at
            // 4:35, and Running at 4:36:45, 1.75 min off that low, came at the start of the run to
            // $2.71; "late in the move" read as a warning not to take it; owner, 2026-11-01).
            match n.since_start_min {
                Some(m) if m < FRESH_LEG_MIN => {
                    parts.push(format!("fresh leg off the low {} ago", age_text(m)))
                }
                _ => parts.push("late in the move".into()),
            }
            parts.join(" · ")
        }
        _ => String::new(),
    };
    if !body.is_empty() {
        return (
            title,
            with_crossing(with_price_line(body, n.price, n.spread_bp), n),
            data,
        );
    }
    let mut parts: Vec<String> = Vec::new();
    if n.kind == NoticeKind::Breakout
        && let Some(p) = n.from_flag_pct
    {
        parts.push(format!("{p:+.1}% from flag"));
    }
    parts.extend(n.reasons.iter().take(2).cloned());
    if parts.is_empty() {
        parts.push("Flagged (experimental)".into());
    }
    (
        title,
        with_crossing(with_price_line(parts.join(" · "), n.price, n.spread_bp), n),
        data,
    )
}

/// A first entry right after the stock rose through the entry floor carries what the tape saw
/// below it (`crate::rocket::crossing`) on its own line, before the reference line: the line
/// that says where the move came from (WFF, 2026-10-26: four paths fired the moment it crossed
/// $0.10 and none could say). Outside [`MAX_BODY_CHARS`]: the evidence keeps its own room.
fn with_crossing(body: String, n: &Notice) -> String {
    let Some(NoticeDetail::Crossing(line)) = &n.detail else {
        return body;
    };
    match body.rsplit_once('\n') {
        Some((evidence, reference)) => format!("{evidence}\n{line}\n{reference}"),
        None => format!("{body}\n{line}"),
    }
}

/// The `welcome.features` entry saying this server sends [`desk_frame`]s to every connection that
/// opted in with `runners.notify`. A phone without a push token then rings its local banner from
/// these frames, the same notices the desktop and web show, instead of diffing Runners panels
/// itself (apps/mobile/src/notifications/runnersNotices.ts); without the flag (an older server) it
/// keeps diffing. Servers sent the frames before the flag existed, so its absence never means
/// "no frames" to the desktop or web, which always listen.
pub const NOTICE_FEATURE: &str = "runners.notice.v1";

/// The `runners.notice` frame for desktop and web (owner, 2026-10-23: the phone's notifications
/// on the desktop and web too). Title, body and data are the phone push's own ([`message`]), so
/// the clients cannot drift from the phone. Sent to every connection once the desk decision
/// (`super::Task::runner`) said Send; each client shows it only when its own switch for `kind`
/// is on and remembers `id`, so a reconnect never shows it twice. `id` is per kind because a
/// row's new flag and its breakout share `alertId`. Never in a snapshot: live news only.
pub fn desk_frame(n: &Notice) -> String {
    let (title, body, data) = message(n);
    json!({
        "type": "runners.notice",
        "id": n.event_id(),
        "alsoSignals": match &n.detail {
            Some(NoticeDetail::Cue(c)) => c.also_signals,
            Some(NoticeDetail::Pullback(p)) => p.also_signals,
            _ => false,
        },
        "alertId": n.alert_id,
        "symbol": n.symbol,
        "kind": data_kind(n.kind),
        "title": title,
        "body": body,
        "data": data,
        "at": n.at_ns.div_euclid(1_000_000),
        // The fire-time spread in bp of the mid (`crate::spread`), `null` when no market quote
        // qualified: the clients' cost chip (packages/shared spread.ts). Additive; older
        // clients ignore it.
        "spreadBp": n.spread_bp,
        // No live quote at decision time (`crate::rocket::Notice::no_quote`; research v2: such
        // alerts were GOOD 11.5 % of the time against 21.5 %): the clients' "No live quote" chip
        // (packages/shared quoteWarning.ts). Only sent when true; older clients ignore it.
        "noQuote": n.no_quote.then_some(true),
    })
    .to_string()
}

/// The `runners.confidence` frame for a tagged alert (`super`, "Confidence"): every client finds
/// the alert it already shows by `eventId` (its `runners.notice` `id`, the notice log's
/// `event_id`) and its board row by `alertId`, and adds the chip. `score` is the model's
/// probability (display only), `at` when it was decided (epoch ms). Additive; older clients
/// ignore it.
pub fn confidence_frame(c: &crate::bgood::Confidence) -> String {
    json!({
        "type": "runners.confidence",
        "eventId": c.event_id,
        "alertId": c.alert_id,
        "symbol": c.symbol,
        "notice": data_kind(c.kind),
        "tier": c.tier(),
        "score": (c.prob as f64 * 1000.0).round() / 1000.0,
        "at": c.decided_ns.div_euclid(1_000_000),
    })
    .to_string()
}

/// A Running move whose 60-min low is younger than this is a fresh leg, not late in the move.
const FRESH_LEG_MIN: f64 = 10.0;

/// "45 s", "2 min".
fn age_text(min: f64) -> String {
    if min < 1.0 {
        format!("{:.0} s", (min * 60.0).max(0.0))
    } else {
        format!("{:.0} min", min.floor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_frame_carries_the_phone_text() {
        for kind in [
            NoticeKind::New,
            NoticeKind::Breakout,
            NoticeKind::Burst,
            NoticeKind::Running,
            NoticeKind::Run,
            NoticeKind::Fast,
        ] {
            let n = Notice {
                spread_bp: None,
                no_quote: false,
                kind,
                alert_id: "2026-10-23-CJMB-7".into(),
                symbol: "CJMB".into(),
                at_ns: 1_761_200_000_123_000_000,
                price: 2.41,
                from_flag_pct: Some(8.44),
                reasons: vec!["$120k in 5 min".into(), "52 trades, $71k in 60 s".into()],
                since_start_min: Some(1.0),
                exec_ns: None,
                detail: None,
            };
            let (title, body, data) = message(&n);
            let f: Value = serde_json::from_str(&desk_frame(&n)).unwrap();
            assert_eq!(f["type"], "runners.notice");
            assert_eq!(f["title"], title.as_str());
            assert_eq!(f["body"], body.as_str());
            assert_eq!(f["data"], data);
            assert_eq!(f["kind"], data_kind(kind));
            assert_eq!(f["symbol"], "CJMB");
            assert_eq!(f["alertId"], "2026-10-23-CJMB-7");
            let id = if kind == NoticeKind::Breakout {
                // One row can break out more than once: the barrier's second is in the id.
                "runners-breakout-2026-10-23-CJMB-7-1761200000".to_string()
            } else {
                format!("runners-{}-2026-10-23-CJMB-7", kind.as_str())
            };
            assert_eq!(f["id"], id);
            assert_eq!(f["at"], 1_761_200_000_123_i64);
        }
    }
    use crate::alerts::model::QuietHours;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, d).unwrap()
    }

    const MIN: i64 = 60_000;

    /// A fresh event id per decision (for tests about the other limits, not the dedupe).
    fn uid() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        format!("e{}", N.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn group_repeats_is_on_by_default_and_rings_the_first_of_each_family_per_session_part() {
        let p = Prefs::default();
        assert!(p.group_repeats, "default on (owner, 2026-11-25)");
        let mut d = RunnersDelivery::in_memory();
        let pre = 8 * 60; // 08:00 ET
        let reg = 9 * 60 + 33; // 09:33 ET
        let go = |d: &mut RunnersDelivery, id: &str, fam: Option<&str>, m: u32| {
            d.decide_for(id, Some("AKAN"), fam, None, 1, &p, 0, 0, day(24), m)
        };
        // Pre-market: the first breakout rings, the second is grouped.
        assert_eq!(go(&mut d, "b1", Some("breakout"), pre), Decision::Send);
        assert_eq!(
            go(&mut d, "b2", Some("breakout"), pre),
            Decision::Held(Hold::Grouped)
        );
        // Another family rings once too.
        assert_eq!(go(&mut d, "t1", Some("mp5"), pre), Decision::Send);
        assert_eq!(
            go(&mut d, "t2", Some("mp5"), pre + 1),
            Decision::Held(Hold::Grouped)
        );
        // The regular session's first breakout rings again (AKAN's 09:33 alert).
        assert_eq!(go(&mut d, "b3", Some("breakout"), reg), Decision::Send);
        assert_eq!(
            go(&mut d, "b4", Some("breakout"), reg + 8),
            Decision::Held(Hold::Grouped)
        );
        // Never-grouped kinds (family None) always ring.
        assert_eq!(go(&mut d, "f1", None, reg + 9), Decision::Send);
        assert_eq!(go(&mut d, "f2", None, reg + 9), Decision::Send);
        // The card counts every notice sent or grouped.
        assert_eq!(d.count_for("AKAN"), 8);
        // A grouped event is never sent later either.
        assert_eq!(
            go(&mut d, "b2", Some("breakout"), reg),
            Decision::Held(Hold::Duplicate)
        );
        // A new day starts over.
        assert_eq!(
            d.decide_for(
                "b5",
                Some("AKAN"),
                Some("breakout"),
                None,
                1,
                &p,
                0,
                0,
                day(25),
                reg
            ),
            Decision::Send
        );
        assert_eq!(d.count_for("AKAN"), 1);
        // Off: the 2026-10-30 rule, every distinct event rings.
        let off = Prefs {
            group_repeats: false,
            ..Prefs::default()
        };
        let mut d = RunnersDelivery::in_memory();
        for id in ["x1", "x2", "x3"] {
            assert_eq!(
                d.decide_for(
                    id,
                    Some("AKAN"),
                    Some("mp5"),
                    None,
                    1,
                    &off,
                    0,
                    0,
                    day(24),
                    reg
                ),
                Decision::Send
            );
        }
        assert_eq!(Hold::Grouped.code(), "grouped");
        assert!(
            !crate::alerts::model::parse_prefs(Some(&json!({"groupRepeats": false}))).group_repeats
        );
        assert!(crate::alerts::model::parse_prefs(Some(&json!({}))).group_repeats);
        assert!(
            crate::alerts::model::parse_prefs(Some(&json!({"groupRepeats": "no"}))).group_repeats
        );
    }

    #[test]
    fn a_grouped_notice_rings_when_it_is_a_new_high_15_pct_above_the_last_sent_one() {
        // STAK 2026-11-25, 15:33-15:46 ET, $2.91 -> $6.60 (a sanity check, not a tuning set).
        // The Breakout at $2.91 was sent; the rest were held `grouped` before this rule.
        let p = Prefs::default();
        let mut d = RunnersDelivery::in_memory();
        let reg = 15 * 60 + 33;
        let mut go = |id: &str, fam: &str, price: f64| {
            d.decide_for(
                id,
                Some("STAK"),
                Some(fam),
                Some(price),
                1,
                &p,
                0,
                0,
                day(25),
                reg,
            )
        };
        let send = Decision::Send;
        let held = Decision::Held(Hold::Grouped);
        let seq = [
            ("b291", "breakout", 2.91, send), // the first breakout: reference 2.91
            ("b296", "breakout", 2.96, held), // +1.7 %
            ("b324", "breakout", 3.24, held), // +11.3 %
            ("b419", "breakout", 4.19, send), // +44.0 % -> reference 4.19
            ("s446", "mp5", 4.46, send),      // the family's first this part -> reference 4.46
            ("b484", "breakout", 4.84, send), // +15.5 % over 4.19 -> reference 4.84
            ("s530", "mp5", 5.30, send),      // +18.8 % over 4.46 -> reference 5.30
            ("s537", "mp5", 5.37, held),      // +1.3 % over 5.30
            ("b540", "breakout", 5.40, held), // +11.6 % over 4.84
        ];
        for (id, fam, price, want) in seq {
            assert_eq!(go(id, fam, price), want, "{id} at {price}");
        }
        // Exactly 15 % rings; just under does not (reference 4.84 -> 5.566).
        assert_eq!(go("b556", "breakout", 5.56), held);
        assert_eq!(go("b557", "breakout", 5.57), send);
        // A notice with no price never clears it.
        assert_eq!(
            d.decide_for(
                "x",
                Some("STAK"),
                Some("breakout"),
                None,
                1,
                &p,
                0,
                0,
                day(25),
                reg
            ),
            held
        );
        assert!(is_new_high(Some(1.15), Some(1.0)));
        assert!(!is_new_high(Some(1.0), None));
    }

    #[test]
    fn minute_by_minute_repeats_with_small_gains_stay_grouped() {
        let p = Prefs::default();
        let mut d = RunnersDelivery::in_memory();
        let start = 10 * 60;
        assert_eq!(
            d.decide_for(
                "m0",
                Some("ABC"),
                Some("mp5"),
                Some(2.00),
                1,
                &p,
                0,
                0,
                day(25),
                start
            ),
            Decision::Send
        );
        // +2 % a minute for seven minutes: +14.9 % over the sent $2.00, never a new high.
        let mut price = 2.00;
        for i in 1..=7u32 {
            price *= 1.02;
            assert_eq!(
                d.decide_for(
                    &format!("m{i}"),
                    Some("ABC"),
                    Some("mp5"),
                    Some(price),
                    1,
                    &p,
                    0,
                    0,
                    day(25),
                    start + i
                ),
                Decision::Held(Hold::Grouped),
                "minute {i} at {price:.3}"
            );
        }
        // The held ones never move the reference: the eighth (+17.2 %) is the new high.
        price *= 1.02;
        assert_eq!(
            d.decide_for(
                "m8",
                Some("ABC"),
                Some("mp5"),
                Some(price),
                1,
                &p,
                0,
                0,
                day(25),
                start + 8
            ),
            Decision::Send
        );
        assert_eq!(d.count_for("ABC"), 9);
    }

    #[test]
    fn group_families_and_session_parts() {
        use crate::rocket::NoticeKind as K;
        assert_eq!(group_family(K::Breakout), Some("breakout"));
        assert_eq!(
            group_family(K::SignalsTrigger),
            group_family(K::SignalsCrossing)
        );
        assert_eq!(group_family(K::RossCrossing), Some("mp5"));
        for k in [
            K::New,
            K::Burst,
            K::Running,
            K::Run,
            K::Fast,
            K::Halted,
            K::Resumed,
        ] {
            assert_eq!(group_family(k), None, "{k:?} is never grouped");
        }
        assert_eq!(session_part(4 * 60), "pre");
        assert_eq!(session_part(9 * 60 + 29), "pre");
        assert_eq!(session_part(9 * 60 + 30), "regular");
        assert_eq!(session_part(15 * 60 + 59), "regular");
        assert_eq!(session_part(16 * 60), "after");
    }

    #[test]
    fn hide_repeats_is_off_by_default_and_holds_a_stock_sent_within_five_minutes_when_on() {
        let mut d = RunnersDelivery::in_memory();
        let off = Prefs::default();
        assert!(
            !off.hide_repeats,
            "default off: nothing changes unless turned on"
        );
        let send = |d: &mut RunnersDelivery, id: &str, sym: Option<&str>, p: &Prefs, at: i64| {
            d.decide_for(id, sym, None, None, 1, p, at, at, day(23), 600)
        };
        // Off: two alerts on one stock 1 min apart both go out (the 2026-10-30 rule).
        assert_eq!(
            send(&mut d, "a", Some("ABC"), &off, 10 * MIN),
            Decision::Send
        );
        assert_eq!(
            send(&mut d, "b", Some("ABC"), &off, 11 * MIN),
            Decision::Send
        );
        // Turned on mid-session: the window counts from the last send, even one made while off.
        let on = Prefs {
            hide_repeats: true,
            ..Prefs::default()
        };
        assert_eq!(
            send(&mut d, "c", Some("ABC"), &on, 15 * MIN + 59_999),
            Decision::Held(Hold::Repeat)
        );
        // A held repeat starts no window: 5 min after the last SENT one it goes out.
        assert_eq!(
            send(&mut d, "d", Some("ABC"), &on, 16 * MIN),
            Decision::Send
        );
        // Another stock, and a halt notice (no stock to repeat), are never repeats.
        assert_eq!(
            send(&mut d, "e", Some("XYZ"), &on, 16 * MIN),
            Decision::Send
        );
        assert_eq!(send(&mut d, "f", None, &on, 16 * MIN), Decision::Send);
        assert_eq!(send(&mut d, "g", None, &on, 16 * MIN), Decision::Send);
        assert_eq!(Hold::Repeat.code(), "repeat");
        // A new day forgets the stocks.
        assert_eq!(
            d.decide_for(
                "h",
                Some("ABC"),
                None,
                None,
                1,
                &on,
                16 * MIN,
                16 * MIN,
                day(24),
                600
            ),
            Decision::Send
        );
        // Parsed only from an explicit true.
        use super::super::model::parse_prefs;
        assert!(parse_prefs(Some(&json!({"hideRepeats": true}))).hide_repeats);
        assert!(!parse_prefs(Some(&json!({"hideRepeats": "yes"}))).hide_repeats);
        assert!(!parse_prefs(Some(&json!({}))).hide_repeats);
    }

    #[test]
    fn the_only_limits_are_dedupe_devices_quiet_hours_and_staleness() {
        let mut d = RunnersDelivery::in_memory();
        let prefs = Prefs::default();
        let go = |d: &mut RunnersDelivery, at: i64, now: i64| {
            d.decide(&uid(), 1, &prefs, at, now, day(22), 8 * 60)
        };
        assert_eq!(
            d.decide(&uid(), 0, &prefs, 0, 0, day(22), 480),
            Decision::Held(Hold::NoDevice)
        );
        assert_eq!(go(&mut d, 0, 0), Decision::Send);
        // Old news is not pushed: over 3 minutes is a catch-up after a stall. A notice decided at
        // a 15 s barrier and queued behind a busy task (here 2 min 59 s) still goes out.
        assert_eq!(MAX_AGE_MS, 3 * MIN);
        assert_eq!(go(&mut d, 0, 4 * MIN), Decision::Held(Hold::Stale));
        assert_eq!(go(&mut d, 0, MAX_AGE_MS + 1), Decision::Held(Hold::Stale));
        assert_eq!(go(&mut d, MIN, MIN + MAX_AGE_MS), Decision::Send);
        assert_eq!(go(&mut d, 0, 2 * MIN + 59_000), Decision::Send);
        // No daily cap and no per-stock gap: hundreds of events in the same second all go out.
        for _ in 0..400 {
            assert_eq!(go(&mut d, 13 * MIN, 13 * MIN), Decision::Send);
        }
        assert!(d.sent_today(day(22)) > 400, "still counted for the logs");
        // A new ET day.
        assert_eq!(
            d.decide(&uid(), 1, &prefs, 15 * MIN, 15 * MIN, day(23), 480),
            Decision::Send
        );
        assert_eq!(d.sent_today(day(22)), 0);
        // The price alerts' quiet hours hold Runners too.
        let quiet = Prefs {
            quiet: Some(QuietHours {
                start_min: 22 * 60,
                end_min: 7 * 60,
            }),
            ..Prefs::default()
        };
        assert_eq!(
            d.decide(&uid(), 1, &quiet, 20 * MIN, 20 * MIN, day(23), 6 * 60),
            Decision::Held(Hold::QuietHours)
        );
    }

    #[test]
    fn an_event_is_never_sent_twice_even_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = Prefs::default();
        let mut d = RunnersDelivery::open(dir.path());
        let id = "runners-new-2026-10-22-A-1";
        assert_eq!(d.decide(id, 1, &prefs, 0, 0, day(22), 480), Decision::Send);
        assert_eq!(
            d.decide(id, 1, &prefs, MIN, MIN, day(22), 481),
            Decision::Held(Hold::Duplicate)
        );
        let mut back = RunnersDelivery::open(dir.path());
        assert_eq!(back.sent_today(day(22)), 1);
        assert_eq!(
            back.decide(id, 1, &prefs, MIN, MIN, day(22), 481),
            Decision::Held(Hold::Duplicate),
            "a redeploy does not forget what was sent"
        );
        // Another event on the same stock a second later is sent.
        assert_eq!(
            back.decide(
                "runners-breakout-2026-10-22-A-1",
                1,
                &prefs,
                MIN,
                MIN,
                day(22),
                481
            ),
            Decision::Send
        );
    }

    /// A file written before 2026-10-30 (with the removed gaps' and merge's memory) still opens
    /// and keeps its dedupe.
    #[test]
    fn an_old_memory_file_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            r##"{"day":"2026-10-30","sent":2,"last_by_symbol":{"TNMG":1},"last_by_kind":{"TNMG new":1},
                "sent_ids":["runners-new-TNMG-1"],"first_push":{"TNMG":{"at":1,"event_id":"runners-new-TNMG-1","notice":"runners.new","recipients":["#0"]}}}"##,
        )
        .unwrap();
        let mut d = RunnersDelivery::open(dir.path());
        assert_eq!(d.sent_today(day(30)), 2);
        let prefs = Prefs::default();
        assert_eq!(
            d.decide("runners-new-TNMG-1", 1, &prefs, 0, 0, day(30), 470),
            Decision::Held(Hold::Duplicate)
        );
        assert_eq!(
            d.decide("runners-breakout-TNMG-1", 1, &prefs, 0, 0, day(30), 470),
            Decision::Send
        );
    }

    #[test]
    fn messages() {
        let mut n = Notice {
            spread_bp: None,
            no_quote: false,
            kind: NoticeKind::New,
            alert_id: "2026-10-22-CJMB-260".into(),
            symbol: "CJMB".into(),
            at_ns: 0,
            price: 2.4512,
            from_flag_pct: Some(0.0),
            reasons: vec!["volume 9x pace".into(), "new high".into(), "third".into()],
            since_start_min: None,
            exec_ns: None,
            detail: None,
        };
        let (t, b, data) = message(&n);
        assert_eq!(t, "Runners: CJMB $2.45");
        assert_eq!(
            b,
            "volume 9x pace · new high
Alert $2.45 · +5% = $2.57"
        );
        assert_eq!(
            data,
            json!({"symbol": "CJMB", "kind": "runners.new", "alert_id": "2026-10-22-CJMB-260"})
        );
        n.kind = NoticeKind::Breakout;
        n.price = 0.3;
        n.from_flag_pct = Some(12.34);
        n.reasons.clear();
        let (t, b, data) = message(&n);
        assert_eq!(t, "CJMB breaking out $0.3000");
        assert_eq!(
            b,
            "+12.3% from flag
Alert $0.3000 · +5% = $0.3150"
        );
        assert_eq!(data["kind"], "runners.breakout");
        n.kind = NoticeKind::New;
        assert_eq!(
            message(&n).1,
            "Flagged (experimental)
Alert $0.3000 · +5% = $0.3150"
        );
        // A buying burst: source, price, the move and its window, the research odds; a tap
        // opens the chart (runners.*).
        n.kind = NoticeKind::Burst;
        n.price = 2.1;
        n.from_flag_pct = Some(18.24);
        n.since_start_min = Some(6.4);
        n.reasons = vec!["$ rate 6.4× base".into(), "12 new highs in 15 s".into()];
        let (t, b, data) = message(&n);
        assert_eq!(t, "CJMB · Buying burst · $2.10");
        assert_eq!(
            b,
            "+18.2% in 6 min
Alert $2.10 · +5% = $2.21"
        );
        assert_eq!(data["kind"], "runners.burst");
        assert!(!t.to_lowercase().contains("buy ") && !b.to_lowercase().contains("buy "));
        // A "Run +20%" entry: the leg, its window and start, its liquidity floor.
        n.kind = NoticeKind::Run;
        n.price = 1.22;
        n.from_flag_pct = Some(22.0);
        n.since_start_min = Some(5.0);
        n.reasons = crate::rocket::run::reasons(&crate::zones::Run {
            start_ns: 0,
            start_price: 1.0,
            plus20_ns: 5 * 60_000_000_000,
            close: 1.22,
            exec_ns: 0,
            early: false,
        });
        let (t, b, data) = message(&n);
        assert_eq!(t, "CJMB · Run +20% · $1.22");
        assert_eq!(
            b,
            "+22.0% in 5 min off $1.00 · 25+ trades, $25k+
Alert $1.22 · +5% = $1.28"
        );
        assert_eq!(data["kind"], "runners.run");
        // A running entry: the move off the hour's low and its money.
        n.kind = NoticeKind::Running;
        n.price = 11.49;
        n.from_flag_pct = Some(15.26);
        n.since_start_min = None;
        n.reasons = vec![
            "+15% off the 60-min low (needs 12%)".into(),
            "new 1-hour high".into(),
            "$120k in 5 min".into(),
        ];
        let (t, b, data) = message(&n);
        assert_eq!(t, "CJMB · Running · $11.49");
        assert_eq!(
            b,
            "+15.3% in 60 min · $120k in 5 min · late in the move
Alert $11.49 · +5% = $12.06"
        );
        assert_eq!(data["kind"], "runners.running");
        assert!(t.chars().count() + b.chars().count() < 110, "{t} / {b}");
        // Off a low under 10 min old it is a fresh leg (INO 2026-10-30, 1.75 min off $0.59), not late.
        n.since_start_min = Some(1.75);
        assert_eq!(
            message(&n).1,
            "+15.3% in 60 min · $120k in 5 min · fresh leg off the low 1 min ago
Alert $11.49 · +5% = $12.06"
        );
        n.since_start_min = Some(0.5);
        assert!(message(&n).1.contains("fresh leg off the low 30 s ago"));
        n.since_start_min = Some(25.0);
        assert!(message(&n).1.contains("late in the move"));
        // A fast move: the held move, its window, the trading in it.
        n.kind = NoticeKind::Fast;
        n.price = 2.41;
        n.from_flag_pct = Some(8.44);
        n.since_start_min = Some(1.0);
        n.reasons = crate::rocket::fast::FastEntry {
            secs: 60,
            price: 2.41,
            held: 2.40,
            low: 2.213,
            gain: 0.0844,
            trades: 52,
            dollars: 71_200.0,
        }
        .reasons();
        let (t, b, data) = message(&n);
        assert_eq!(t, "CJMB · Fast move · $2.41");
        assert_eq!(
            b,
            "+8.4% in 60 s · 52 trades, $71k
Alert $2.41 · +5% = $2.53"
        );
        assert_eq!(data["kind"], "runners.fast");
    }

    #[test]
    fn burst_notices_quote_no_research_odds_at_any_price() {
        let mut n = Notice::test(NoticeKind::Burst, "PENY");
        for price in [0.12, 0.15, 2.5] {
            n.price = price;
            let (_, body, _) = message(&n);
            assert!(!body.contains("typ. ") && !body.contains("odds"), "{body}");
        }
    }

    #[test]
    fn the_reference_line_is_on_tick() {
        // The YMAT case (owner, 2026-10-23).
        assert_eq!(price_line(2.41), "Alert $2.41 · +5% = $2.53");
        // Sub-dollar on $0.0001; the +5% crosses $1 and goes to cents.
        assert_eq!(price_line(0.9999), "Alert $0.9999 · +5% = $1.05");
        assert_eq!(price_line(1.0), "Alert $1.00 · +5% = $1.05");
        // 25.725 exactly: half up, not the binary 25.7249… down.
        assert_eq!(price_line(24.5), "Alert $24.50 · +5% = $25.73");
        assert_eq!(price_line(0.4321), "Alert $0.4321 · +5% = $0.4537");
        // An alert price off tick is put on it first: $0.99996 is $1.00.
        assert_eq!(price_line(0.99996), "Alert $1.00 · +5% = $1.05");
        // Neutral wording: a reference, never advice.
        let l = price_line(2.41).to_lowercase();
        assert!(!l.contains("buy") && !l.contains("limit") && !l.contains("sell"));
    }

    #[test]
    fn the_spread_ends_the_reference_line_when_known() {
        assert_eq!(spread_pct(42), "0.42%");
        assert_eq!(spread_pct(99), "0.99%");
        assert_eq!(spread_pct(100), "1.0%");
        assert_eq!(spread_pct(157), "1.6%");
        assert_eq!(spread_pct(2_100), "21.0%");
        assert_eq!(spread_pct(0), "0.00%");
        // Every notice that carries a reference line carries the spread: the Runners paths, a
        // follow-up and the panel cues.
        for kind in [
            NoticeKind::New,
            NoticeKind::Burst,
            NoticeKind::Running,
            NoticeKind::Run,
            NoticeKind::Fast,
            NoticeKind::FollowUp,
            NoticeKind::RossCrossing,
        ] {
            let mut n = sample(kind);
            n.spread_bp = Some(157);
            let (_, body, _) = message(&n);
            assert!(
                body.lines()
                    .last()
                    .is_some_and(|l| l.starts_with("Alert ") && l.ends_with(" · spread 1.6%")),
                "{kind:?}: {body}"
            );
            // As wide as the +5% it would be measured against: no target price, the reason instead.
            n.spread_bp = Some(500);
            let (_, body, _) = message(&n);
            let line = body.lines().last().unwrap();
            assert!(
                line.starts_with("Alert $") && line.ends_with(" · spread 5.0% eats a +5% move"),
                "{kind:?}: {body}"
            );
            // Unknown: no spread at all, the line as before.
            n.spread_bp = None;
            let (_, body, _) = message(&n);
            assert!(!body.contains("spread"), "{kind:?}: {body}");
        }
        // The desk frame carries the number for the clients' chip, null when unknown.
        let mut n = sample(NoticeKind::Run);
        let frame = |n: &Notice| serde_json::from_str::<Value>(&desk_frame(n)).unwrap();
        assert!(frame(&n)["spreadBp"].is_null());
        n.spread_bp = Some(312);
        assert_eq!(frame(&n)["spreadBp"], 312);
        // "No live quote" only when the stage was answered with none; null otherwise.
        assert!(frame(&n)["noQuote"].is_null());
        n.spread_bp = None;
        n.no_quote = true;
        assert_eq!(frame(&n)["noQuote"], true);
    }

    #[test]
    fn a_long_body_drops_evidence_not_the_reference_line() {
        let n = Notice {
            spread_bp: None,
            no_quote: false,
            kind: NoticeKind::New,
            alert_id: "a".into(),
            symbol: "YMAT".into(),
            at_ns: 0,
            price: 2.41,
            from_flag_pct: None,
            reasons: vec!["x".repeat(60), "y".repeat(60)],
            since_start_min: None,
            exec_ns: None,
            detail: None,
        };
        let (_, b, _) = message(&n);
        assert_eq!(b, format!("{}\nAlert $2.41 · +5% = $2.53", "x".repeat(60)));
        assert!(b.chars().count() <= MAX_BODY_CHARS);
        // Every kind's body ends with the line.
        for kind in [
            NoticeKind::New,
            NoticeKind::Breakout,
            NoticeKind::Burst,
            NoticeKind::Running,
            NoticeKind::Run,
            NoticeKind::Fast,
        ] {
            let n = Notice {
                spread_bp: None,
                no_quote: false,
                kind,
                from_flag_pct: Some(8.0),
                since_start_min: Some(1.0),
                reasons: vec!["$120k in 5 min".into(), "52 trades, $71k in 60 s".into()],
                ..n.clone()
            };
            let (_, b, _) = message(&n);
            assert!(b.ends_with("\nAlert $2.41 · +5% = $2.53"), "{kind:?}: {b}");
            assert!(b.chars().count() <= MAX_BODY_CHARS, "{kind:?}: {b}");
        }
    }

    /// A notice of every kind as its source makes it (the newer kinds with their facts).
    fn sample(kind: NoticeKind) -> Notice {
        use crate::rocket::CueNotice;
        let mut n = Notice::test(kind, "YMAT");
        n.at_ns = 1_761_200_000_000_000_000;
        n.price = 2.71;
        n.from_flag_pct = Some(22.0);
        n.since_start_min = Some(5.0);
        n.reasons = vec!["+22% in 5 min off $2.22".into(), "25+ trades".into()];
        n.detail = match kind {
            NoticeKind::FollowUp => Some(NoticeDetail::FollowUp {
                path: AlertKind::Run,
                first: AlertKind::Fast,
                first_at_ns: n.at_ns - 3 * 60_000_000_000,
            }),
            NoticeKind::Shelf => Some(NoticeDetail::Shelf { lo: 0.38, hi: 0.42 }),
            NoticeKind::RossCrossing
            | NoticeKind::SignalsCrossing
            | NoticeKind::RossTrigger
            | NoticeKind::SignalsTrigger => Some(NoticeDetail::Cue(CueNotice {
                episode_id: "run:2026-10-23:YMAT:micro_pullback:3".into(),
                trigger: Some(2.75),
                also_signals: kind == NoticeKind::RossCrossing,
            })),
            NoticeKind::Halt | NoticeKind::HaltBull => Some(NoticeDetail::Halt {
                bull: true,
                risk: 72,
                band: 2.8,
                secs: Some(44),
            }),
            NoticeKind::F1u => Some(NoticeDetail::F1u(crate::c4_live::F1uNotice {
                l0: 2.0,
                h0: 2.6,
                lp: 2.45,
                trigger: 2.5,
                ext_base: Some(0.18),
                ign_end_ns: n.at_ns - 6 * 60_000_000_000,
                emitted_ns: n.at_ns + 60_000_000,
            })),
            NoticeKind::ResumedUp => Some(NoticeDetail::ResumedUp(
                crate::xhalt_live::ResumedUpNotice {
                    halt_ns: n.at_ns - 302_000_000_000,
                    resume_ns: Some(n.at_ns - 2_000_000_000),
                    reason: "LULD pause".into(),
                    halt_px: 2.62,
                    low15: 2.22,
                    run_in: 0.18,
                    reopen_start_ns: n.at_ns - 2_000_000_000,
                    reopen_res_s: 1,
                    emitted_ns: n.at_ns + 60_000_000,
                },
            )),
            NoticeKind::XFloat => Some(NoticeDetail::XFloat(crate::xfloat_live::XFloatNotice {
                float: 8_200_000.0,
                float_source: crate::xfloat_live::FLOAT_SOURCE,
                shares: 2_570_000,
                rotation: 0.3134,
                c1: 2.36,
                gain: 0.148,
                prior_high: 2.69,
                arrival_ns: Some(n.at_ns - 40_000_000),
                emitted_ns: n.at_ns + 1_000_000,
            })),
            NoticeKind::XGap | NoticeKind::XCtx => {
                Some(NoticeDetail::GapCtx(crate::gap_ctx::GapCtxNotice {
                    detector: if kind == NoticeKind::XGap {
                        "x-gap-1"
                    } else {
                        "x-ctx-1"
                    },
                    version: "v",
                    gap: if kind == NoticeKind::XGap {
                        0.204
                    } else {
                        0.0034
                    },
                    cum: 130_400.0,
                    trail: 120_000.0,
                    rvol: Some(12.2),
                    base_kind: 20,
                    level: if kind == NoticeKind::XGap { 2.25 } else { 2.70 },
                    c1: Some(2.25),
                    prev_run: Some(0.452),
                    session: "pre",
                    arrival_ns: Some(n.at_ns - 40_000_000),
                    emitted_ns: n.at_ns + 60_000_000,
                }))
            }
            NoticeKind::VwapReclaim | NoticeKind::LevelBreak => {
                let vw = kind == NoticeKind::VwapReclaim;
                Some(NoticeDetail::Rw2(crate::rw2_live::Rw2Notice {
                    detector: if vw { "rw2-vwapr-1" } else { "rw2-level-1" },
                    version: "v",
                    gain: if vw { 0.372 } else { 0.31 },
                    cum: 310_400.0,
                    trail: 64_000.0,
                    rvol: Some(if vw { 4.2 } else { 25.4 }),
                    level: if vw { 2.0 } else { 1.20 },
                    c1: Some(if vw { 1.5 } else { 1.0 }),
                    flush_depth: vw.then_some(0.0312),
                    trigger_ns: n.at_ns - 30_000_000_000,
                    session: "regular",
                    arrival_ns: Some(n.at_ns - 40_000_000),
                    emitted_ns: n.at_ns + 60_000_000,
                }))
            }
            NoticeKind::BGood => Some(NoticeDetail::BGood(crate::bgood::BGoodNotice {
                margin: -0.2,
                prob: 0.45,
                nth: 3,
                version: "e4273799d70e".into(),
                emitted_ns: n.at_ns + 60_000_000,
            })),
            NoticeKind::LStack => Some(NoticeDetail::LStack(crate::lstack::LStackNotice {
                lane: 'B',
                margin: -0.8,
                prob: 0.31,
                nth: 3,
                source: NoticeKind::SignalsTrigger,
                reasons: Vec::new(),
                version: "v".into(),
            })),
            NoticeKind::Waking => Some(NoticeDetail::Waking(crate::early_climb::WakingNotice {
                rise: 0.061,
                minutes: 45,
                volume: 5.2,
                dollars: 212_000.0,
                emitted_ns: 1,
            })),
            NoticeKind::FlatBurst => Some(NoticeDetail::Waking(crate::early_climb::WakingNotice {
                rise: 0.052,
                minutes: 4,
                volume: 31.0,
                dollars: 84_000.0,
                emitted_ns: 1,
            })),
            NoticeKind::ThinBurst => Some(NoticeDetail::Waking(crate::early_climb::WakingNotice {
                rise: 0.057,
                minutes: 3,
                volume: 3.1,
                dollars: 2_824.0,
                emitted_ns: 1,
            })),
            NoticeKind::Flag => Some(NoticeDetail::Flag(crate::early_climb::FlagNotice {
                pole: 0.22,
                minutes: 6,
                dip: 0.28,
                volume: 3.04,
                emitted_ns: 1,
            })),
            NoticeKind::EarlyClimb => Some(NoticeDetail::EarlyClimb(
                crate::early_climb::EarlyClimbNotice {
                    gain: 0.112,
                    minutes: 14.25,
                    dollars5: 62_400.0,
                    prob: 0.27,
                    emitted_ns: 1,
                },
            )),
            NoticeKind::N1 => Some(NoticeDetail::N1(crate::n1_live::N1Notice {
                low: 2.55,
                high: 2.74,
                gain: 0.0627,
                dollars: 112_400.0,
                prints: 140,
                rel: Some(14.2),
                emitted_ns: n.at_ns + 60_000_000,
            })),
            NoticeKind::Pullback | NoticeKind::PullbackCrossing => {
                Some(NoticeDetail::Pullback(crate::rocket::PullbackNotice {
                    episode_id: "run:2026-10-23:YMAT:micro_pullback:4".into(),
                    trigger: Some(2.75),
                    stop: Some(2.58),
                    dip_pct: Some(6.14),
                    retraced_pct: Some(31.0),
                    dip_volume_ratio: Some(0.4),
                    wick: None,
                    also_signals: kind == NoticeKind::PullbackCrossing,
                }))
            }
            _ => None,
        };
        n
    }

    /// The halt notices' text (plan "halt sounds", 2026-11-16): "SYM · Halted · $price" over the
    /// reason and the day's move; "SYM · Resumed · $price" over the halt's length and the change
    /// from the halt price. What the server does not know is left out.
    #[test]
    fn halt_texts() {
        use crate::rocket::TradingNotice;
        let n = |kind, price: f64, t: TradingNotice| Notice {
            spread_bp: None,
            no_quote: false,
            price,
            detail: Some(NoticeDetail::Trading(t)),
            ..Notice::test(kind, "XLAB")
        };
        let base = TradingNotice {
            reason: "LULD pause".into(),
            day_pct: Some(42.27),
            halt_price: Some(2.76),
            halted_ms: None,
            no_print: false,
            sound: "siren",
            test: false,
        };
        let (title, body, data) = message(&n(NoticeKind::Halted, 2.76, base.clone()));
        assert_eq!(title, "XLAB · Halted · $2.76");
        assert_eq!(body, "LULD pause · +42.3% on the day");
        assert_eq!(data["kind"], "halt.halted");
        assert_eq!(data["sound"], "siren");
        assert!(data.get("test").is_none());
        // No previous close: no day's move. A sub-dollar stock keeps four places.
        let (title, body, _) = message(&n(
            NoticeKind::Halted,
            0.4321,
            TradingNotice {
                reason: "News pending".into(),
                day_pct: None,
                ..base.clone()
            },
        ));
        assert_eq!(title, "XLAB · Halted · $0.4321");
        assert_eq!(body, "News pending");
        let resumed = TradingNotice {
            day_pct: None,
            halted_ms: Some(5 * 60_000 + 10_000),
            sound: "chime",
            ..base.clone()
        };
        let (title, body, data) = message(&n(NoticeKind::Resumed, 3.10, resumed.clone()));
        assert_eq!(title, "XLAB · Resumed · $3.10");
        assert_eq!(body, "Halted 5 min · +12.3% from $2.76");
        assert_eq!(data["kind"], "halt.resumed");
        assert_eq!(data["sound"], "chime");
        let (_, body, _) = message(&n(
            NoticeKind::Resumed,
            2.76,
            TradingNotice {
                no_print: true,
                halted_ms: Some(45_000),
                ..resumed.clone()
            },
        ));
        assert_eq!(body, "Halted 45 s · no print yet");
        let (_, body, _) = message(&n(
            NoticeKind::Resumed,
            1.5,
            TradingNotice {
                halted_ms: Some(72 * 60_000),
                halt_price: Some(2.0),
                ..resumed
            },
        ));
        assert_eq!(body, "Halted 1 h 12 min · -25.0% from $2.00");
        // The Settings test: the same frame, flagged so a click opens no chart.
        let t = crate::alerts::halts::test_notice(false, 1_763_300_000_000);
        let f: Value = serde_json::from_str(&desk_frame(&t)).unwrap();
        assert_eq!(f["type"], "runners.notice");
        assert_eq!(f["kind"], "halt.halted");
        assert_eq!(f["data"]["test"], true);
        assert_eq!(f["title"], "TEST · Halted · $2.76");
        assert_ne!(
            f["id"],
            serde_json::from_str::<Value>(&desk_frame(&crate::alerts::halts::test_notice(
                false,
                1_763_300_001_000
            )))
            .unwrap()["id"]
        );
    }

    /// Review of 75d6418: a shelf under $0.15 (outside the shelf research) quotes no odds.
    #[test]
    fn shelf_odds_only_where_they_were_measured() {
        let mut n = sample(NoticeKind::Shelf);
        n.detail = Some(NoticeDetail::Shelf { lo: 0.12, hi: 0.13 });
        let (_, body, _) = message(&n);
        assert!(body.contains("historical odds unavailable"), "{body}");
        n.detail = Some(NoticeDetail::Shelf { lo: 0.38, hi: 0.42 });
        let (_, body, _) = message(&n);
        assert!(body.contains("1 in 3"), "{body}");
    }

    /// Desktop and web carry exactly the phone text for every kind, with the event id, the
    /// copy-ticker data and the reference line; nothing is worded as advice.
    #[test]
    fn every_kind_has_one_text_on_every_surface() {
        for kind in NoticeKind::ALL {
            let n = sample(kind);
            let (title, body, data) = message(&n);
            let f: Value = serde_json::from_str(&desk_frame(&n)).unwrap();
            assert_eq!(f["title"], title.as_str());
            assert_eq!(f["body"], body.as_str());
            assert_eq!(f["data"], data);
            assert_eq!(f["id"], n.event_id());
            assert_eq!(f["kind"], data_kind(kind));
            assert_eq!(data["symbol"], "YMAT");
            assert_eq!(data["alert_id"], n.alert_id.as_str());
            assert!(title.contains("YMAT"), "{kind:?}: {title}");
            // Exchange halts carry no reference line: there is no entry to price (trading_message).
            let halts = matches!(kind, NoticeKind::Halted | NoticeKind::Resumed);
            assert!(
                halts || body.ends_with("Alert $2.71 · +5% = $2.85"),
                "{kind:?}: {body}"
            );
            assert!(body.chars().count() <= MAX_BODY_CHARS, "{kind:?}: {body}");
            let all = format!("{title} {body}").to_lowercase();
            assert!(
                !all.contains("buy ") && !all.contains("sell ") && !all.contains("enter"),
                "{kind:?}: {all}"
            );
        }
        let t = |k| {
            let (t, b, _) = message(&sample(k));
            (t, b.lines().next().unwrap_or_default().to_string())
        };
        assert_eq!(
            t(NoticeKind::FollowUp),
            (
                "YMAT · Run +20% (after Fast move 3 min ago) · $2.71".into(),
                "+22.0% in 5 min off $2.22 · 25+ trades, $25k+".into()
            )
        );
        assert_eq!(
            t(NoticeKind::Shelf),
            (
                "YMAT · Volume shelf · $2.71".into(),
                "In volume shelf $0.38–0.42 · about 1 in 3 hold, 1 in 2 fail".into()
            )
        );
        assert_eq!(
            t(NoticeKind::RossCrossing),
            (
                "YMAT · Ross · Crossing · $2.71".into(),
                "Above the $2.75 pullback trigger · bar close pending · also on Signals".into()
            )
        );
        assert_eq!(
            t(NoticeKind::SignalsCrossing).0,
            "YMAT · Signals · Crossing · $2.71"
        );
        assert_eq!(
            t(NoticeKind::RossTrigger),
            (
                "YMAT · Ross · At trigger · $2.71".into(),
                "1.5% below the $2.75 pullback trigger".into()
            )
        );
        assert_eq!(
            t(NoticeKind::Halt),
            (
                "YMAT · Halt watcher · $2.71".into(),
                "Upper band $2.80 · ~45 s at this pace · buying pressure, halt risk 72/100".into()
            )
        );
        assert_eq!(
            t(NoticeKind::HaltBull),
            (
                "YMAT · Halt risk · buying · $2.71".into(),
                "Upper band $2.80 · ~45 s at this pace · buying pressure, halt risk 72/100".into()
            )
        );
        assert_eq!(
            t(NoticeKind::ResumedUp),
            (
                "YMAT · Resumed up · $2.71".into(),
                "Reopened +3.4% over $2.62 halt price · ran +18% into the LULD pause · v2 research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::XFloat),
            (
                "YMAT · Float rotation · $2.71".into(),
                "31% of its 8.2M float traded today · +15% on the $2.36 close · new high".into()
            )
        );
        assert_eq!(
            t(NoticeKind::BGood),
            (
                "YMAT · Model pick · $2.71".into(),
                "Model score 0.45 · pick 3 today · research v2 model".into()
            )
        );
        assert_eq!(
            t(NoticeKind::LStack),
            (
                "YMAT · Model pick · $2.71".into(),
                "Model score 0.31 · from a Signals trigger · pick 3 today · stack model".into()
            )
        );
        assert_eq!(
            t(NoticeKind::Waking),
            (
                "YMAT · Waking up · $2.71".into(),
                "+6% in 45 min after a long flat stretch · volume 5x and building".into()
            )
        );
        assert_eq!(
            t(NoticeKind::FlatBurst),
            (
                "YMAT · Burst from flat · $2.71".into(),
                "+5% in 4 min out of a very flat stretch · volume 20x+ and building".into()
            )
        );
        assert_eq!(
            t(NoticeKind::ThinBurst),
            (
                "YMAT · Early burst, thin volume · $2.71".into(),
                "+6% in 3 min · only $2.8K traded so far".into()
            )
        );
        assert_eq!(
            t(NoticeKind::Flag),
            (
                "YMAT · Flag break · $2.71".into(),
                "+22% climb, then 6 min of rest that gave back 28% · volume 3.0x on the break"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::EarlyClimb),
            (
                "YMAT · Early climb · $2.71".into(),
                "+11% in 14 min from its low · $62K in 5 min · model score 0.27".into()
            )
        );
        assert_eq!(
            t(NoticeKind::F1u),
            (
                "YMAT · F1 · first pullback · $2.71".into(),
                "+30% leg $2.00→$2.60, pulled back to $2.45 · crossed $2.50 · Engine A research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::XGap),
            (
                "YMAT · Pre-market high · $2.71".into(),
                "+20% gap · new high over $2.25 · $130K since 4:00, 5-min 12× usual · v2 research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::XCtx),
            (
                "YMAT · Day 2 · above yesterday's high · $2.71".into(),
                "Ran +45% yesterday · crossed $2.70 · $130K today, 5-min 12× usual · v2 research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::VwapReclaim),
            (
                "YMAT · VWAP reclaim · $2.71".into(),
                "3.1% flush, VWAP $2.00 reclaimed 30 s · +37% today · 5-min 4× usual · v2 research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::LevelBreak),
            (
                "YMAT · 20-day high break · $2.71".into(),
                "Held 60 s over 20-day high $1.20 · +31% on $1.00 · 5-min 25× usual · v2 research"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::Pullback),
            (
                "YMAT · Pullback setting up · $2.71".into(),
                "Trigger $2.75 · stop $2.58 · dipped 6.1% (31% of the move) · volume in dip 0.4×"
                    .into()
            )
        );
        assert_eq!(
            t(NoticeKind::PullbackCrossing),
            (
                "YMAT · Pullback · Crossing · $2.71".into(),
                "Above the $2.75 pullback trigger · bar close pending · also on Signals".into()
            )
        );
        let (_, _, setup) = message(&sample(NoticeKind::Pullback));
        assert_eq!(
            (setup["kind"].as_str(), setup["stage"].as_str()),
            (Some("runners.pullback"), Some("setup"))
        );
        let f: Value =
            serde_json::from_str(&desk_frame(&sample(NoticeKind::PullbackCrossing))).unwrap();
        assert_eq!(
            (f["alsoSignals"].clone(), f["data"]["stage"].clone()),
            (json!(true), json!("crossing"))
        );
        let f: Value =
            serde_json::from_str(&desk_frame(&sample(NoticeKind::RossCrossing))).unwrap();
        assert_eq!(f["alsoSignals"], true);
        assert_eq!(f["data"]["also_signals"], true);
    }

    #[test]
    fn pullback_wick_data_is_observational_and_identical_on_phone_and_desk() {
        for kind in [NoticeKind::Pullback, NoticeKind::PullbackCrossing] {
            let mut n = sample(kind);
            let (_, original_body, _) = message(&n);
            let Some(NoticeDetail::Pullback(p)) = &mut n.detail else {
                panic!("pullback facts")
            };
            p.wick = Some(stock_context::MicroWick::measure(
                Some([105, 120, 100, 108]),
                15,
                32,
            ));
            let (_, body, data) = message(&n);
            assert_eq!(
                body, original_body,
                "observation does not change the notice"
            );
            assert_eq!(data["mp5_wick"]["status"], "flagged");
            assert_eq!(data["mp5_wick"]["known_at"], 32);
            let desk: Value = serde_json::from_str(&desk_frame(&n)).unwrap();
            assert_eq!(desk["data"], data);
        }
    }

    /// Owner, 2026-10-30 ("I don't want to keep missing alerts because they weren't delivered to
    /// my phone"): every distinct event on one stock is sent, however close together. These are
    /// the sequences the per-stock gap and the merge used to hold back.
    #[test]
    fn every_distinct_event_on_one_stock_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = Prefs::default();
        let s = 1_000;
        let t0 = 10 * MIN;
        let mut d = RunnersDelivery::open(dir.path());
        let mut go = |kind: NoticeKind, alert_id: &str, now: i64| {
            let mut n = Notice::test(kind, "TNMG");
            n.alert_id = alert_id.into();
            d.decide(&n.event_id(), 1, &prefs, now, now, day(30), 7 * 60 + 49)
        };
        // TNMG: a pullback notice, then a follow-up 13 s later (7:49:45, held as symbol_limit).
        assert_eq!(go(NoticeKind::Pullback, "ep-7", t0), Decision::Send);
        assert_eq!(
            go(NoticeKind::FollowUp, "2026-10-30-TNMG-1-run", t0 + 13 * s),
            Decision::Send
        );
        // TNMG 7:19: a flag, then its "15s new high since alert" breakout inside 30 s (held as
        // merged that day).
        let t1 = t0 + 5 * MIN;
        assert_eq!(go(NoticeKind::New, "2026-10-30-TNMG-2", t1), Decision::Send);
        assert_eq!(
            go(NoticeKind::Breakout, "2026-10-30-TNMG-2", t1 + 20 * s),
            Decision::Send
        );
        // WFF 2026-10-26: Running, Fast move and Breakout within 14 s: all three.
        let t2 = t1 + 5 * MIN;
        assert_eq!(
            go(NoticeKind::Running, "2026-10-30-TNMG-3", t2),
            Decision::Send
        );
        assert_eq!(
            go(NoticeKind::Fast, "2026-10-30-TNMG-4", t2 + s),
            Decision::Send
        );
        assert_eq!(
            go(NoticeKind::Breakout, "2026-10-30-TNMG-3", t2 + 14 * s),
            Decision::Send
        );
        // New evidence of every kind straight after: a shelf entry, crossings, a halt gauge.
        for (k, id) in [
            (NoticeKind::Shelf, "2026-10-30-TNMG-3-z1"),
            (NoticeKind::RossCrossing, "ep-8"),
            (NoticeKind::PullbackCrossing, "ep-7"),
            (NoticeKind::Halt, "TNMG-h1"),
        ] {
            assert_eq!(go(k, id, t2 + 15 * s), Decision::Send, "{k:?}");
        }
        // The same event again is still a duplicate.
        assert_eq!(
            go(NoticeKind::Breakout, "2026-10-30-TNMG-3", t2 + 16 * s),
            Decision::Held(Hold::Duplicate)
        );
    }
}
