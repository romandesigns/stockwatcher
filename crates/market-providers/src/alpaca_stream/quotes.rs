//! Quote recording (2026-12-10, AI panel plan P0, owner decision 4): NBBO-side quotes for the
//! stocks the live models score, recorded beside the trades so a model trained on quote features
//! is served the same features live. Off unless `LIVE_QUOTES=1` (`crate::config`).
//!
//! # Why only some symbols, and which
//!
//! A whole-market quote subscription is the SIP's busiest stream by far (measured on 2026-12-07..09
//! with the historical endpoint: several hundred million to over a billion quotes a day,
//! dominated by ETFs and large caps we never score). The models score the **b-good-2 scope**:
//! a stock whose latest OHLC-counted print is inside the price band ($0.10–$25 by default,
//! `PRICE_BAND_MIN`/`PRICE_BAND_MAX`, the server's own band) and recent, and whose security type
//! is not excluded (`n1_live::logic::sec_type` in the server; [`excluded_asset`] is a copy, kept
//! in step by a server test). That was ~3,480 symbols a day and 61–86 million quotes, about
//! twice their trades, ~1 GB a day sealed (`outputs/stockwatcher-ai-panel/P0-QUOTES.md`).
//!
//! So the subscription follows the market: [`BandTracker`] watches the trades the recording tap
//! already parses and keeps the set of symbols with an in-band OHLC print in the last
//! [`QuoteRecording::idle`] (10 minutes by default; long enough that a stock trading every few
//! minutes is not subscribed and dropped over and over, and that the quotes before an alert are
//! there). Optionally only symbols whose in-band range today reached
//! [`QuoteRecording::min_range`] (movers only: ~10–14M quotes a day at 10 %). The set is
//! published at most every [`QuoteRecording::update_every`] and capped at
//! [`QuoteRecording::max_symbols`] (the most recently active kept), and the reader sends the
//! difference as `subscribe` / `unsubscribe` actions on the one stream connection the account
//! allows. Alpaca's Algo Trader Plus has no websocket symbol limit (docs "About Market Data API",
//! read 2026-12-10); the cap is ours, so a runaway set cannot trip `405 symbol limit exceeded`.
//!
//! # Never in the market's way
//!
//! - **The market's ingest never sees a quote.** [`crate::alpaca_stream::protocol::parse_frame`]
//!   still ignores `q` messages; only this module's thread parses them
//!   ([`crate::alpaca_stream::protocol::parse_quotes`]). A frame that carries nothing but quotes
//!   ([`quote_only`]) does not even go to the parser's queue or the trade recording: the reader
//!   hands it here and moves on. A frame mixing quotes and trades goes both ways (the parser
//!   skips its quotes as ignored messages).
//! - **Its own thread, queue and recorder.** The reader offers each quote frame to a bounded
//!   queue (frames and bytes, [`QuoteRecording::queue_bytes`]) without ever waiting; full drops
//!   the frame from the quote recording, counted ([`QuoteStats`]). The thread (`alpaca-quotes`)
//!   parses, stamps and appends to a second [`Recorder`] over its own archive root
//!   (`LIVE_QUOTES_ROOT`, default `$ARCHIVE_ROOT/quotes`), whose own queue drops and counts too.
//!   The parser never waits for this thread (it waits only for the trade tap, as before).
//! - **The band tracker runs on the trade tap's thread**, which already parses every trade: one
//!   condition check, one band compare and one hash-map write per print (~50 ns, `tracker_cost`),
//!   and the publish every few seconds (the thread wakes every 250 ms when no frame comes, so a
//!   change is never stuck behind a quiet feed). That thread is not the market's: it runs ahead of
//!   the parser (the parser waits at most [`super::client::TAP_WAIT`] for it, and it is ~20x
//!   faster than the ingest).
//! - **A subscription error never costs the trade stream more than a reconnect.** Alpaca answers
//!   a bad subscription with an `error` that ends the session; if quote actions were sent in it,
//!   the reconnect does not wait the full backoff, and quotes stay off for the rest of the
//!   process ([`QuoteStats::disabled`], logged as an error) so the error cannot repeat.
//!
//! # Where they go, and replay
//!
//! `$LIVE_QUOTES_ROOT/<day>/live/<SYMBOL>.swa` is the archive's ordinary live layout and
//! format (`market_archive::live`): `Quote` events of the event contract in arrival order, sealed
//! after the day like the trade recording, retired to `live-original/` and released only after a
//! verified durable copy (`LIVE_QUOTES_DURABLE_DIR`, default `$LIVE_ORIGINAL_DURABLE_DIR/quotes`).
//! A separate root rather than the trade files, deliberately:
//!
//! - the trade files are what a restart reloads into the charts (`server::history`, with a
//!   recorder barrier) and what replay and the nightly import replace; at ~2 quotes per trade for
//!   these symbols, putting quotes there would triple what a chart load decodes and feed quotes
//!   into a replayed market that was never measured with them;
//! - a day with quotes and a day without are then the same to replay (it never opens this root),
//!   and research joins the two by symbol and time, reading the quote day with the archive's own
//!   reader.

