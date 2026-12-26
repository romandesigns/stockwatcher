//! The stream socket: one long-lived task per [`AlpacaStream`].
//!
//! # Session
//!
//! connect (`{base}/{feed path}`, TLS via rustls + ring + the platform verifier, JSON frames) →
//! `connected` → send `auth` → `authenticated` → send `subscribe` (`trades`, and `statuses` for
//! the same symbols; `*` is the whole market) → `subscription` → stream. Every stage must finish
//! within [`AlpacaStreamConfig::handshake_timeout`] of connecting. Once streaming, the client
//! pings every [`AlpacaStreamConfig::ping_every`]; a connection that delivers no frame at all
//! (not even the pong) for [`AlpacaStreamConfig::silence_timeout`] is presumed dead. A closed
//! market is quiet but still answers pings, so silence alone never means "no data".
//!
//! # Feed by session (owner, 2026-10-18)
//!
//! With [`AlpacaStreamConfig::night_feed`] set, the client streams `night_feed` (Blue Ocean,
//! `boats`) during the overnight session (20:00–04:00 ET before a trading day,
//! `market_events::session`) and `feed` (`sip`) the rest of the time. SIP carries nothing
//! overnight, so a SIP-only stream showed an empty market from Sunday 20:00 although stocks were
//! trading. The session is checked every [`FEED_CHECK`] while streaming; when it calls for the
//! other feed the socket closes and the next connects at once (no backoff: nothing failed). Alpaca
//! allows one stream connection per account on most plans, so the two feeds take turns on one
//! connection rather than running side by side. Prints are labelled with the feed they came from.
//!
//! # Reconnect
//!
//! Any end of a session (network loss, close, read error, an `error` message, a missed stage)
//! closes the socket and reconnects after an exponential backoff with equal jitter: the wait is
//! uniform in `[d/2, d]`, `d` doubling from [`Backoff::initial`] to [`Backoff::max`]. `d` resets
//! only after a session that reached `subscription` and stayed up [`Backoff::stable_after`], so
//! a server that accepts and immediately drops us still backs off. Errors that a retry cannot fix
//! soon (402 auth failed, 405 symbol limit, 406 connection limit, 409 insufficient subscription,
//! 410 invalid action) wait the full `max`: Alpaca allows one stream connection per account on
//! most plans, and hammering a 406 would only keep the other holder's slot contested. Each
//! reconnect re-authenticates and re-subscribes from the configuration. **Events published while
//! disconnected are lost**: Alpaca does not replay, and this client does not backfill.
//!
//! # Reader and parser (2026-11-27)
//!
//! The socket is read on a thread of its own (`alpaca-reader`, its own single-threaded tokio
//! runtime) that does nothing but the session: the handshake, pings, and reading frames, each
//! pushed as raw text with its read time into a bounded queue. Parsing, stamping and delivery to
//! the consumer happen in a separate task on the caller's runtime. The read loop used to parse
//! and deliver inline, and to wait for the consumer, so anything that slowed those (a busy
//! runtime, the 2 s grace below, a closing rush's JSON) stopped the socket being read: on
//! 2026-11-25 between 15:51 and 16:00 ET Alpaca dropped the SIP stream eight times with
//! `407 slow client`. Now nothing downstream can slow the read.
//!
//! The reader still has to recognize the few frames that steer the session (`success`,
//! `subscription`, `error`): a frame naming one of them is parsed on the reader too (they are
//! rare and small), and handed on like any other so the parser delivers whatever events it holds.
//!
//! The queue is bounded twice, by frames ([`AlpacaStreamConfig::reader_queue`]) and by bytes
//! ([`AlpacaStreamConfig::reader_queue_bytes`]); the defaults hold the whole closing rush of
//! 2026-12-01 (see [`READER_QUEUE_BYTES`] for the numbers). When it is full the reader **keeps
//! reading and drops the frame**, counted in [`StreamStats::queue_dropped_frames`] and, as the
//! events it carried, in [`StreamStats::dropped`]; it never blocks on the queue. Both edges are
//! logged at WARN and put on the link. The depth is in [`StreamStats`] and in a once-a-minute
//! log line whenever the queue held more than a trickle.
//!
//! # Recording tap (2026-12-01, B2)
//!
//! With a recorder ([`LiveFeed::record_into`], which [`crate::LiveProvider`] offers whenever it
//! records), the reader also hands every frame (the same shared text, no copy) to a queue of
//! its own, drained by a dedicated thread (`alpaca-record`) that parses it, stamps it exactly as
//! the consumer's path does (read time, raised to the running maximum: `crate::live`) and appends
//! it to the recorder. Before, the recorder sat behind the consumer's queues, so whatever the
//! reader's queue dropped at a closing rush was missing from the archive too: on 2026-12-01
//! 1,908,876 events between 15:59:04 and 16:00:06 ET, the closing cross included. Parsing is
//! ~20x cheaper than the market's ingest, so the tap keeps up with the socket where the ingest
//! cannot, and a gap in the live market no longer means a gap in the recording.
//!
//! Order is kept for the recorder's barrier: the parser delivers no frame before the tap has
//! recorded it (waiting at most [`TAP_WAIT`], counted when it gives up), so every event the
//! market has applied is in the recorder's queue first, as when the recorder sat in front of the
//! consumer. The tap has its own bound ([`AlpacaStreamConfig::record_queue_bytes`]); a full tap
//! drops from the recording only (counted in [`StreamStats::record_dropped`], which then becomes
//! the feed's drop counter for the coverage records, since only those events are missing from
//! the recording).
//!
//! # Status lane (halts first)
//!
//! A trading-status frame (`{"T":"s",...}`: a halt or a resumption) is also parsed **on the
//! reader**, the moment it is read, and its statuses are copied onto the status lane
//! ([`LiveFeed::status_lane`], taken once before connecting) besides going through the queue as
//! usual. Everything behind the reader (the queue, the parser, the two event channels, the
//! market's ingest) is ordered and can be tens of seconds behind at the open: on 2026-11-27
//! DCX's 09:41:37 halt reached the alerts task at 09:42:12, behind ~20 s of the open's prints,
//! and every Runners decision of that stretch was as late. A halt is news only while it is new,
//! so the lane skips that backlog. It is a copy, never a replacement: the ordered copy still
//! reaches the market (board, charts, the recorder) in its place, and the consumer of the lane
//! (the server's halt notices) must treat the second sighting as a duplicate. Statuses are a
//! few hundred frames a day, so parsing them twice costs nothing; data frames are only searched
//! for the type tag. The lane is bounded and never waited on: a full lane drops the copy (the
//! ordered one still comes).
//!
//! # Backpressure (the consumer lags)
//!
//! Events go into a bounded channel ([`AlpacaStreamConfig::channel`], `LiveOptions.channel` in
//! production). The parser never blocks on it for longer than
//! [`AlpacaStreamConfig::lag_grace`]: while it waits the reader's queue fills, and past the
//! queue the frames are lost. When the grace runs out the parser **sheds**: it drops events
//! (counted in [`StreamStats::dropped`]) without waiting until the channel accepts one again,
//! then reports how many were lost. Both edges are logged and published on the link (state stays
//! `Up`, the detail names the gap), so a chart built during the gap is known to be incomplete
//! rather than silently wrong. Dropping beats disconnecting: a reconnect loses the same events
//! plus the handshake time, and risks the 406 race.
//!
//! # Quote recording (2026-12-10, off by default)
//!
//! With [`AlpacaStreamConfig::quotes`] and a quote recorder ([`LiveFeed::record_quotes_into`]),
//! the stream also subscribes to quotes for the in-band symbols the trade tap sees trading, and
//! records them through a thread and recorder of their own. The reader sends a frame naming a
//! quote to that thread; a frame of quotes only goes nowhere else, so neither the parser, the
//! trade recording nor the market's ingest ever handles one. Everything is in [`super::quotes`].
//!
//! # Credentials
//!
//! Only the auth message carries them. They are never logged, never part of a URL or an error
//! string, and [`AlpacaCredentials`]' `Debug` redacts them.

use super::protocol::{Inbound, StreamFeed, Subscription, parse_frame};
use super::quotes::{BandTracker, QuoteFrame, QuoteLink, QuoteRecording, QuoteStats};
use crate::ProviderError;
use crate::import::alpaca::AlpacaCredentials;
use crate::live::LiveFeed;
use crate::recorder::Recorder;
use futures_util::{SinkExt, StreamExt};
use market_events::session::{SessionKind, classify};
use market_events::{MarketEvent, UnixNanos};
use market_replay::{Link, LinkState};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

/// What to subscribe to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveSymbols {
    /// `*`: every symbol on the feed.
    All,
    List(Vec<String>),
}

impl LiveSymbols {
    /// `*` or a comma list (`SMPL, abc` → `["SMPL", "ABC"]`). A list containing `*` is `All`.
    pub fn parse(s: &str) -> Result<LiveSymbols, String> {
        let mut out: Vec<String> = Vec::new();
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if part == "*" {
                return Ok(LiveSymbols::All);
            }
            let sym = part.to_ascii_uppercase();
            // Alpaca symbols: letters, digits and the class separators (BRK.B, BRK/B).
            if !sym
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '-'))
            {
                return Err(format!("not a symbol: {part:?}"));
            }
            if !out.contains(&sym) {
                out.push(sym);
            }
        }
        if out.is_empty() {
            return Err("no symbols (use * for the whole market)".into());
        }
        Ok(LiveSymbols::List(out))
    }

    fn wire(&self) -> Vec<String> {
        match self {
            LiveSymbols::All => vec!["*".into()],
            LiveSymbols::List(l) => l.clone(),
        }
    }
}

/// How an event's `receive_ts` is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiveTime {
    /// Wall time when the frame was read (production).
    Wall,
    /// `receive_ts = event_ts`, as if delivery were instant: the engine clock then follows the
    /// prints, not the machine, so a test's output does not depend on when it runs (parity).
    EventTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    pub initial: Duration,
    pub max: Duration,
    pub stable_after: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            initial: Duration::from_secs(1),
            max: Duration::from_secs(60),
            stable_after: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AlpacaStreamConfig {
    /// e.g. `wss://stream.data.alpaca.markets`, or provider-sim's `ws://127.0.0.1:8791`.
    pub base: String,
    /// The feed outside the overnight session (and always, without `night_feed`).
    pub feed: StreamFeed,
    /// The feed during the overnight session (see the module docs), e.g. `boats`. `None` streams
    /// `feed` around the clock.
    pub night_feed: Option<StreamFeed>,
    pub symbols: LiveSymbols,
    /// Also subscribe to trading statuses (halts) for the same symbols.
    pub statuses: bool,
    pub credentials: AlpacaCredentials,
    pub backoff: Backoff,
    pub handshake_timeout: Duration,
    pub ping_every: Duration,
    pub silence_timeout: Duration,
    pub lag_grace: Duration,
    pub channel: usize,
    /// Frames the reader's queue holds before it drops (module docs, "Reader and parser").
    pub reader_queue: usize,
    /// Bytes of frame text the reader's queue holds before it drops.
    pub reader_queue_bytes: usize,
    /// Bytes of frame text the recording tap's queue holds before it drops (module docs,
    /// "Recording tap"). Only used once [`LiveFeed::record_into`] gave the stream a recorder.
    pub record_queue_bytes: usize,
    pub receive_time: ReceiveTime,
    /// Record quotes for the in-band symbols (module docs, "Quote recording"). `None` (the
    /// default, `LIVE_QUOTES=0`): no quote is ever subscribed. Needs the trade tap
    /// ([`LiveFeed::record_into`]) and a quote recorder ([`LiveFeed::record_quotes_into`]).
    pub quotes: Option<QuoteRecording>,
}