use super::protocol::parse_quotes;
use crate::recorder::Recorder;
use market_events::conditions::trade_effect;
use market_events::session::trading_date;
use market_events::{MarketEvent, Price, Source, Trade, UnixNanos};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite;

/// The quote recording's settings (`LIVE_QUOTES*`, `crate::config`).
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteRecording {
    /// Inclusive price band, the server's (`PRICE_BAND_MIN` / `PRICE_BAND_MAX`).
    pub band_lo: Price,
    pub band_hi: Price,
    /// A symbol stays subscribed this long after its last in-band OHLC print.
    pub idle: Duration,
    /// Only symbols whose in-band high/low today reached this fraction (0.10 = 10 %); 0 = every
    /// active in-band symbol (the b-good-2 scope).
    pub min_range: f64,
    /// Most symbols subscribed at once (the most recently active are kept).
    pub max_symbols: usize,
    /// Least time between two published sets (and so between two subscription changes).
    pub update_every: Duration,
    /// Bytes of frame text the quote queue holds before it drops.
    pub queue_bytes: usize,
    /// Symbols never subscribed: excluded security types from `assets.json` ([`excluded_asset`]).
    pub excluded: Arc<HashSet<String>>,
}

impl QuoteRecording {
    pub const DEFAULT_IDLE: Duration = Duration::from_secs(600);
    /// Above the ~3,500 symbols of the measured days' whole scope, so the cap only bites on a
    /// day far busier than any measured.
    pub const DEFAULT_MAX_SYMBOLS: usize = 5_000;
    pub const DEFAULT_UPDATE_EVERY: Duration = Duration::from_secs(5);
    /// 128 MiB: the measured peak minute was ~14k quotes/s (15:59 ET) at ~130 bytes of frame
    /// text each, ~2 MB/s, against a thread that parses ~0.75M quotes/s (`quote_parse_cost`, 1.3 us
    /// a quote on the dev machine); the bound is for a disk
    /// that stalls behind the recorder.
    pub const DEFAULT_QUEUE_BYTES: usize = 128 << 20;

    /// The defaults around a band.
    pub fn new(band_lo: Price, band_hi: Price) -> Self {
        QuoteRecording {
            band_lo,
            band_hi,
            idle: Self::DEFAULT_IDLE,
            min_range: 0.0,
            max_symbols: Self::DEFAULT_MAX_SYMBOLS,
            update_every: Self::DEFAULT_UPDATE_EVERY,
            queue_bytes: Self::DEFAULT_QUEUE_BYTES,
            excluded: Arc::default(),
        }
    }
}

/// Counters of the quote recording, readable from any thread.
#[derive(Debug, Default)]
pub struct QuoteStats {
    /// Frames offered to the quote queue, and those it dropped (full), with their quotes.
    pub frames: AtomicU64,
    pub dropped_frames: AtomicU64,
    pub dropped: AtomicU64,
    /// Frames that carried only quotes (never queued for the parser or the trade recording).
    pub quote_only_frames: AtomicU64,
    /// Quotes appended to the recorder, and `q` messages that could not be read.
    pub recorded: AtomicU64,
    pub malformed: AtomicU64,
    /// Bytes in the queue now, and the most it held since the last log line.
    pub queue_bytes: AtomicU64,
    pub peak_bytes: AtomicU64,
    /// Symbols in the last published set, and in the provider's last subscription echo.
    pub wanted: AtomicU64,
    pub subscribed: AtomicU64,
    /// `subscribe` / `unsubscribe` actions sent.
    pub actions: AtomicU64,
    /// Set once a session ended on an error after quote actions: no more quote subscriptions
    /// for the life of the process (module docs).
    pub disabled: AtomicBool,
}

/// What the reader needs to run the quote side of a session.
pub(crate) struct QuoteLink {
    pub tap: std::sync::mpsc::SyncSender<QuoteFrame>,
    pub wanted: watch::Receiver<Arc<Vec<String>>>,
    pub stats: Arc<QuoteStats>,
    pub queue_bytes: usize,
}

/// One frame for the quote thread: the reader's shared text, no copy.
pub(crate) struct QuoteFrame {
    pub text: tungstenite::Utf8Bytes,
    pub at: UnixNanos,
    pub source: Source,
}

/// Whether a frame may carry a quote. Alpaca writes compact JSON; the spaced spelling is accepted
/// so a formatting change cannot silently stop the recording (as `names_status`).
pub(crate) fn names_quote(text: &str) -> bool {
    text.contains("\"T\":\"q\"") || text.contains("\"T\": \"q\"")
}

/// Whether every message of a frame is a quote: each Alpaca message has exactly one `"T"` key,
/// so the frame is quotes only when the counts agree. Conservative: anything unexpected (a
/// spaced spelling, a control message) makes it `false`, and the frame then also takes the
/// ordinary path, where the parser ignores its quotes.
pub(crate) fn quote_only(text: &str) -> bool {
    let q = text.matches("\"T\":\"q\"").count();
    q > 0 && q == text.matches("\"T\":").count()
}

/// Hands a frame to the quote thread without ever waiting; full drops it, counted.
pub(crate) fn offer(
    link: &QuoteLink,
    text: &tungstenite::Utf8Bytes,
    at: UnixNanos,
    source: Source,
) {
    let s = &link.stats;
    s.frames.fetch_add(1, Ordering::Relaxed);
    let len = text.len() as u64;
    let lost = || {
        if s.dropped_frames.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::warn!(
                "alpaca quotes: queue full; quote frames are missing from the quote recording"
            );
        }
        s.dropped.fetch_add(
            text.as_str().matches("\"T\":\"q\"").count() as u64,
            Ordering::Relaxed,
        );
    };
    if s.queue_bytes.load(Ordering::Relaxed) + len > link.queue_bytes as u64 {
        lost();
        return;
    }
    let now = s.queue_bytes.fetch_add(len, Ordering::Relaxed) + len;
    let f = QuoteFrame {
        text: text.clone(),
        at,
        source,
    };
    match link.tap.try_send(f) {
        Ok(()) => {
            s.peak_bytes.fetch_max(now, Ordering::Relaxed);
        }
        Err(_) => {
            s.queue_bytes.fetch_sub(len, Ordering::Relaxed);
            lost();
        }
    }
}

/// How often the quote thread logs its counters (one line, info).
pub const LOG_EVERY: Duration = Duration::from_secs(60);