/// [`AlpacaStreamConfig::reader_queue`]'s default: 2^19 frames, ten seconds of single-message
/// frames at 50,000 a second (the open peaks near 45,000 events a second; Alpaca batches several
/// messages per frame, so in practice far more). Slots are allocated as the queue fills: an idle
/// queue costs nothing.
pub const READER_QUEUE: usize = 1 << 19;

/// [`AlpacaStreamConfig::reader_queue_bytes`]'s default: 512 MiB (was 128 MiB), held only while
/// the parser is behind. `ALPACA_READER_QUEUE_MB` overrides it (`crate::config`).
///
/// Sized on the close of 2026-12-01 (B2). The market's ingest applies ~22-25k events/s at best on
/// the VPS (one core, ~33-45 us an event), while the last minute before 16:00 ET brought ~50-80k
/// events/s for about a minute. Frames were ~10.5 KB carrying ~142 events each (~74 bytes an
/// event), so 128 MiB held only ~1.8M events: the queue filled at 15:59:04 and dropped 13,398
/// frames, 1,908,876 events, until 16:00:06, the closing cross included. The archive's coverage
/// file has the same gap. Holding that deficit too takes ~270 MB; 11-27's half-day close
/// (3,976,320 dropped) ~420 MB. 512 MiB holds both. The price is latency, not memory (the VPS
/// had ~11 GB available that day): a full queue is ~7M events, ~4-5 minutes of ingest, and the
/// charts and alerts run as far behind as the queue is deep. On 12-01 that would have peaked at
/// ~270 MB, ~2.5 minutes behind just after 16:00, and drained by ~16:05 ET (estimated from the
/// day's rates; with 128 MiB it was ~70 s behind, plus the hole).
pub const READER_QUEUE_BYTES: usize = 512 << 20;

/// [`AlpacaStreamConfig::record_queue_bytes`]'s default: 256 MiB. The tap only parses and
/// stamps (~1-2 us an event, against the ingest's ~40 us), so it is normally a frame or two
/// behind the socket; the bound is there for a stalled disk behind the recorder.
pub const RECORD_QUEUE_BYTES: usize = 256 << 20;

impl AlpacaStreamConfig {
    pub const DEFAULT_BASE: &'static str = "wss://stream.data.alpaca.markets";

    pub fn new(
        base: impl Into<String>,
        feed: StreamFeed,
        symbols: LiveSymbols,
        credentials: AlpacaCredentials,
    ) -> Self {
        AlpacaStreamConfig {
            base: base.into(),
            feed,
            night_feed: None,
            symbols,
            statuses: true,
            credentials,
            backoff: Backoff::default(),
            handshake_timeout: Duration::from_secs(15),
            ping_every: Duration::from_secs(20),
            silence_timeout: Duration::from_secs(60),
            lag_grace: Duration::from_secs(2),
            channel: 8192,
            reader_queue: READER_QUEUE,
            reader_queue_bytes: READER_QUEUE_BYTES,
            record_queue_bytes: RECORD_QUEUE_BYTES,
            receive_time: ReceiveTime::Wall,
            quotes: None,
        }
    }

    pub fn url(&self) -> String {
        self.url_for(self.feed)
    }

    pub fn url_for(&self, feed: StreamFeed) -> String {
        format!("{}/{}", self.base.trim_end_matches('/'), feed.path())
    }

    /// The feed to stream at `now`: `night_feed` inside an overnight session, else `feed`.
    pub fn feed_at(&self, now: UnixNanos) -> StreamFeed {
        match self.night_feed {
            Some(night) if classify(now).is_some_and(|s| s.kind == SessionKind::Overnight) => night,
            _ => self.feed,
        }
    }
}

/// How often a streaming session checks whether the session calls for the other feed.
pub const FEED_CHECK: Duration = Duration::from_secs(15);

/// Counters since the feed started (all sessions). Cheap to read from another task.
#[derive(Debug, Default)]
pub struct StreamStats {
    pub connects: AtomicU64,
    /// Sessions that reached `subscription`.
    pub subscribed: AtomicU64,
    pub frames: AtomicU64,
    pub events: AtomicU64,
    /// Events dropped: the consumer lagged past its grace, or the reader's queue was full (the
    /// events its dropped frames carried). See the module docs.
    pub dropped: AtomicU64,
    pub malformed: AtomicU64,
    pub ignored: AtomicU64,
    /// `error` messages received.
    pub errors: AtomicU64,
    /// Frames in the reader's queue now, and their bytes.
    pub queue_frames: AtomicU64,
    pub queue_bytes: AtomicU64,
    /// Frames the reader queued whose events the parser has not all delivered yet: the queue,
    /// and the frame in the parser's hands (`queue_frames` lets go of that one when it is taken).
    /// What [`LiveFeed::backlog`] reads.
    pub undelivered: AtomicU64,
    /// The most bytes the queue has held.
    pub queue_peak_bytes: AtomicU64,
    /// Frames the reader dropped because its queue was full.
    pub queue_dropped_frames: AtomicU64,
    /// The recording tap (module docs, "Recording tap"): bytes in its queue now, the most it has
    /// held, frames and events it dropped (missing from the recording), events it recorded, and
    /// the read sequence of the last frame it has handed to the recorder.
    pub record_queue_bytes: AtomicU64,
    pub record_peak_bytes: AtomicU64,
    pub record_dropped_frames: AtomicU64,
    pub record_dropped: AtomicU64,
    pub recorded: AtomicU64,
    pub recorded_through: AtomicU64,
    /// Frames the parser delivered without waiting for the tap to record them first (the tap
    /// was more than [`TAP_WAIT`] behind, or had dropped the frame).
    pub record_wait_timeouts: AtomicU64,
    /// Woken whenever `recorded_through` moves.
    recorded_moved: tokio::sync::Notify,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub connects: u64,
    pub subscribed: u64,
    pub frames: u64,
    pub events: u64,
    pub dropped: u64,
    pub malformed: u64,
    pub ignored: u64,
    pub errors: u64,
    pub queue_frames: u64,
    pub queue_bytes: u64,
    pub queue_peak_bytes: u64,
    pub queue_dropped_frames: u64,
    pub record_queue_bytes: u64,
    pub record_peak_bytes: u64,
    pub record_dropped_frames: u64,
    pub record_dropped: u64,
    pub recorded: u64,
    pub record_wait_timeouts: u64,
}

impl StreamStats {
    pub fn snapshot(&self) -> StatsSnapshot {
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        StatsSnapshot {
            connects: g(&self.connects),
            subscribed: g(&self.subscribed),
            frames: g(&self.frames),
            events: g(&self.events),
            dropped: g(&self.dropped),
            malformed: g(&self.malformed),
            ignored: g(&self.ignored),
            errors: g(&self.errors),
            queue_frames: g(&self.queue_frames),
            queue_bytes: g(&self.queue_bytes),
            queue_peak_bytes: g(&self.queue_peak_bytes),
            queue_dropped_frames: g(&self.queue_dropped_frames),
            record_queue_bytes: g(&self.record_queue_bytes),
            record_peak_bytes: g(&self.record_peak_bytes),
            record_dropped_frames: g(&self.record_dropped_frames),
            record_dropped: g(&self.record_dropped),
            recorded: g(&self.recorded),
            record_wait_timeouts: g(&self.record_wait_timeouts),
        }
    }
}

fn bump(a: &AtomicU64) -> u64 {
    a.fetch_add(1, Ordering::Relaxed) + 1
}

/// Room on the status lane (module docs, "Status lane"): far more than the statuses of any
/// second, so only a consumer that stopped reading it loses copies.
pub const STATUS_LANE: usize = 4096;

/// The Alpaca stream as a [`LiveFeed`].
pub struct AlpacaStream {
    cfg: AlpacaStreamConfig,
    link: Arc<watch::Sender<Link>>,
    stats: Arc<StreamStats>,
    /// The status lane's sending end, once [`LiveFeed::status_lane`] was taken.
    lane: Option<mpsc::Sender<MarketEvent>>,
    /// The recorder, once [`LiveFeed::record_into`] gave it (module docs, "Recording tap").
    record: Option<Recorder>,
    /// The quote recorder, once [`LiveFeed::record_quotes_into`] gave it.
    quote_record: Option<Recorder>,
    quote_stats: Arc<QuoteStats>,
}

impl AlpacaStream {
    pub fn new(cfg: AlpacaStreamConfig) -> Self {
        let link = Arc::new(watch::Sender::new(Link {
            state: LinkState::Connecting,
            detail: Some(format!(
                "connecting to {}",
                cfg.url_for(cfg.feed_at(wall_now()))
            )),
        }));
        AlpacaStream {
            cfg,
            link,
            stats: Arc::default(),
            lane: None,
            record: None,
            quote_record: None,
            quote_stats: Arc::default(),
        }
    }

    pub fn stats(&self) -> Arc<StreamStats> {
        self.stats.clone()
    }

    /// The quote recording's counters (zero while it is off).
    pub fn quote_stats(&self) -> Arc<QuoteStats> {
        self.quote_stats.clone()
    }
}

impl LiveFeed for AlpacaStream {
    fn label(&self) -> String {
        match (self.cfg.feed, self.cfg.night_feed) {
            (StreamFeed::Test, _) => "alpaca test stream (fake data, not market evidence)".into(),
            (f, Some(n)) => format!("alpaca {} stream ({} overnight)", f.as_str(), n.as_str()),
            (f, None) => format!("alpaca {} stream", f.as_str()),
        }
    }

    /// Empty for `*`: the whole market is not a list, and the symbols the server knows then come
    /// from the prints themselves.
    fn symbols(&self) -> Vec<String> {
        match &self.cfg.symbols {
            LiveSymbols::All => Vec::new(),
            LiveSymbols::List(l) => l.clone(),
        }
    }

    fn link(&mut self) -> Option<watch::Receiver<Link>> {
        Some(self.link.subscribe())
    }

    /// What the recording misses: with the tap, only what the tap itself dropped (a frame the
    /// consumer lost is still recorded); without it, every event the stream dropped.
    fn drop_counter(&self) -> Option<crate::recorder::DropCounter> {
        let stats = self.stats.clone();
        if self.record.is_some() {
            Some(Arc::new(move || {
                stats.record_dropped.load(Ordering::Relaxed)
            }))
        } else {
            Some(Arc::new(move || stats.dropped.load(Ordering::Relaxed)))
        }
    }

    /// Acquire pairs with the parser's Release: once this reads "nothing undelivered", every
    /// event of those frames is already in the channel [`LiveFeed::connect`] returned.
    fn backlog(&self) -> Option<crate::live::Backlog> {
        let stats = self.stats.clone();
        Some(Arc::new(move || {
            stats.undelivered.load(Ordering::Acquire) > 0
        }))
    }

    fn record_into(&mut self, rec: &Recorder) -> bool {
        self.record = Some(rec.clone());
        true
    }

    /// Takes the quote recorder only when quotes are configured; without it no quote is ever
    /// subscribed.
    fn record_quotes_into(&mut self, rec: &Recorder) -> bool {
        if self.cfg.quotes.is_none() {
            return false;
        }
        self.quote_record = Some(rec.clone());
        true
    }