/// The quote thread: every quote frame parsed, stamped as the trade path stamps (the frame's
/// read time, raised to this thread's running maximum: `crate::live`), appended to the quote
/// recorder. Ends when the reader is gone.
pub(crate) fn quote_thread(
    rx: std::sync::mpsc::Receiver<QuoteFrame>,
    rec: Recorder,
    event_time: bool,
    stats: Arc<QuoteStats>,
) {
    let mut last = i64::MIN;
    let mut log_at = Instant::now() + LOG_EVERY;
    let mut at_log = (0u64, 0u64, 0u64);
    loop {
        let f = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(f) => Some(f),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if let Some(f) = f {
            stats
                .queue_bytes
                .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
            if let Ok((quotes, bad)) = parse_quotes(f.text.as_str(), f.source) {
                let n = quotes.len() as u64;
                for q in quotes {
                    let mut e = MarketEvent::Quote(q);
                    if let MarketEvent::Quote(q) = &mut e {
                        q.receive_ts = Some(if event_time { q.event_ts } else { f.at });
                    }
                    last = crate::live::stamp_delivery(&mut e, f.at, last);
                    rec.append(&e);
                }
                stats.recorded.fetch_add(n, Ordering::Relaxed);
                stats.malformed.fetch_add(bad, Ordering::Relaxed);
            } else {
                stats.malformed.fetch_add(1, Ordering::Relaxed);
            }
        }
        if Instant::now() >= log_at {
            log_at = Instant::now() + LOG_EVERY;
            let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
            let now = (g(&stats.recorded), g(&stats.dropped), rec.dropped());
            tracing::info!(
                wanted = g(&stats.wanted),
                subscribed = g(&stats.subscribed),
                recorded_minute = now.0 - at_log.0,
                dropped_minute = now.1 - at_log.1,
                recorder_dropped_minute = now.2 - at_log.2,
                quote_only_frames = g(&stats.quote_only_frames),
                peak_queue_bytes = stats.peak_bytes.swap(0, Ordering::Relaxed),
                malformed = g(&stats.malformed),
                actions = g(&stats.actions),
                disabled = stats.disabled.load(Ordering::Relaxed),
                "alpaca quotes (the quote recording; never on the market's path)"
            );
            at_log = now;
        }
    }
}

/// One symbol's state in the [`BandTracker`].
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// Execution time of its last in-band OHLC print.
    last: i64,
    /// In-band OHLC low and high today (micro-dollars), and the trading date they belong to.
    lo: i64,
    hi: i64,
    day: chrono::NaiveDate,
}

/// The set of symbols to record quotes for, from the trades (module docs). Owned by the trade
/// tap's thread; the reader reads what it publishes.
pub(crate) struct BandTracker {
    cfg: QuoteRecording,
    seen: HashMap<String, Seen>,
    /// The latest execution time seen: the tracker's clock (prints, not the machine, so a test
    /// or a replayed capture decides the same).
    now: i64,
    next_publish: Instant,
    published: Arc<Vec<String>>,
    tx: watch::Sender<Arc<Vec<String>>>,
    stats: Arc<QuoteStats>,
}

impl BandTracker {
    pub fn new(
        cfg: QuoteRecording,
        stats: Arc<QuoteStats>,
    ) -> (Self, watch::Receiver<Arc<Vec<String>>>) {
        let (tx, rx) = watch::channel(Arc::new(Vec::new()));
        (
            BandTracker {
                cfg,
                seen: HashMap::new(),
                now: i64::MIN,
                next_publish: Instant::now(),
                published: Arc::new(Vec::new()),
                tx,
                stats,
            },
            rx,
        )
    }

    /// One print, as the trade tap parsed it.
    pub fn see(&mut self, t: &Trade) {
        let ts = t.event_ts.nanos();
        self.now = self.now.max(ts);
        let px = t.price.micros();
        // Cheapest test first: most of the market's prints are outside the band.
        if px < self.cfg.band_lo.micros() || px > self.cfg.band_hi.micros() {
            return;
        }
        if !trade_effect(&t.conditions, t.tape).updates_ohlc {
            return;
        }
        if let Some(s) = self.seen.get_mut(t.symbol.as_str()) {
            let day = trading_date(t.event_ts);
            if s.day != day {
                *s = Seen {
                    last: ts,
                    lo: px,
                    hi: px,
                    day,
                };
            } else {
                s.last = s.last.max(ts);
                s.lo = s.lo.min(px);
                s.hi = s.hi.max(px);
            }
            return;
        }
        if self.cfg.excluded.contains(t.symbol.as_str()) {
            return;
        }
        self.seen.insert(
            t.symbol.clone(),
            Seen {
                last: ts,
                lo: px,
                hi: px,
                day: trading_date(t.event_ts),
            },
        );
    }

    /// Publishes the set if it is time and it changed. Called after each frame.
    pub fn maybe_publish(&mut self) {
        if Instant::now() < self.next_publish {
            return;
        }
        self.next_publish = Instant::now() + self.cfg.update_every;
        let v = self.wanted();
        self.stats.wanted.store(v.len() as u64, Ordering::Relaxed);
        if *v != *self.published {
            self.published = Arc::new(v);
            self.tx.send_replace(self.published.clone());
        }
    }