    fn quote_drop_counter(&self) -> Option<crate::recorder::DropCounter> {
        let stats = self.quote_stats.clone();
        self.quote_record
            .as_ref()
            .map(|_| Arc::new(move || stats.dropped.load(Ordering::Relaxed)) as _)
    }

    fn status_lane(&mut self) -> Option<mpsc::Receiver<MarketEvent>> {
        let (tx, rx) = mpsc::channel(STATUS_LANE);
        self.lane = Some(tx);
        Some(rx)
    }

    fn connect(self: Box<Self>) -> Result<mpsc::Receiver<MarketEvent>, ProviderError> {
        let rt = tokio::runtime::Handle::try_current()
            .map_err(|_| ProviderError::Failed("the live stream needs a tokio runtime".into()))?;
        let connector = tls_connector().map_err(ProviderError::Failed)?;
        let (tx, rx) = mpsc::channel(self.cfg.channel.max(16));
        let (frames_tx, frames_rx) = mpsc::channel(self.cfg.reader_queue.max(16));
        let AlpacaStream {
            cfg,
            link,
            stats,
            lane,
            record,
            quote_record,
            quote_stats,
        } = *self;
        let cfg = Arc::new(cfg);
        // Quotes need the trade tap (whose trades decide the set) and their own recorder.
        let mut tracker = None;
        let quotes = match (&cfg.quotes, &record, quote_record) {
            (Some(q), Some(_), Some(qrec)) => {
                let (tr, wanted) = BandTracker::new(q.clone(), quote_stats.clone());
                tracker = Some(tr);
                let (tx, rx) =
                    std::sync::mpsc::sync_channel::<QuoteFrame>(cfg.reader_queue.max(16));
                let (event_time, st) = (
                    cfg.receive_time == ReceiveTime::EventTime,
                    quote_stats.clone(),
                );
                std::thread::Builder::new()
                    .name("alpaca-quotes".into())
                    .spawn(move || super::quotes::quote_thread(rx, qrec, event_time, st))
                    .map_err(|e| {
                        ProviderError::Failed(format!(
                            "the live stream's quote thread did not start: {e}"
                        ))
                    })?;
                tracing::info!(
                    band_lo = q.band_lo.to_f64(),
                    band_hi = q.band_hi.to_f64(),
                    idle_s = q.idle.as_secs(),
                    min_range = q.min_range,
                    max_symbols = q.max_symbols,
                    excluded = q.excluded.len(),
                    "alpaca quotes: recording quotes for in-band symbols"
                );
                Some(QuoteLink {
                    tap: tx,
                    wanted,
                    stats: quote_stats,
                    queue_bytes: q.queue_bytes,
                })
            }
            (Some(_), _, _) => {
                tracing::warn!(
                    "alpaca quotes: configured but the stream is not recorded; no quotes are subscribed"
                );
                None
            }
            _ => None,
        };
        // The tap's thread before the reader's: frames must have somewhere to go from the first.
        let tap = match record {
            None => None,
            Some(rec) => {
                let (tx, rx) = std::sync::mpsc::sync_channel(cfg.reader_queue.max(16));
                let (mode, st) = (cfg.receive_time, stats.clone());
                std::thread::Builder::new()
                    .name("alpaca-record".into())
                    .spawn(move || record_tap(rx, rec, mode, st, tracker))
                    .map_err(|e| {
                        ProviderError::Failed(format!(
                            "the live stream's recording thread did not start: {e}"
                        ))
                    })?;
                Some(tx)
            }
        };
        let tapped = tap.is_some();
        // The reader first: if its thread cannot start there is nothing for the parser to do.
        let reader =
            {
                let (cfg, link, stats) = (cfg.clone(), link.clone(), stats.clone());
                std::thread::Builder::new()
                .name("alpaca-reader".into())
                .spawn(move || {
                    let rt = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt,
                        Err(e) => {
                            tracing::error!(error = %e, "alpaca stream: no runtime for the reader");
                            return;
                        }
                    };
                    rt.block_on(run(cfg, connector, frames_tx, link, stats, lane, tap, quotes));
                })
            };
        if let Err(e) = reader {
            return Err(ProviderError::Failed(format!(
                "the live stream's reader thread did not start: {e}"
            )));
        }
        rt.spawn(parse(cfg, frames_rx, tx, link, stats, tapped));
        Ok(rx)
    }
}

/// One frame as the reader read it, for the parser.
struct Frame {
    /// Read order across sessions (`StreamStats::frames` after this frame was counted).
    seq: u64,
    text: tungstenite::Utf8Bytes,
    /// Wall time when it was read: every event in it is stamped with this, however late it is
    /// parsed.
    at: UnixNanos,
    source: market_events::Source,
    /// The reader parsed it already (a `success`, `subscription` or `error` frame) and acted on
    /// its control messages; the parser takes only its events.
    control: bool,
}

/// What the reader needs to know about a frame before routing it, from **one** pass over its
/// `"T"` tags ([`scan`]). Every Alpaca message is `{"T":"<type>",...}` with exactly one such tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scan {
    /// Messages in the frame (tags found).
    pub messages: usize,
    /// A `success`, `subscription` or `error`: a message that steers the session, parsed on the
    /// reader. These three types are never part of a trade, status or correction, so a data frame
    /// is never parsed twice.
    pub control: bool,
    /// A trading status (`s`), for the status lane (module docs, "Status lane").
    pub status: bool,
    /// Quotes (`q`), for the quote recording (`super::quotes`).
    pub quotes: usize,
}

impl Scan {
    /// Nothing but quotes: the frame goes to the quote thread only.
    pub fn quote_only(&self) -> bool {
        self.quotes > 0 && self.quotes == self.messages
    }
}

/// Whether a frame may carry a message that steers the session, the way main read it before
/// the quote recording: used while quotes are off, so a server without `LIVE_QUOTES` does on its
/// reader exactly what it did before (see [`scan`] for why it is not used with quotes on).
fn names_control(text: &str) -> bool {
    text.contains("\"success\"") || text.contains("\"subscription\"") || text.contains("\"error\"")
}

/// Whether a frame may carry a trading status (module docs, "Status lane"), as main read it.
/// Alpaca writes compact JSON; the spaced spelling is accepted too so a formatting change cannot
/// silently close the lane.
fn names_status(text: &str) -> bool {
    text.contains("\"T\":\"s\"") || text.contains("\"T\": \"s\"")
}

/// One pass over a frame's text (review fix, 2026-12-10). Before, the reader searched each
/// frame up to five times (`"success"`, `"subscription"`, `"error"`, the status tag, the quote
/// tag, and twice more to tell a quote-only frame), on the thread whose only job is to keep up
/// with the socket. Now one substring search finds each `"T"` key and reads its value.
///
/// A `"T"` that is not a key (a condition code `["T"]`, an exchange `"x":"T"`, a status code
/// `"sc":"T"`) is followed by `]`, `,` or `}` rather than `:`, so it is skipped. Whitespace around
/// the colon is accepted, so a formatting change at Alpaca cannot silently close the status lane
/// or hide a control message.
///
/// Measured (`reader_frame_cost`, release, a 142-message ~17 KB frame): ~3.1 us against ~7.1 us
/// for the five searches it replaces, but ~1.6 us for main's two (control and status, which find
/// nothing in most frames and stop early per pattern). So it runs only while quotes are on; with
/// them off the reader keeps main's two searches, unchanged.
pub(crate) fn scan(text: &str) -> Scan {
    let b = text.as_bytes();
    let skip_ws = |mut j: usize| {
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        j
    };
    let mut s = Scan::default();
    for (i, _) in text.match_indices("\"T\"") {
        let j = skip_ws(i + 3);
        if b.get(j) != Some(&b':') {
            continue;
        }
        let j = skip_ws(j + 1);
        if b.get(j) != Some(&b'"') {
            continue;
        }
        let start = j + 1;
        let Some(len) = b[start..].iter().position(|&c| c == b'"') else {
            continue;
        };
        s.messages += 1;
        match &b[start..start + len] {
            b"q" => s.quotes += 1,
            b"s" => s.status = true,
            b"success" | b"subscription" | b"error" => s.control = true,
            _ => {}
        }
    }
    s
}

/// Copies a frame's statuses onto the status lane, stamped with the frame's read time as the
/// parser would stamp them. Never waits: a full or closed lane drops the copy.
fn copy_statuses(
    lane: &mpsc::Sender<MarketEvent>,
    items: &[Inbound],
    mode: ReceiveTime,
    at: UnixNanos,
) {
    for item in items {
        if let Inbound::Event(e @ MarketEvent::Status(_)) = item {
            let mut e = e.clone();
            stamp(&mut e, mode, at);
            if lane.try_send(e).is_err() {
                tracing::debug!(
                    "alpaca stream: status lane full or closed; the ordered copy still comes"
                );
            }
        }
    }
}

/// The parser: frames from the reader's queue to events for the consumer, on the caller's
/// runtime. Waiting for the consumer (up to the grace) happens here, never on the reader.
async fn parse(
    cfg: Arc<AlpacaStreamConfig>,
    mut frames: mpsc::Receiver<Frame>,
    tx: mpsc::Sender<MarketEvent>,
    link: Arc<watch::Sender<Link>>,
    stats: Arc<StreamStats>,
    tapped: bool,
) {
    let mut shed = Shed::default();
    loop {
        let f = tokio::select! {
            biased;
            _ = tx.closed() => return,
            f = frames.recv() => match f {
                Some(f) => f,
                // The reader stopped for good.
                None => return,
            },
        };
        stats.queue_frames.fetch_sub(1, Ordering::Relaxed);
        stats
            .queue_bytes
            .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
        // Nothing reaches the consumer before the recorder has it, so a barrier the server
        // asks the recorder for covers every event the market has applied (`crate::recorder`).
        if tapped {
            wait_recorded(&stats, f.seq).await;
        }
        let items = match parse_frame(f.text.as_str(), f.source) {
            Ok(items) => items,
            Err(e) => {
                let n = bump(&stats.malformed);
                if n <= 10 || n.is_multiple_of(1000) {
                    tracing::warn!(error = %e, malformed = n, "alpaca stream: unreadable frame");
                }
                stats.undelivered.fetch_sub(1, Ordering::Release);
                continue;
            }
        };
        for item in items {
            match item {
                Inbound::Event(mut e) => {
                    stamp(&mut e, cfg.receive_time, f.at);
                    bump(&stats.events);
                    if deliver(&tx, e, &cfg, &mut shed, &stats, &link)
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                // Counted (and acted on) by the reader.
                _ if f.control => {}
                Inbound::Malformed(m) => {
                    let n = bump(&stats.malformed);
                    if n <= 10 || n.is_multiple_of(1000) {
                        tracing::warn!(error = %m, malformed = n, "alpaca stream: message skipped");
                    }
                }
                Inbound::Error { code, msg } => {
                    // Only if a control message ever came spelled so the reader missed it.
                    bump(&stats.errors);
                    tracing::warn!(code, msg = %msg, "alpaca stream: error message the reader did not act on");
                }
                _ => {
                    bump(&stats.ignored);
                }
            }
        }
        // Only now, with its last event in the channel (`LiveFeed::backlog`).
        stats.undelivered.fetch_sub(1, Ordering::Release);
    }
}

/// One frame for the recording tap: the same shared text the parser gets.
struct TapFrame {
    seq: u64,
    text: tungstenite::Utf8Bytes,
    at: UnixNanos,
    source: market_events::Source,
}

type TapSender = std::sync::mpsc::SyncSender<TapFrame>;

/// The longest the parser waits for the tap to record a frame before delivering it anyway
/// (counted in [`StreamStats::record_wait_timeouts`]): only a tap that dropped the frame, or a
/// recorder thread starved for this long, gets here.
pub const TAP_WAIT: Duration = Duration::from_millis(100);

/// Hands one frame to the tap without ever waiting; full (by frames or bytes) drops it from the
/// recording, counted. The consumer's copy is unaffected.
fn offer_to_tap(
    tap: &TapSender,
    seq: u64,
    text: &tungstenite::Utf8Bytes,
    at: UnixNanos,
    source: market_events::Source,
    cfg: &AlpacaStreamConfig,
    stats: &StreamStats,
) {
    let len = text.len() as u64;
    let lost = |stats: &StreamStats| {
        let events = text.as_str().matches("\"T\":").count() as u64;
        if bump(&stats.record_dropped_frames) == 1 {
            tracing::warn!(
                record_queue_bytes = stats.record_queue_bytes.load(Ordering::Relaxed),
                "alpaca stream: recording tap full; frames are missing from the recording"
            );
        }
        stats.record_dropped.fetch_add(events, Ordering::Relaxed);
    };
    if stats.record_queue_bytes.load(Ordering::Relaxed) + len > cfg.record_queue_bytes as u64 {
        lost(stats);
        return;
    }
    let now = stats.record_queue_bytes.fetch_add(len, Ordering::Relaxed) + len;
    let f = TapFrame {
        seq,
        text: text.clone(),
        at,
        source,
    };
    match tap.try_send(f) {
        Ok(()) => {
            stats.record_peak_bytes.fetch_max(now, Ordering::Relaxed);
        }
        Err(_) => {
            stats.record_queue_bytes.fetch_sub(len, Ordering::Relaxed);
            lost(stats);
        }
    }
}

/// The recording tap's thread: every frame the reader read, parsed, stamped exactly as the
/// consumer's path stamps it (the frame's read time, raised to the running maximum:
/// `crate::live`), and appended to the recorder, in read order. Ends when the reader is gone.
fn record_tap(
    rx: std::sync::mpsc::Receiver<TapFrame>,
    rec: Recorder,
    mode: ReceiveTime,
    stats: Arc<StreamStats>,
    mut tracker: Option<BandTracker>,
) {
    let mut last = i64::MIN;
    loop {
        // With the quote set to keep, never sleep past its next publish: a change must reach
        // the subscription even while no frame arrives (a quiet pre-market).
        let f = match tracker.as_mut() {
            None => match rx.recv() {
                Ok(f) => f,
                Err(_) => return,
            },
            Some(tr) => match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(f) => f,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    tr.maybe_publish();
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            },
        };
        stats
            .record_queue_bytes
            .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
        // An unreadable frame is the parser's to count; it has nothing to record.
        if let Ok(items) = parse_frame(f.text.as_str(), f.source) {
            let mut n = 0;
            for item in items {
                if let Inbound::Event(mut e) = item {
                    stamp(&mut e, mode, f.at);
                    last = crate::live::stamp_delivery(&mut e, f.at, last);
                    rec.append(&e);
                    n += 1;
                    // The quote set follows these prints (`super::quotes`); after the append,
                    // so the recording never waits on it.
                    if let (Some(tr), MarketEvent::Trade(t)) = (tracker.as_mut(), &e) {
                        tr.see(t);
                    }
                }
            }
            stats.recorded.fetch_add(n, Ordering::Relaxed);
        }
        stats.recorded_through.store(f.seq, Ordering::Release);
        stats.recorded_moved.notify_waiters();
        if let Some(tr) = tracker.as_mut() {
            tr.maybe_publish();
        }
    }
}

/// Waits (at most [`TAP_WAIT`]) until the tap has recorded frame `seq`.
async fn wait_recorded(stats: &StreamStats, seq: u64) {
    if stats.recorded_through.load(Ordering::Acquire) >= seq {
        return;
    }
    let until = Instant::now() + TAP_WAIT;
    loop {
        // Registered before the check, so a store between the two still wakes it.
        let moved = stats.recorded_moved.notified();
        tokio::pin!(moved);
        moved.as_mut().enable();
        if stats.recorded_through.load(Ordering::Acquire) >= seq {
            return;
        }
        if tokio::time::timeout_at(until, moved).await.is_err() {
            bump(&stats.record_wait_timeouts);
            return;
        }
    }
}

/// The reader's queue-full state for one session (module docs, "Reader and parser").
#[derive(Default)]
struct Overflow {
    /// The recording tap has every frame, so a drop here is the live market's gap only.
    recorded: bool,
    active: bool,
    frames: u64,
    events: u64,
}

/// Hands one frame to the parser without ever waiting. `Err` when the parser is gone.
fn enqueue(
    frames: &mpsc::Sender<Frame>,
    f: Frame,
    cfg: &AlpacaStreamConfig,
    over: &mut Overflow,
    stats: &StreamStats,
    link: &watch::Sender<Link>,
) -> Result<(), Gone> {
    let len = f.text.len() as u64;
    let held = stats.queue_bytes.load(Ordering::Relaxed);
    let room = held + len <= cfg.reader_queue_bytes as u64;
    let full = |f: Frame, over: &mut Overflow| {
        // Each Alpaca message has one "T" key: the events the frame carried, without parsing it.
        let events = f.text.as_str().matches("\"T\":").count() as u64;
        bump(&stats.queue_dropped_frames);
        stats.dropped.fetch_add(events, Ordering::Relaxed);
        if !over.active {
            over.active = true;
            tracing::warn!(
                queue_frames = stats.queue_frames.load(Ordering::Relaxed),
                queue_bytes = stats.queue_bytes.load(Ordering::Relaxed),
                "alpaca stream: reader queue full; dropping frames (still reading the socket)"
            );
            link.send_replace(Link {
                state: LinkState::Up,
                detail: Some(if over.recorded {
                    "reader queue full: dropping live frames (data gap; the recording keeps them)"
                        .to_string()
                } else {
                    "reader queue full: dropping live frames (data gap)".to_string()
                }),
            });
        }
        over.frames += 1;
        over.events += events;
    };
    if !room {
        full(f, over);
        return Ok(());
    }
    // Counted before it is visible to the parser, which subtracts it.
    stats.queue_frames.fetch_add(1, Ordering::Relaxed);
    stats.undelivered.fetch_add(1, Ordering::AcqRel);
    let now = stats.queue_bytes.fetch_add(len, Ordering::Relaxed) + len;
    match frames.try_send(f) {
        Ok(()) => {
            stats.queue_peak_bytes.fetch_max(now, Ordering::Relaxed);
            if over.active {
                over.active = false;
                let (n, e) = (
                    std::mem::take(&mut over.frames),
                    std::mem::take(&mut over.events),
                );
                tracing::warn!(
                    dropped_frames = n,
                    dropped_events = e,
                    "alpaca stream: reader queue accepting again; frames were dropped while it was full"
                );
                link.send_replace(Link {
                    state: LinkState::Up,
                    detail: Some(format!(
                        "recovered: {e} events in {n} frames were dropped while the reader's queue \
                         was full; charts over that window are incomplete"
                    )),
                });
            }
            Ok(())
        }
        Err(e) => {
            stats.queue_frames.fetch_sub(1, Ordering::Relaxed);
            stats.undelivered.fetch_sub(1, Ordering::AcqRel);
            stats.queue_bytes.fetch_sub(len, Ordering::Relaxed);
            match e {
                TrySendError::Closed(_) => Err(Gone::Consumer),
                TrySendError::Full(f) => {
                    full(f, over);
                    Ok(())
                }
            }
        }
    }
}

/// rustls with the ring provider (as the importer) and the OS trust store via the platform
/// verifier, so no process-wide default provider has to be installed first.
fn tls_connector() -> Result<Connector, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("tls: {e}"))?
        .with_platform_verifier()
        .map_err(|e| format!("tls verifier: {e}"))?
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(cfg)))
}

fn wall_now() -> UnixNanos {
    UnixNanos::from_utc(chrono::Utc::now()).unwrap_or_default()
}

/// Equal-jitter waits from a small xorshift generator (no crate needed for this).
struct Jitter(u64);

impl Jitter {
    fn seeded() -> Self {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Jitter(t | 1)
    }

    fn unit(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `[d/2, d]`.
    fn wait(&mut self, d: Duration) -> Duration {
        d.mul_f64(0.5 + 0.5 * self.unit())
    }
}

enum SessionEnd {
    /// The consumer dropped its receiver: stop for good.
    ConsumerGone,
    /// The session calls for the other feed: reconnect at once.
    Switch { from: StreamFeed, to: StreamFeed },
    Ended {
        reason: String,
        subscribed: bool,
        /// Wait the full backoff maximum before retrying.
        wait_max: bool,
    },
}

/// The reader: sessions and reconnects, on the `alpaca-reader` thread. `tx` is the parser's
/// queue.
#[allow(clippy::too_many_arguments)]
async fn run(
    cfg: Arc<AlpacaStreamConfig>,
    connector: Connector,
    tx: mpsc::Sender<Frame>,
    link: Arc<watch::Sender<Link>>,
    stats: Arc<StreamStats>,
    lane: Option<mpsc::Sender<MarketEvent>>,
    tap: Option<TapSender>,
    quotes: Option<QuoteLink>,
) {
    let cfg = &*cfg;
    let link = &*link;
    let mut delay = cfg.backoff.initial;
    let mut jitter = Jitter::seeded();
    loop {
        let feed = cfg.feed_at(wall_now());
        let url = cfg.url_for(feed);
        link.send_replace(Link {
            state: LinkState::Connecting,
            detail: Some(format!("connecting to {url}")),
        });
        let began = Instant::now();
        let (reason, subscribed, wait_max) = match session(
            cfg,
            feed,
            &url,
            &connector,
            &tx,
            link,
            &stats,
            lane.as_ref(),
            tap.as_ref(),
            quotes.as_ref(),
        )
        .await
        {
            SessionEnd::ConsumerGone => {
                tracing::info!(
                    feed = feed.as_str(),
                    "alpaca stream stopped (consumer gone)"
                );
                return;
            }
            SessionEnd::Switch { from, to } => {
                tracing::info!(
                    from = from.as_str(),
                    to = to.as_str(),
                    "alpaca stream: session changed, switching feed"
                );
                delay = cfg.backoff.initial;
                continue;
            }
            SessionEnd::Ended {
                reason,
                subscribed,
                wait_max,
            } => (reason, subscribed, wait_max),
        };
        if subscribed && began.elapsed() >= cfg.backoff.stable_after {
            delay = cfg.backoff.initial;
        }
        let wait = jitter.wait(if wait_max { cfg.backoff.max } else { delay });
        delay = (delay * 2).min(cfg.backoff.max);
        tracing::warn!(
            feed = feed.as_str(),
            reason = %reason,
            retry_in_ms = wait.as_millis() as u64,
            "alpaca stream disconnected"
        );
        link.send_replace(Link {
            state: LinkState::Down,
            detail: Some(format!(
                "{reason}; reconnecting in {:.1} s",
                wait.as_secs_f64()
            )),
        });
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = tx.closed() => return,
        }
    }
}