    /// The set now: symbols idle past the window are forgotten, the movers filter applied, the
    /// cap keeping the most recently active, sorted.
    pub fn wanted(&mut self) -> Vec<String> {
        let idle = i64::try_from(self.cfg.idle.as_nanos()).unwrap_or(i64::MAX);
        let horizon = self.now.saturating_sub(idle);
        self.seen.retain(|_, s| s.last >= horizon);
        let today = trading_date(UnixNanos(self.now.max(0)));
        let min_range = self.cfg.min_range;
        let mut v: Vec<(&String, i64)> = self
            .seen
            .iter()
            .filter(|(_, s)| {
                min_range <= 0.0
                    || (s.day == today
                        && s.lo > 0
                        && (s.hi as f64 / s.lo as f64 - 1.0) >= min_range)
            })
            .map(|(k, s)| (k, s.last))
            .collect();
        if v.len() > self.cfg.max_symbols {
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            v.truncate(self.cfg.max_symbols);
        }
        let mut out: Vec<String> = v.into_iter().map(|(k, _)| k.clone()).collect();
        out.sort();
        out
    }
}

/// Most symbols in one `subscribe` / `unsubscribe` action: keeps each message small (Alpaca
/// echoes the whole list after every action anyway).
pub const ACTION_CHUNK: usize = 500;

/// The actions that take `current` to `wanted`: unsubscribes first (they free room under any
/// limit), each at most [`ACTION_CHUNK`] symbols.
pub(crate) fn actions(current: &BTreeSet<String>, wanted: &[String]) -> Vec<serde_json::Value> {
    let want: BTreeSet<&String> = wanted.iter().collect();
    let remove: Vec<&String> = current.iter().filter(|s| !want.contains(s)).collect();
    let add: Vec<&String> = wanted.iter().filter(|s| !current.contains(*s)).collect();
    let mut out = Vec::new();
    for c in remove.chunks(ACTION_CHUNK) {
        out.push(serde_json::json!({"action": "unsubscribe", "quotes": c}));
    }
    for c in add.chunks(ACTION_CHUNK) {
        out.push(serde_json::json!({"action": "subscribe", "quotes": c}));
    }
    out
}

/// A copy of the server's `n1_live::logic::sec_type(..) == Excluded` (`universe-v1`'s rule):
/// ETFs, funds, warrants, rights, units, preferreds, notes. Duplicated on purpose, since this
/// crate cannot depend on the server's; a server test runs both over the same names, so a
/// change to one that misses the other fails there. `name` is the asset's name from
/// `assets.json` (`None`: unknown, never excluded, as there).
pub fn excluded_asset(sym: &str, name: Option<&str>) -> bool {
    if let Some((_, suf)) = sym.split_once('.') {
        let s = suf.to_ascii_uppercase();
        if s == "U"
            || s.starts_with("WS")
            || s == "RT"
            || s == "R"
            || s.starts_with("PR")
            || s == "WI"
        {
            return true;
        }
    }
    let Some(name) = name else { return false };
    if name.contains('%') {
        return true;
    }
    const WORDS: [&str; 19] = [
        "etf",
        "etn",
        "etns",
        "fund",
        "funds",
        "ishares",
        "proshares",
        "direxion",
        "warrant",
        "warrants",
        "right",
        "rights",
        "unit",
        "units",
        "preferred",
        "preference",
        "notes",
        "debenture",
        "debentures",
    ];
    const PHRASES: [&str; 4] = [
        "exchange traded",
        "depositary shares representing",
        "when issued",
        "trust units",
    ];
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| WORDS.contains(w)) {
        return true;
    }
    let joined = format!(" {} ", words.join(" "));
    PHRASES.iter().any(|p| joined.contains(&format!(" {p} ")))
}