/// Operator-facing meaning of Alpaca's stream error codes ("Streaming Market Data" docs), and
/// whether a quick retry is pointless.
fn explain(code: u16, msg: &str, feed: StreamFeed) -> (String, bool) {
    let (what, wait_max) = match code {
        402 => (
            "auth failed: check ALPACA_API_KEY / ALPACA_API_SECRET".to_string(),
            true,
        ),
        405 => (
            "symbol limit exceeded: subscribe to fewer symbols, or LIVE_SYMBOLS=*".into(),
            true,
        ),
        406 => (
            "connection limit exceeded: another client (a second server, a script) holds this \
             account's stream connection"
                .into(),
            true,
        ),
        409 => (
            format!(
                "insufficient subscription: the account is not entitled to the {} feed",
                feed.as_str()
            ),
            true,
        ),
        410 => ("invalid subscribe action for this feed".into(), true),
        407 => (
            "slow client: Alpaca dropped us for reading too slowly".into(),
            false,
        ),
        404 => ("auth timeout".into(), false),
        _ => (format!("error: {msg}"), false),
    };
    (format!("alpaca {code} {what} (\"{msg}\")"), wait_max)
}

fn describe_connect_error(e: &tungstenite::Error) -> String {
    match e {
        // The body is not shown: it is the provider's, and we only need the status.
        tungstenite::Error::Http(resp) => format!("upgrade refused: HTTP {}", resp.status()),
        other => format!("connect failed: {other}"),
    }
}

fn summarize(list: &[String]) -> String {
    if list.len() <= 5 {
        format!("[{}]", list.join(","))
    } else {
        format!("[{} symbols]", list.len())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connected,
    Authenticated,
    Subscribed,
    Streaming,
}

impl Phase {
    fn awaiting(self) -> &'static str {
        match self {
            Phase::Connected => "\"connected\"",
            Phase::Authenticated => "\"authenticated\"",
            Phase::Subscribed => "\"subscription\"",
            Phase::Streaming => "frame",
        }
    }
}

/// Consumer-lag state for one session (see the module docs).
#[derive(Default)]
struct Shed {
    active: bool,
    dropped: u64,
}

enum Gone {
    Consumer,
}

async fn deliver(
    tx: &mpsc::Sender<MarketEvent>,
    e: MarketEvent,
    cfg: &AlpacaStreamConfig,
    shed: &mut Shed,
    stats: &StreamStats,
    link: &watch::Sender<Link>,
) -> Result<(), Gone> {
    match tx.try_send(e) {
        Ok(()) => {
            if shed.active {
                shed.active = false;
                let n = std::mem::take(&mut shed.dropped);
                tracing::warn!(
                    dropped = n,
                    "alpaca stream: consumer caught up; events were dropped while it lagged"
                );
                link.send_replace(Link {
                    state: LinkState::Up,
                    detail: Some(format!(
                        "recovered: {n} events were dropped while the consumer lagged; charts \
                         over that window are incomplete"
                    )),
                });
            }
            Ok(())
        }
        Err(TrySendError::Closed(_)) => Err(Gone::Consumer),
        Err(TrySendError::Full(e)) => {
            if shed.active {
                shed.dropped += 1;
                bump(&stats.dropped);
                return Ok(());
            }
            match tokio::time::timeout(cfg.lag_grace, tx.send(e)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(_)) => Err(Gone::Consumer),
                Err(_) => {
                    shed.active = true;
                    shed.dropped = 1;
                    bump(&stats.dropped);
                    tracing::warn!(
                        grace_ms = cfg.lag_grace.as_millis() as u64,
                        "alpaca stream: consumer is lagging; dropping events until it catches up"
                    );
                    link.send_replace(Link {
                        state: LinkState::Up,
                        detail: Some(
                            "consumer lagging: dropping live events (data gap)".to_string(),
                        ),
                    });
                    Ok(())
                }
            }
        }
    }
}

fn stamp(e: &mut MarketEvent, mode: ReceiveTime, now: UnixNanos) {
    let at = match mode {
        ReceiveTime::Wall => now,
        ReceiveTime::EventTime => e.event_ts(),
    };
    let r = match e {
        MarketEvent::Trade(t) => &mut t.receive_ts,
        MarketEvent::Quote(q) => &mut q.receive_ts,
        MarketEvent::Correction(c) => &mut c.receive_ts,
        MarketEvent::Cancel(c) => &mut c.receive_ts,
        MarketEvent::Status(s) => &mut s.receive_ts,
    };
    *r = Some(at);
}

/// How often a streaming session may log the reader queue's depth (only when it held more than
/// [`QUEUE_LOG_BYTES`] or dropped since the last line).
const QUEUE_LOG_EVERY: Duration = Duration::from_secs(60);
const QUEUE_LOG_BYTES: u64 = 1 << 20;

#[allow(clippy::too_many_arguments)]
async fn session(
    cfg: &AlpacaStreamConfig,
    feed: StreamFeed,
    url: &str,
    connector: &Connector,
    tx: &mpsc::Sender<Frame>,
    link: &watch::Sender<Link>,
    stats: &StreamStats,
    lane: Option<&mpsc::Sender<MarketEvent>>,
    tap: Option<&TapSender>,
    quotes: Option<&QuoteLink>,
) -> SessionEnd {
    let mut subscribed = false;
    let end = |reason: String, subscribed: bool, wait_max: bool| SessionEnd::Ended {
        reason,
        subscribed,
        wait_max,
    };
    bump(&stats.connects);
    let mut req = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => return end(format!("bad stream URL {url}: {e}"), false, true),
    };
    // Alpaca picks the frame encoding from this header; JSON means text frames.
    req.headers_mut().insert(
        "Content-Type",
        tungstenite::http::HeaderValue::from_static("application/json"),
    );
    let connecting =
        tokio_tungstenite::connect_async_tls_with_config(req, None, true, Some(connector.clone()));
    let ws = match tokio::time::timeout(cfg.handshake_timeout, connecting).await {
        Err(_) => return end("connect timed out".into(), false, false),
        Ok(Err(e)) => return end(describe_connect_error(&e), false, false),
        Ok(Ok((ws, _))) => ws,
    };
    let (mut sink, mut stream) = ws.split();
    let source = feed.source();
    let mut feed_check = tokio::time::interval_at(Instant::now() + FEED_CHECK, FEED_CHECK);
    let deadline = Instant::now() + cfg.handshake_timeout;
    let mut phase = Phase::Connected;
    let mut ping = tokio::time::interval_at(Instant::now() + cfg.ping_every, cfg.ping_every);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_frame = Instant::now();
    let mut over = Overflow {
        recorded: tap.is_some(),
        ..Overflow::default()
    };
    let mut queue_log = tokio::time::interval_at(Instant::now() + QUEUE_LOG_EVERY, QUEUE_LOG_EVERY);
    // The window's deepest queue and the drop count at its start.
    let (mut window_peak, mut window_dropped) =
        (0u64, stats.queue_dropped_frames.load(Ordering::Relaxed));
    let symbols = cfg.symbols.wire();
    // Quotes by day only (the day feed; overnight BOATS is not recorded), and never again once
    // an error disabled them. `quote_subs` is what we last asked for; `quote_asked` whether this
    // session sent any quote action (an error then gets the treatment in the module docs).
    let quotes_on =
        quotes.filter(|q| feed == cfg.feed && !q.stats.disabled.load(Ordering::Relaxed));
    let mut wanted_rx = quotes_on.map(|q| q.wanted.clone());
    let mut quote_subs: std::collections::BTreeSet<String> = Default::default();
    let mut quote_asked = false;

    macro_rules! send_text {
        ($v:expr) => {
            if let Err(e) = sink.send(Message::Text($v.to_string().into())).await {
                return end(format!("send failed: {e}"), subscribed, false);
            }
        };
    }

    loop {
        let silent_until = last_frame + cfg.silence_timeout;
        let msg = tokio::select! {
            biased;
            _ = tx.closed() => {
                let _ = sink.send(Message::Close(None)).await;
                return SessionEnd::ConsumerGone;
            }
            _ = tokio::time::sleep_until(deadline), if phase != Phase::Streaming => {
                let _ = sink.send(Message::Close(None)).await;
                return end(
                    format!("no {} within {:?} of connecting", phase.awaiting(), cfg.handshake_timeout),
                    false,
                    false,
                );
            }
            _ = tokio::time::sleep_until(silent_until), if phase == Phase::Streaming => {
                let _ = sink.send(Message::Close(None)).await;
                return end(
                    format!("no frame (not even a pong) for {:?}; connection presumed dead", cfg.silence_timeout),
                    subscribed,
                    false,
                );
            }
            _ = feed_check.tick(), if cfg.night_feed.is_some() => {
                let to = cfg.feed_at(wall_now());
                if to != feed {
                    let _ = sink.send(Message::Close(None)).await;
                    return SessionEnd::Switch { from: feed, to };
                }
                continue;
            }
            _ = ping.tick(), if phase == Phase::Streaming => {
                if let Err(e) = sink.send(Message::Ping(Default::default())).await {
                    return end(format!("ping failed: {e}"), subscribed, false);
                }
                continue;
            }
            changed = async { wanted_rx.as_mut().expect("guarded").changed().await },
                if wanted_rx.is_some() && phase == Phase::Streaming =>
            {
                if changed.is_err() {
                    // The trade tap is gone; nothing will change the set again.
                    wanted_rx = None;
                    continue;
                }
                let wanted = wanted_rx.as_mut().expect("guarded").borrow_and_update().clone();
                let q = quotes_on.expect("guarded");
                for a in super::quotes::actions(&quote_subs, &wanted) {
                    quote_asked = true;
                    q.stats.actions.fetch_add(1, Ordering::Relaxed);
                    send_text!(a);
                }
                quote_subs = wanted.iter().cloned().collect();
                continue;
            }
            _ = queue_log.tick() => {
                let dropped = stats.queue_dropped_frames.load(Ordering::Relaxed);
                if window_peak >= QUEUE_LOG_BYTES || dropped > window_dropped {
                    tracing::info!(
                        peak_bytes = window_peak,
                        queue_frames = stats.queue_frames.load(Ordering::Relaxed),
                        queue_bytes = stats.queue_bytes.load(Ordering::Relaxed),
                        dropped_frames = dropped - window_dropped,
                        dropped_frames_total = dropped,
                        frames_total = stats.frames.load(Ordering::Relaxed),
                        record_peak_bytes = stats.record_peak_bytes.swap(0, Ordering::Relaxed),
                        record_dropped_total = stats.record_dropped.load(Ordering::Relaxed),
                        "alpaca stream reader queue (the parser fell behind the socket)"
                    );
                }
                window_peak = 0;
                window_dropped = dropped;
                continue;
            }
            m = stream.next() => m,
        };
        last_frame = Instant::now();
        let text = match msg {
            None => return end("connection lost".into(), subscribed, false),
            Some(Err(e)) => return end(format!("read error: {e}"), subscribed, false),
            Some(Ok(Message::Text(t))) => t,
            Some(Ok(Message::Close(f))) => {
                let why = f.map_or(String::new(), |f| format!(" ({} {})", f.code, f.reason));
                return end(
                    format!("server closed the connection{why}"),
                    subscribed,
                    false,
                );
            }
            Some(Ok(Message::Binary(_))) => {
                let _ = sink.send(Message::Close(None)).await;
                return end(
                    "binary frame (MessagePack?) although JSON was requested".into(),
                    subscribed,
                    false,
                );
            }
            // Ping (answered by tungstenite), pong, raw frames: liveness only.
            Some(Ok(_)) => continue,
        };
        let seq = bump(&stats.frames);
        let now = wall_now();
        // One pass over the frame decides where it goes (`scan`); without quotes, main's two
        // searches, unchanged.
        let sc = if quotes.is_some() {
            scan(text.as_str())
        } else {
            Scan {
                control: names_control(text.as_str()),
                status: names_status(text.as_str()),
                ..Scan::default()
            }
        };
        // Only a frame that can steer the session is parsed here; every frame goes on to the
        // parser, which delivers its events.
        let control = phase != Phase::Streaming || sc.control;
        // An unreadable one is left to the parser to count, as it would any.
        let items = if control {
            parse_frame(text.as_str(), source).unwrap_or_default()
        } else {
            Vec::new()
        };
        // Halts skip the queue (module docs, "Status lane"): parsed here only when the frame
        // names a status, and only the statuses are copied.
        if let Some(lane) = lane
            && phase == Phase::Streaming
            && sc.status
        {
            if control {
                copy_statuses(lane, &items, cfg.receive_time, now);
            } else if let Ok(parsed) = parse_frame(text.as_str(), source) {
                copy_statuses(lane, &parsed, cfg.receive_time, now);
            }
        }
        // Quotes go to their own thread, whatever else the frame carries (a quote beside a
        // `subscription` echo is still recorded); a frame of nothing but quotes goes nowhere
        // else (module docs, "Quote recording").
        if let Some(q) = quotes
            && sc.quotes > 0
        {
            super::quotes::offer(q, &text, now, source);
            if sc.quote_only() && !control {
                q.stats.quote_only_frames.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        // The recording first (module docs, "Recording tap"): it shares the text, nothing is
        // copied, and nothing about the consumer's queue can make it lose the frame.
        if let Some(tap) = tap {
            offer_to_tap(tap, seq, &text, now, source, cfg, stats);
        }
        let frame = Frame {
            seq,
            text,
            at: now,
            source,
            // An unreadable one is the parser's to count.
            control: control && !items.is_empty(),
        };
        if enqueue(tx, frame, cfg, &mut over, stats, link).is_err() {
            let _ = sink.send(Message::Close(None)).await;
            return SessionEnd::ConsumerGone;
        }
        window_peak = window_peak.max(stats.queue_bytes.load(Ordering::Relaxed));
        for item in items {
            match item {
                // The parser delivers it from the queued frame.
                Inbound::Event(_) => {}
                Inbound::Connected if phase == Phase::Connected => {
                    phase = Phase::Authenticated;
                    send_text!(json!({
                        "action": "auth",
                        "key": cfg.credentials.key_id,
                        "secret": cfg.credentials.secret,
                    }));
                }
                Inbound::Authenticated if phase == Phase::Authenticated => {
                    phase = Phase::Subscribed;
                    // corrections and cancelErrors come with trades; naming them is an error.
                    let mut sub = json!({"action": "subscribe", "trades": symbols});
                    if cfg.statuses {
                        sub["statuses"] = json!(symbols);
                    }
                    // Trades alone: the quote set (up to `max_symbols`) follows as batched
                    // actions once this is confirmed (the `subscription` branch), so the trade
                    // subscription never rides in a message thousands of symbols long, and a
                    // refused quote list can never be mistaken for a refused trade subscription.
                    quote_subs.clear();
                    send_text!(sub);
                }
                Inbound::Subscription(s) => {
                    if let Some(q) = quotes {
                        q.stats
                            .subscribed
                            .store(s.quotes.len() as u64, Ordering::Relaxed);
                        bump(&q.stats.confirmed);
                    }
                    let first = phase == Phase::Subscribed;
                    phase = Phase::Streaming;
                    if first {
                        subscribed = true;
                        bump(&stats.subscribed);
                    }
                    let detail = describe_subscription(cfg, feed, &s);
                    if !first {
                        // The echo of a quote action (every few seconds while the set moves):
                        // not news for the link, its coverage record or the market.
                        tracing::debug!(detail = %detail, "alpaca stream subscription changed");
                        continue;
                    }
                    tracing::info!(detail = %detail, "alpaca stream subscribed");
                    link.send_replace(Link {
                        state: LinkState::Up,
                        detail: Some(detail),
                    });
                    // Trades are in; now the quote set as it is (a reconnect's included), through
                    // the same batched actions as every later change.
                    if let (Some(rx), Some(q)) = (wanted_rx.as_mut(), quotes_on) {
                        let wanted = rx.borrow_and_update().clone();
                        for a in super::quotes::actions(&quote_subs, &wanted) {
                            quote_asked = true;
                            q.stats.actions.fetch_add(1, Ordering::Relaxed);
                            send_text!(a);
                        }
                        quote_subs = wanted.iter().cloned().collect();
                    }
                }
                Inbound::Error { code, msg } => {
                    bump(&stats.errors);
                    // Once streaming, the only actions this client sends are quote actions, so a
                    // 405 (symbol limit), 409 (not entitled) or 410 (invalid action) then refuses
                    // the quote list, not the trades (review fix, 2026-12-10). Quotes go off for
                    // the life of the process, what was asked is unsubscribed, and the session
                    // **stays up**: ending it would drop trades for a backoff over a quote problem.
                    if phase == Phase::Streaming
                        && quote_asked
                        && matches!(code, 405 | 409 | 410)
                        && let Some(q) = quotes
                    {
                        if !q.stats.disabled.swap(true, Ordering::Relaxed) {
                            tracing::error!(
                                code,
                                msg = %msg,
                                "alpaca quotes: the provider refused the quote subscription; quote \
                                 recording is off until the server restarts (trades unaffected)"
                            );
                        }
                        let asked: Vec<&String> = quote_subs.iter().collect();
                        for c in asked.chunks(super::quotes::ACTION_CHUNK) {
                            q.stats.actions.fetch_add(1, Ordering::Relaxed);
                            send_text!(json!({"action": "unsubscribe", "quotes": c}));
                        }
                        quote_subs.clear();
                        wanted_rx = None;
                        q.stats.subscribed.store(0, Ordering::Relaxed);
                        continue;
                    }
                    let (mut reason, wait_max) = explain(code, &msg, feed);
                    // A slow client after quote subscriptions may be the quotes' extra load: the
                    // reconnect comes back without them. The wait is still `explain`'s.
                    if quote_asked
                        && code == 407
                        && let Some(q) = quotes
                    {
                        q.stats.disabled.store(true, Ordering::Relaxed);
                        q.stats.subscribed.store(0, Ordering::Relaxed);
                        tracing::error!(
                            "alpaca quotes: slow client after quote subscriptions; quote recording \
                             is off until the server restarts"
                        );
                        reason.push_str(" (quote recording turned off)");
                    }
                    let _ = sink.send(Message::Close(None)).await;
                    return end(reason, subscribed, wait_max);
                }
                Inbound::Malformed(m) => {
                    let n = bump(&stats.malformed);
                    if n <= 10 || n.is_multiple_of(1000) {
                        tracing::warn!(error = %m, malformed = n, "alpaca stream: message skipped");
                    }
                }
                Inbound::Ignored(_) | Inbound::Connected | Inbound::Authenticated => {
                    bump(&stats.ignored);
                }
            }
        }
    }
}

fn describe_subscription(cfg: &AlpacaStreamConfig, feed: StreamFeed, s: &Subscription) -> String {
    let mut d = format!(
        "alpaca {}: subscribed trades={}",
        feed.as_str(),
        summarize(&s.trades)
    );
    if cfg.statuses {
        d.push_str(&format!(" statuses={}", summarize(&s.statuses)));
    }
    if !s.quotes.is_empty() {
        d.push_str(&format!(" quotes={}", summarize(&s.quotes)));
    }
    // The server echoes what it accepted; say so when it is less than we asked for.
    let wanted = cfg.symbols.wire();
    if !wanted.iter().all(|w| s.trades.contains(w)) {
        d.push_str(" (fewer trade symbols than requested)");
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_parse() {
        assert_eq!(LiveSymbols::parse("*").unwrap(), LiveSymbols::All);
        assert_eq!(LiveSymbols::parse("smpl, *").unwrap(), LiveSymbols::All);
        assert_eq!(
            LiveSymbols::parse(" smpl,BRK.B,smpl ").unwrap(),
            LiveSymbols::List(vec!["SMPL".into(), "BRK.B".into()])
        );
        assert!(LiveSymbols::parse(" , ").is_err());
        assert!(LiveSymbols::parse("A B").is_err());
    }

    fn frame(text: &str) -> Frame {
        Frame {
            seq: 0,
            text: text.to_string().into(),
            at: UnixNanos(1),
            source: market_events::Source::AlpacaSip,
            control: false,
        }
    }

    /// The reader's queue: full by frames or by bytes it drops (never waits), counts the frames
    /// and the events they carried, says so once on the link, and reports the gap once the
    /// parser has made room.
    #[test]
    fn a_full_reader_queue_drops_counts_and_recovers() {
        let creds = AlpacaCredentials {
            key_id: "k".into(),
            secret: "s".into(),
        };
        let mut cfg = AlpacaStreamConfig::new("ws://x", StreamFeed::Sip, LiveSymbols::All, creds);
        let two = r#"[{"T":"t","S":"A"},{"T":"t","S":"B"}]"#;
        cfg.reader_queue_bytes = 3 * two.len();
        let (tx, mut rx) = mpsc::channel::<Frame>(2);
        let link = watch::Sender::new(Link {
            state: LinkState::Up,
            detail: None,
        });
        let stats = StreamStats::default();
        let mut over = Overflow::default();
        let put = |over: &mut Overflow| enqueue(&tx, frame(two), &cfg, over, &stats, &link);
        // Two fit the channel; the third finds it full.
        assert!(put(&mut over).is_ok() && put(&mut over).is_ok());
        assert!(
            put(&mut over).is_ok(),
            "full is a drop, not an error or a wait"
        );
        let st = stats.snapshot();
        assert_eq!(
            (
                st.queue_frames,
                st.queue_bytes,
                st.queue_dropped_frames,
                st.dropped
            ),
            (2, 2 * two.len() as u64, 1, 2),
            "{st:?}"
        );
        assert!(
            link.borrow()
                .detail
                .as_deref()
                .unwrap()
                .contains("reader queue full")
        );
        // The parser takes one (as `parse` does); the next is queued and the gap reported.
        let f = rx.try_recv().unwrap();
        stats.queue_frames.fetch_sub(1, Ordering::Relaxed);
        stats
            .queue_bytes
            .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
        assert!(put(&mut over).is_ok());
        let d = link.borrow().detail.clone().unwrap();
        assert!(d.contains("2 events in 1 frames were dropped"), "{d}");
        // By bytes: room for one more frame in the channel, not in the byte bound.
        let _ = rx.try_recv().unwrap();
        stats.queue_frames.fetch_sub(1, Ordering::Relaxed);
        stats
            .queue_bytes
            .fetch_sub(two.len() as u64, Ordering::Relaxed);
        cfg.reader_queue_bytes = two.len() + 1;
        let put = |over: &mut Overflow| enqueue(&tx, frame(two), &cfg, over, &stats, &link);
        assert!(put(&mut over).is_ok());
        assert_eq!(stats.snapshot().queue_dropped_frames, 2);
        assert_eq!(stats.snapshot().queue_peak_bytes, 2 * two.len() as u64);
        // The parser gone: the reader stops.
        drop(rx);
        cfg.reader_queue_bytes = usize::MAX;
        assert!(enqueue(&tx, frame(two), &cfg, &mut over, &stats, &link).is_err());
        assert_eq!(
            stats.snapshot().queue_frames,
            1,
            "nothing left counted for it"
        );
    }

    #[test]
    fn only_frames_that_can_steer_the_session_are_parsed_on_the_reader() {
        // Both readings agree: main's searches (quotes off) and the one-pass scan (quotes on).
        let control = |t: &str| {
            let (a, b) = (scan(t).control, names_control(t));
            assert_eq!(a, b, "{t}");
            a
        };
        assert!(control(r#"[{"T":"success","msg":"connected"}]"#));
        assert!(control(r#"[{"T":"subscription","trades":["*"]}]"#));
        assert!(control(r#"[{"T":"error","code":407,"msg":"slow client"}]"#));
        assert!(scan(r#"[{"T" : "error","code":407}]"#).control, "spaced");
        assert!(!control(
            r#"[{"T":"t","S":"AAPL","i":1,"x":"V","p":1.5,"s":100,"c":["@"],"z":"C","t":"2026-11-25T20:59:59Z"}]"#
        ));
        assert!(!control(
            r#"[{"T":"s","S":"AAPL","sc":"H","sm":"Trading Halt"}]"#
        ));
    }

    #[test]
    fn one_scan_classifies_every_frame_kind() {
        let trade = r#"{"T":"t","S":"A","i":1,"x":"T","p":1,"s":1,"c":["@","T"],"z":"C","t":"2026-12-09T15:00:00Z"}"#;
        let quote =
            r#"{"T":"q","S":"A","bx":"T","bp":1,"ap":1.01,"c":["R"],"t":"2026-12-09T15:00:00Z"}"#;
        let status = r#"{"T":"s","S":"A","sc":"T","sm":"","t":"2026-12-09T15:00:00Z"}"#;
        let echo = r#"{"T":"subscription","trades":["*"],"quotes":["A"]}"#;
        let f = |parts: &[&str]| scan(&format!("[{}]", parts.join(",")));
        // "T" as a condition, an exchange or a status code is not a message tag.
        assert_eq!(
            f(&[trade, trade]),
            Scan {
                messages: 2,
                ..Scan::default()
            }
        );
        let q = f(&[quote, quote]);
        assert!(q.quote_only() && q.quotes == 2 && !q.control && !q.status);
        let mixed = f(&[quote, trade]);
        assert!(!mixed.quote_only() && mixed.quotes == 1);
        let s = f(&[status, trade]);
        assert!(s.status && !s.control && s.quotes == 0);
        // A quote beside a control message: control (parsed on the reader) and a quote to record.
        let cq = f(&[echo, quote]);
        assert!(cq.control && cq.quotes == 1 && !cq.quote_only());
        assert!(
            scan(r#"[{"T": "q","S":"A"}]"#).quote_only(),
            "spaced spelling"
        );
        assert_eq!(scan("not json at all").messages, 0);
    }

    /// A scripted Alpaca stream for the quote-subscription tests: answers the handshake, keeps
    /// the trade and quote lists, echoes every action with the whole subscription, records every
    /// client message with its connection number, and pushes whatever frames the test sends.
    /// `refuse_quotes`: a subscribe naming quotes gets `405` instead (the connection stays up, as
    /// an `error` message does not close it). `quote_in_echo`: each echo frame also carries a
    /// quote of `AAA`, a control message and a quote in one frame.
    mod scripted {
        use futures_util::{SinkExt, StreamExt};
        use serde_json::{Value, json};
        use std::sync::{Arc, Mutex};
        use tokio::net::TcpListener;
        use tokio::sync::broadcast;
        use tokio_tungstenite::tungstenite::Message;

        pub enum Push {
            Frame(String),
            /// Close every open connection (the client reconnects).
            Drop,
        }

        pub struct Server {
            pub addr: std::net::SocketAddr,
            pub got: Arc<Mutex<Vec<(usize, Value)>>>,
            pub push: broadcast::Sender<Arc<Push>>,
        }

        pub const QUOTE: &str = r#"{"T":"q","S":"AAA","bx":"Q","bp":3.0,"bs":1,"ax":"V","ap":3.01,"as":2,"c":["R"],"z":"C","t":"2026-12-09T15:00:00Z"}"#;

        pub async fn start(refuse_quotes: bool, quote_in_echo: bool) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let got: Arc<Mutex<Vec<(usize, Value)>>> = Arc::default();
            let (push, _) = broadcast::channel::<Arc<Push>>(64);
            let (g, p) = (got.clone(), push.clone());
            tokio::spawn(async move {
                let mut conn = 0;
                while let Ok((tcp, _)) = listener.accept().await {
                    conn += 1;
                    let (got, mut rx) = (g.clone(), p.subscribe());
                    tokio::spawn(async move {
                        let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                        let (mut tx, mut inbound) = ws.split();
                        let send = |v: String| Message::Text(v.into());
                        tx.send(send(r#"[{"T":"success","msg":"connected"}]"#.into()))
                            .await
                            .unwrap();
                        let (mut trades, mut quotes): (Vec<String>, Vec<String>) =
                            Default::default();
                        loop {
                            tokio::select! {
                                m = inbound.next() => {
                                    let Some(Ok(Message::Text(t))) = m else { return };
                                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                                    got.lock().unwrap().push((conn, v.clone()));
                                    let names = |k: &str| -> Vec<String> {
                                        v[k].as_array().map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect()).unwrap_or_default()
                                    };
                                    let reply = match v["action"].as_str() {
                                        Some("auth") => r#"[{"T":"success","msg":"authenticated"}]"#.to_string(),
                                        Some("subscribe") if refuse_quotes && !names("quotes").is_empty() => {
                                            r#"[{"T":"error","code":405,"msg":"symbol limit exceeded"}]"#.to_string()
                                        }
                                        Some(a @ ("subscribe" | "unsubscribe")) => {
                                            for (list, k) in [(&mut trades, "trades"), (&mut quotes, "quotes")] {
                                                for n in names(k) {
                                                    if a == "subscribe" && !list.contains(&n) { list.push(n) }
                                                    else if a == "unsubscribe" { list.retain(|x| *x != n) }
                                                }
                                            }
                                            let echo = json!({"T":"subscription","trades":trades,"quotes":quotes,"statuses":trades}).to_string();
                                            if quote_in_echo { format!("[{echo},{QUOTE}]") } else { format!("[{echo}]") }
                                        }
                                        _ => continue,
                                    };
                                    if tx.send(send(reply)).await.is_err() { return }
                                }
                                p = rx.recv() => match p.as_deref() {
                                    Ok(Push::Frame(f)) => { if tx.send(send(f.clone())).await.is_err() { return } }
                                    Ok(Push::Drop) | Err(_) => return,
                                },
                            }
                        }
                    });
                }
            });
            Server { addr, got, push }
        }

        /// One frame of in-band trades, one per symbol.
        pub fn trades(symbols: &[String]) -> String {
            let msgs: Vec<String> = symbols
                .iter()
                .enumerate()
                .map(|(i, s)| format!(r#"{{"T":"t","S":"{s}","i":{i},"x":"V","p":3.0,"s":100,"c":["@"],"z":"C","t":"2026-12-09T15:00:00Z"}}"#))
                .collect();
            format!("[{}]", msgs.join(","))
        }
    }

    /// A live stream with the quote recording on, against `server`; the consumer's events are
    /// drained and counted (trades) in the background.
    struct QuoteClient {
        stats: Arc<StreamStats>,
        quotes: Arc<QuoteStats>,
        trades: Arc<AtomicU64>,
        _tmp: tempfile::TempDir,
    }

    fn quote_client(server: &scripted::Server) -> QuoteClient {
        use crate::live::LiveFeed;
        let tmp = tempfile::tempdir().unwrap();
        let arch = |d: &str| market_archive::ArchiveConfig {
            root: tmp.path().join(d),
            retention_days: 0,
            min_free_bytes: 0,
        };
        let mut c = AlpacaStreamConfig::new(
            format!("ws://{}", server.addr),
            StreamFeed::Sip,
            LiveSymbols::All,
            AlpacaCredentials {
                key_id: "k".into(),
                secret: "s".into(),
            },
        );
        c.backoff = Backoff {
            initial: Duration::from_millis(50),
            max: Duration::from_secs(30),
            stable_after: Duration::ZERO,
        };
        let mut q = QuoteRecording::new(
            market_events::Price::from_cents(10),
            market_events::Price::from_cents(2500),
        );
        q.update_every = Duration::from_millis(20);
        c.quotes = Some(q);
        let mut feed = AlpacaStream::new(c);
        let (stats, quotes) = (feed.stats(), feed.quote_stats());
        let rec = Recorder::start(&crate::recorder::RecorderConfig::new(arch("trades")));
        let qrec = Recorder::start(&crate::recorder::RecorderConfig::new(arch("quotes")));
        assert!(feed.record_into(&rec));
        assert!(feed.record_quotes_into(&qrec));
        let mut rx = Box::new(feed).connect().unwrap();
        let trades = Arc::new(AtomicU64::new(0));
        let t = trades.clone();
        tokio::spawn(async move {
            while let Some(e) = rx.recv().await {
                match e {
                    MarketEvent::Trade(_) => {
                        t.fetch_add(1, Ordering::Relaxed);
                    }
                    MarketEvent::Quote(q) => panic!("a quote reached the consumer: {q:?}"),
                    _ => {}
                }
            }
        });
        QuoteClient {
            stats,
            quotes,
            trades,
            _tmp: tmp,
        }
    }

    async fn until(what: &str, mut cond: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !cond() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    }

    fn g(a: &AtomicU64) -> u64 {
        a.load(Ordering::Relaxed)
    }

    /// Review fix A: a quote subscription the provider refuses (405) turns quotes off, unsubscribes
    /// what was asked, and keeps the session: trades keep flowing on the same connection.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_quote_subscription_keeps_the_trade_session() {
        let server = scripted::start(true, false).await;
        let c = quote_client(&server);
        until("subscribed", || g(&c.stats.subscribed) == 1).await;
        let push = |f: String| {
            server.push.send(Arc::new(scripted::Push::Frame(f))).ok();
        };
        push(scripted::trades(&["AAA".into()]));
        until("quotes disabled", || {
            c.quotes.disabled.load(Ordering::Relaxed)
        })
        .await;
        push(scripted::trades(&["BBB".into()]));
        until("the second trade", || g(&c.trades) == 2).await;
        let st = c.stats.snapshot();
        assert_eq!((st.connects, st.errors), (1, 1), "same session: {st:?}");
        let got = server.got.lock().unwrap().clone();
        let actions: Vec<(&str, Vec<&str>)> = got
            .iter()
            .filter(|(_, v)| v.get("quotes").is_some())
            .map(|(_, v)| {
                (
                    v["action"].as_str().unwrap(),
                    v["quotes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|s| s.as_str().unwrap())
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            actions,
            vec![("subscribe", vec!["AAA"]), ("unsubscribe", vec!["AAA"])],
            "asked, refused, withdrawn; nothing after"
        );
        // BBB traded after the refusal: never asked for.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(server.got.lock().unwrap().len(), got.len());
    }

    /// Review fix B: the handshake subscribes trades alone; the quote set follows in batched
    /// actions of at most 500, on the first connection and again after a reconnect. Review fix D:
    /// a quote that shares a frame with a control message (here every subscription echo) still
    /// reaches the quote recording.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reconnect_subscribes_trades_first_then_quotes_in_batches() {
        let server = scripted::start(false, true).await;
        let c = quote_client(&server);
        until("subscribed", || g(&c.stats.subscribed) == 1).await;
        let syms: Vec<String> = (0..1_200).map(|i| format!("S{i:04}")).collect();
        server
            .push
            .send(Arc::new(scripted::Push::Frame(scripted::trades(&syms))))
            .ok();
        until("1,200 quotes subscribed", || {
            g(&c.quotes.subscribed) == 1_200
        })
        .await;
        server.push.send(Arc::new(scripted::Push::Drop)).ok();
        until("reconnected and resubscribed", || {
            g(&c.stats.subscribed) == 2 && g(&c.quotes.subscribed) == 1_200
        })
        .await;
        let got = server.got.lock().unwrap().clone();
        for conn in [1, 2] {
            let subs: Vec<&serde_json::Value> = got
                .iter()
                .filter(|(n, v)| *n == conn && v["action"] == "subscribe")
                .map(|(_, v)| v)
                .collect();
            assert!(subs[0].get("trades").is_some(), "conn {conn}: trades first");
            assert!(
                subs[0].get("quotes").is_none(),
                "conn {conn}: no quotes with the trades"
            );
            let mut all: Vec<&str> = Vec::new();
            for s in &subs[1..] {
                assert!(s.get("trades").is_none());
                let q = s["quotes"].as_array().unwrap();
                assert!(q.len() <= 500, "conn {conn}: batch of {}", q.len());
                all.extend(q.iter().map(|x| x.as_str().unwrap()));
            }
            all.sort();
            assert_eq!(
                all,
                syms.iter().map(String::as_str).collect::<Vec<_>>(),
                "conn {conn}"
            );
        }
        // Every echo carried a quote of AAA beside the control message: all recorded, none of
        // them taken for a quote-only frame, none sent to the consumer (its drain panics).
        // A frame is counted before it is recorded, so the last echo can still be in between.
        until("every echo quote recorded", || {
            let recorded = g(&c.quotes.recorded);
            recorded >= 6 && recorded == g(&c.quotes.frames)
        })
        .await;
        assert_eq!(g(&c.quotes.quote_only_frames), 0);
        assert!(!c.quotes.disabled.load(Ordering::Relaxed));
    }

    /// The reader's per-frame routing at open-like rates (review fix C). Frames as Alpaca sends
    /// them at the open (~142 messages, ~10.5 KB: the 2026-12-01 measurement in
    /// `READER_QUEUE_BYTES`), trades only, mixed, and quotes only; the one-pass scan against the
    /// five searches it replaced, plus the hand-offs to the trade tap and the quote queue.
    /// `cargo test --release -p market-providers reader_frame_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing, run by hand in release"]
    fn reader_frame_cost() {
        let trade = r#"{"T":"t","S":"SOFI","i":52983525034,"x":"V","p":24.98,"s":100,"c":["@"],"z":"C","t":"2026-12-09T14:30:00.123456789Z"}"#;
        let quote = r#"{"T":"q","S":"SOFI","bx":"Q","bp":24.98,"bs":300,"ax":"V","ap":24.99,"as":1200,"c":["R"],"z":"C","t":"2026-12-09T14:30:00.123456789Z"}"#;
        let frame = |q_every: usize| -> String {
            let m: Vec<&str> = (0..142)
                .map(|i| {
                    if q_every > 0 && i % q_every == 0 {
                        quote
                    } else {
                        trade
                    }
                })
                .collect();
            format!("[{}]", m.join(","))
        };
        let old = |t: &str| {
            (t.contains("\"success\"") || t.contains("\"subscription\"") || t.contains("\"error\""))
                as usize
                + (t.contains("\"T\":\"s\"") || t.contains("\"T\": \"s\"")) as usize
                + (t.contains("\"T\":\"q\"") || t.contains("\"T\": \"q\"")) as usize
                + t.matches("\"T\":\"q\"").count()
                + t.matches("\"T\":").count()
        };
        let n = 20_000;
        for (name, q_every) in [("trades", 0), ("mixed 1/3 quotes", 3), ("quotes", 1)] {
            let f = frame(q_every);
            let t0 = std::time::Instant::now();
            let mut k = 0;
            for _ in 0..n {
                k += std::hint::black_box(scan(std::hint::black_box(&f))).messages;
            }
            let new_ns = t0.elapsed().as_nanos() as f64 / n as f64;
            let t0 = std::time::Instant::now();
            for _ in 0..n {
                k += std::hint::black_box(old(std::hint::black_box(&f)));
            }
            let old_ns = t0.elapsed().as_nanos() as f64 / n as f64;
            // main before the quote recording: the control and status searches only.
            let base = |t: &str| {
                (t.contains("\"success\"")
                    || t.contains("\"subscription\"")
                    || t.contains("\"error\"")) as usize
                    + (t.contains("\"T\":\"s\"") || t.contains("\"T\": \"s\"")) as usize
            };
            let t0 = std::time::Instant::now();
            for _ in 0..n {
                k += std::hint::black_box(base(std::hint::black_box(&f)));
            }
            let base_ns = t0.elapsed().as_nanos() as f64 / n as f64;
            // The hand-offs: the trade tap and the quote queue (drained by a thread, as live).
            let cfg = AlpacaStreamConfig::new(
                "ws://x",
                StreamFeed::Sip,
                LiveSymbols::All,
                AlpacaCredentials {
                    key_id: "k".into(),
                    secret: "s".into(),
                },
            );
            let stats = StreamStats::default();
            let (ttx, trx) = std::sync::mpsc::sync_channel::<TapFrame>(1 << 16);
            let (qtx, qrx) = std::sync::mpsc::sync_channel::<QuoteFrame>(1 << 16);
            let qstats: Arc<QuoteStats> = Arc::default();
            let link = QuoteLink {
                tap: qtx,
                wanted: tokio::sync::watch::channel(Arc::new(Vec::new())).1,
                stats: qstats.clone(),
                queue_bytes: 1 << 30,
            };
            let st = Arc::new(StreamStats::default());
            let (s1, s2) = (st.clone(), qstats.clone());
            let d1 = std::thread::spawn(move || {
                while let Ok(f) = trx.recv() {
                    s1.record_queue_bytes
                        .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
                }
            });
            let d2 = std::thread::spawn(move || {
                while let Ok(f) = qrx.recv() {
                    s2.queue_bytes
                        .fetch_sub(f.text.len() as u64, Ordering::Relaxed);
                }
            });
            let text: tungstenite::Utf8Bytes = f.clone().into();
            let t0 = std::time::Instant::now();
            for i in 0..n as u64 {
                let sc = scan(text.as_str());
                if sc.quotes > 0 {
                    super::super::quotes::offer(
                        &link,
                        &text,
                        UnixNanos(0),
                        market_events::Source::AlpacaSip,
                    );
                }
                if !sc.quote_only() {
                    offer_to_tap(
                        &ttx,
                        i,
                        &text,
                        UnixNanos(0),
                        market_events::Source::AlpacaSip,
                        &cfg,
                        &st,
                    );
                }
            }
            let route_ns = t0.elapsed().as_nanos() as f64 / n as f64;
            drop((ttx, link));
            d1.join().unwrap();
            d2.join().unwrap();
            let _ = (&stats, k);
            // At the open's ~50k events/s, ~350 frames a second of this size.
            let fps = 50_000.0 / 142.0;
            eprintln!(
                "{name:>17}: {} B, scan {new_ns:.0} ns (five searches {old_ns:.0} ns, main's two {base_ns:.0} ns), scan + hand-offs {route_ns:.0} ns a frame = {:.3}% of the reader at 50k events/s",
                f.len(),
                route_ns * fps / 1e7
            );
        }
    }

    #[test]
    fn jitter_stays_in_the_upper_half() {
        let mut j = Jitter(12345);
        let d = Duration::from_secs(8);
        for _ in 0..1000 {
            let w = j.wait(d);
            assert!(w >= d / 2 && w <= d, "{w:?}");
        }
    }

    #[test]
    fn errors_that_a_retry_cannot_fix_wait_the_maximum() {
        for code in [402, 405, 406, 409, 410] {
            assert!(explain(code, "x", StreamFeed::Sip).1, "{code}");
        }
        for code in [400, 401, 403, 404, 407, 500] {
            assert!(!explain(code, "x", StreamFeed::Sip).1, "{code}");
        }
        let (m, _) = explain(402, "auth failed", StreamFeed::Sip);
        assert!(m.contains("ALPACA_API_KEY") && m.contains("402"), "{m}");
        let (m, _) = explain(409, "insufficient subscription", StreamFeed::Sip);
        assert!(m.contains("sip feed"), "{m}");
    }

    #[test]
    fn the_night_feed_follows_the_overnight_session() {
        use market_events::session::et;
        let creds = AlpacaCredentials {
            key_id: "k".into(),
            secret: "s".into(),
        };
        let mut c = AlpacaStreamConfig::new("wss://x", StreamFeed::Sip, LiveSymbols::All, creds);
        let d = |y, m, day| chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap();
        // Sunday 2026-10-18 22:06 ET: Monday's overnight session (Blue Ocean trades, SIP is quiet).
        let sunday_night = et(d(2026, 10, 18), 22, 6, 0, 0).unwrap();
        assert_eq!(
            c.feed_at(sunday_night),
            StreamFeed::Sip,
            "no night feed: SIP around the clock"
        );
        c.night_feed = Some(StreamFeed::Boats);
        assert_eq!(c.feed_at(sunday_night), StreamFeed::Boats);
        assert_eq!(c.url_for(c.feed_at(sunday_night)), "wss://x/v1beta1/boats");
        // 19:59:59 Sunday is no session at all: the day feed.
        assert_eq!(
            c.feed_at(et(d(2026, 10, 18), 19, 59, 59, 0).unwrap()),
            StreamFeed::Sip
        );
        // Monday 03:59 is still overnight; 04:00 opens pre-market on SIP.
        assert_eq!(
            c.feed_at(et(d(2026, 10, 19), 3, 59, 0, 0).unwrap()),
            StreamFeed::Boats
        );
        assert_eq!(
            c.feed_at(et(d(2026, 10, 19), 4, 0, 0, 0).unwrap()),
            StreamFeed::Sip
        );
        assert_eq!(
            c.feed_at(et(d(2026, 10, 19), 10, 0, 0, 0).unwrap()),
            StreamFeed::Sip
        );
        // Friday 21:00: Saturday is not a trading day, so no overnight session.
        assert_eq!(
            c.feed_at(et(d(2026, 10, 16), 21, 0, 0, 0).unwrap()),
            StreamFeed::Sip
        );
        assert_eq!(
            AlpacaStream::new(c).label(),
            "alpaca sip stream (boats overnight)"
        );
    }

    #[test]
    fn url_and_label() {
        let creds = AlpacaCredentials {
            key_id: "key-id-7f3a".into(),
            secret: "secret-9c1e".into(),
        };
        let c = AlpacaStreamConfig::new(
            "ws://127.0.0.1:8791/",
            StreamFeed::Sip,
            LiveSymbols::All,
            creds.clone(),
        );
        assert_eq!(c.url(), "ws://127.0.0.1:8791/v2/sip");
        let s = AlpacaStream::new(c);
        assert_eq!(s.label(), "alpaca sip stream");
        assert!(s.symbols().is_empty(), "* is not a symbol list");
        let dbg = format!("{:?}", s.cfg);
        assert!(
            !dbg.contains("key-id-7f3a")
                && !dbg.contains("secret-9c1e")
                && dbg.contains("REDACTED"),
            "{dbg}"
        );
    }
}