/// The excluded symbols of an asset map.
pub fn excluded_from_assets(assets: &market_archive::AssetMap) -> HashSet<String> {
    assets
        .iter()
        .filter(|(s, a)| excluded_asset(s, Some(&a.name)))
        .map(|(s, _)| s.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_events::Tape;

    fn trade(sym: &str, secs: i64, cents: i64, conditions: &[&str]) -> Trade {
        // 2026-12-09 14:30:00 UTC + secs.
        Trade {
            symbol: sym.into(),
            event_ts: UnixNanos(1_796_826_600_000_000_000 + secs * 1_000_000_000),
            receive_ts: None,
            price: Price::from_cents(cents),
            size: 100,
            session: None,
            update: None,
            exchange: "V".into(),
            conditions: conditions.iter().map(|c| c.to_string()).collect(),
            tape: Tape::C,
            source: Source::AlpacaSip,
            source_seq: 1,
        }
    }

    fn tracker(cfg: QuoteRecording) -> (BandTracker, watch::Receiver<Arc<Vec<String>>>) {
        BandTracker::new(cfg, Arc::default())
    }

    fn band() -> QuoteRecording {
        QuoteRecording::new(Price::from_cents(10), Price::from_cents(2500))
    }

    #[test]
    fn in_band_ohlc_prints_enter_and_idle_ones_leave() {
        let mut cfg = band();
        cfg.excluded = Arc::new(["ABCW".to_string()].into_iter().collect());
        let (mut t, _rx) = tracker(cfg);
        t.see(&trade("AAA", 0, 300, &["@"]));
        t.see(&trade("BIG", 0, 30_000, &["@"])); // above the band
        t.see(&trade("PENY", 0, 5, &["@"])); // below it
        t.see(&trade("ODD", 0, 300, &["@", "I"])); // odd lot: volume only, no OHLC
        t.see(&trade("ABCW", 0, 50, &["@"])); // excluded security type
        t.see(&trade("EDGE", 0, 2500, &["@"])); // the band is inclusive
        assert_eq!(t.wanted(), vec!["AAA".to_string(), "EDGE".to_string()]);
        // Ten minutes and a second later (the clock is the prints'), only the fresh one stays.
        t.see(&trade("AAA", 601, 310, &["@"]));
        assert_eq!(t.wanted(), vec!["AAA".to_string()]);
        // A print outside the band does not refresh it: it leaves once idle.
        t.see(&trade("AAA", 900, 2600, &["@"]));
        t.see(&trade("ZZZ", 1202, 100, &["@"]));
        assert_eq!(t.wanted(), vec!["ZZZ".to_string()]);
    }

    #[test]
    fn movers_only_and_the_cap() {
        let mut cfg = band();
        cfg.min_range = 0.10;
        let (mut t, _rx) = tracker(cfg.clone());
        t.see(&trade("FLAT", 0, 100, &["@"]));
        t.see(&trade("FLAT", 1, 105, &["@"]));
        t.see(&trade("RUN", 0, 100, &["@"]));
        t.see(&trade("RUN", 2, 111, &["@"]));
        assert_eq!(t.wanted(), vec!["RUN".to_string()]);
        cfg.min_range = 0.0;
        cfg.max_symbols = 2;
        let (mut t, _rx) = tracker(cfg);
        for (i, s) in ["A", "B", "C"].iter().enumerate() {
            t.see(&trade(s, i as i64, 100, &["@"]));
        }
        // The two most recently active.
        assert_eq!(t.wanted(), vec!["B".to_string(), "C".to_string()]);
    }

    #[test]
    fn publishes_only_changes_and_not_faster_than_asked() {
        let mut cfg = band();
        cfg.update_every = Duration::from_secs(3600);
        let (mut t, rx) = tracker(cfg);
        t.see(&trade("AAA", 0, 300, &["@"]));
        t.maybe_publish();
        assert_eq!(*rx.borrow().clone(), vec!["AAA".to_string()]);
        t.see(&trade("BBB", 1, 300, &["@"]));
        t.maybe_publish(); // too soon
        assert_eq!(rx.borrow().len(), 1);
        assert_eq!(t.stats.wanted.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn actions_unsubscribe_first_in_chunks() {
        let current: BTreeSet<String> = ["A", "B"].iter().map(|s| s.to_string()).collect();
        let a = actions(&current, &["B".to_string(), "C".to_string()]);
        assert_eq!(
            a,
            vec![
                serde_json::json!({"action":"unsubscribe","quotes":["A"]}),
                serde_json::json!({"action":"subscribe","quotes":["C"]}),
            ]
        );
        assert!(actions(&current, &["A".to_string(), "B".to_string()]).is_empty());
        let many: Vec<String> = (0..1201).map(|i| format!("S{i:04}")).collect();
        let a = actions(&BTreeSet::new(), &many);
        assert_eq!(a.len(), 3);
        assert_eq!(a[2]["quotes"].as_array().unwrap().len(), 201);
    }

    #[test]
    fn frame_classification() {
        let q = r#"[{"T":"q","S":"A","bp":1,"ap":1.01,"t":"2026-12-09T15:00:00Z"},{"T":"q","S":"B","bp":1,"ap":1.01,"t":"2026-12-09T15:00:00Z"}]"#;
        let mixed = r#"[{"T":"q","S":"A","bp":1,"ap":1.01,"t":"2026-12-09T15:00:00Z"},{"T":"t","S":"A","i":1,"x":"V","p":1,"s":1,"t":"2026-12-09T15:00:00Z"}]"#;
        let trades = r#"[{"T":"t","S":"A","i":1,"x":"V","p":1,"s":1,"t":"2026-12-09T15:00:00Z"}]"#;
        assert!(names_quote(q) && quote_only(q));
        assert!(names_quote(mixed) && !quote_only(mixed));
        assert!(!names_quote(trades) && !quote_only(trades));
        assert!(!quote_only(r#"[{"T":"subscription","quotes":["A"]}]"#));
    }

    /// What the tracker adds to the trade tap's thread per print (the module docs' claim that it
    /// is small). `cargo test --release -p market-providers tracker_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing, run by hand in release"]
    fn tracker_cost() {
        let (mut t, _rx) = tracker(band());
        let syms: Vec<String> = (0..8_000).map(|i| format!("S{i:04}")).collect();
        let trades: Vec<Trade> = (0..2_000_000i64)
            .map(|i| {
                let s = &syms[(i as usize * 7919) % syms.len()];
                // Half in the band, a third odd lots: roughly the measured market.
                let cents = if i % 2 == 0 { 300 } else { 4_000 };
                let c: &[&str] = if i % 3 == 0 { &["@", "I"] } else { &["@"] };
                trade(s, i / 50_000, cents, c)
            })
            .collect();
        let start = Instant::now();
        for (i, tr) in trades.iter().enumerate() {
            t.see(tr);
            if i % 140 == 0 {
                t.maybe_publish();
            }
        }
        let ns = start.elapsed().as_nanos() as f64 / trades.len() as f64;
        eprintln!("tracker: {ns:.0} ns a print, {} wanted", t.wanted().len());
    }

    /// What the quote thread spends parsing a frame of quotes (the `DEFAULT_QUEUE_BYTES` note).
    /// `cargo test --release -p market-providers quote_parse_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing, run by hand in release"]
    fn quote_parse_cost() {
        let one = r#"{"T":"q","S":"SOFI","bx":"Q","bp":24.98,"bs":300,"ax":"V","ap":24.99,"as":1200,"c":["R"],"z":"C","t":"2026-12-09T20:59:00.123456789Z"}"#;
        let frame = format!("[{}]", vec![one; 100].join(","));
        let start = Instant::now();
        let mut n = 0;
        for _ in 0..5_000 {
            n += parse_quotes(&frame, Source::AlpacaSip).unwrap().0.len();
        }
        let per = start.elapsed().as_nanos() as f64 / n as f64;
        eprintln!(
            "quote parse: {per:.0} ns a quote, {:.0}k quotes/s",
            1e6 / per
        );
    }

    #[test]
    fn exclusion_rule() {
        assert!(excluded_asset("ABC.WS", None));
        assert!(excluded_asset("ABC.U", None));
        assert!(excluded_asset("ABC.PRA", None));
        assert!(!excluded_asset("ABC", None));
        assert!(excluded_asset("SPY", Some("SPDR S&P 500 ETF Trust")));
        assert!(excluded_asset("XYZW", Some("XYZ Corp Warrants")));
        assert!(excluded_asset(
            "QQQ",
            Some("Invesco QQQ Trust, Series 1 Exchange Traded")
        ));
        assert!(excluded_asset("ABCP", Some("ABC 5.5% Notes")));
        assert!(!excluded_asset(
            "SOFI",
            Some("SoFi Technologies, Inc. Common Stock")
        ));
    }
}
