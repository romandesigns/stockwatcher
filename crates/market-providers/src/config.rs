use crate::alpaca_stream::{AlpacaStreamConfig, LiveSymbols, QuoteRecording, StreamFeed};
use crate::import::alpaca::AlpacaCredentials;
use crate::recorder::RecorderConfig;
use chrono::{NaiveDate, NaiveTime};
use market_archive::ArchiveConfig;
use market_replay::Speed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketDataMode {
    Replay,
    Live,
}

/// Provider configuration from the environment:
///
/// | Variable | Default | Meaning |
/// |---|---|---|
/// | `MARKET_DATA_MODE` | `replay` | `replay` or `live` |
/// | `ARCHIVE_ROOT`, `ARCHIVE_RETENTION_DAYS`, `ARCHIVE_MIN_FREE_MB` | see `market-archive` | |
/// | `REPLAY_DAY` | latest ready archived day | trading date to replay, `YYYY-MM-DD` (unset on the VPS, so a restart lands on the newest day; a day still being imported is skipped) |
/// | `REPLAY_START` | `10:40` | ET wall time the clock starts at, `HH:MM[:SS]` (the fixture day's busy mid-morning) |
/// | `REPLAY_SPEED` | `10` | `1`, `2`, `10`, `60`, … or `max` |
/// | `REPLAY_AUTOPLAY` | `1` | start playing immediately |
/// | `ALPACA_API_KEY` / `ALPACA_API_SECRET` | unset | live only; Alpaca's `APCA_API_KEY_ID` / `APCA_API_SECRET_KEY` also work (the importer reads the same names). Without them live mode is "not configured" |
/// | `ALPACA_STREAM_BASE` | `wss://stream.data.alpaca.markets` | live only; provider-sim is `ws://127.0.0.1:8791` |
/// | `ALPACA_STREAM_FEED` | `sip` | live only: `sip`, `iex`, `boats`, `overnight` or `test` (Alpaca's fake `FAKEPACA` stream) |
/// | `ALPACA_STREAM_NIGHT_FEED` | `boats` | live only, with the `sip` day feed: the feed during the overnight session (20:00–04:00 ET before a trading day; SIP carries nothing then), `boats` or `overnight`; `none` streams the day feed around the clock |
/// | `ALPACA_READER_QUEUE_MB` | `512` | live only: the most frame text the stream reader holds while the market's ingest is behind, before it drops live frames (`alpaca_stream::client::READER_QUEUE_BYTES`, at least 16). Bigger trades memory and lag for completeness |
/// | `LIVE_SYMBOLS` | `*` | live only: `*` (whole market) or a comma list |
/// | `LIVE_RECORD` | `1` | live only: record what the stream delivers into the archive (`ARCHIVE_ROOT/<day>/live/`, `crate::recorder`); `0` turns recording off |
/// | `LIVE_RECORD_DAYS` | `5` | live recordings kept when no nightly import replaced them (at least 2; never the day being recorded) |
/// | `LIVE_ORIGINAL_DAYS` | `5` | completed **trading dates** of preserved originals kept locally (`ARCHIVE_ROOT/live-original/<day>/`, ~0.8 GB a sealed whole-market day), at least 5; older ones go only once pinned-free and durably copied (`market_archive::retention`) |
/// | `LIVE_ORIGINAL_DURABLE_DIR` | unset | durable research store: sealed originals are copied and verified there; unset, nothing past the window is ever released |
/// | `LIVE_ORIGINAL_MIN_HEADROOM_MB` | `10240` | free space under this reports `retention_at_risk` (never deletes) |
/// | `LIVE_QUOTES` | `0` | live only, with `LIVE_RECORD` on: `1` records quotes for the in-band symbols that are trading (`alpaca_stream::quotes`), into their own archive root. Off by default |
/// | `LIVE_QUOTES_ROOT` | `$ARCHIVE_ROOT/quotes` | the quote recording's archive root (`<day>/live/<SYMBOL>.swa`, `Quote` events) |
/// | `LIVE_QUOTES_MIN_FREE_MB` | `ARCHIVE_MIN_FREE_MB` + 10240 | the quote recording stops below this free space, well before the trade recording's floor |
/// | `LIVE_QUOTES_DURABLE_DIR` | `$LIVE_ORIGINAL_DURABLE_DIR/quotes` | durable copy of sealed quote days; unset with no `LIVE_ORIGINAL_DURABLE_DIR`, nothing past the window is released |
/// | `LIVE_QUOTES_IDLE_SECS` | `600` | a symbol stays subscribed this long after its last in-band OHLC print |
/// | `LIVE_QUOTES_MIN_RANGE_PCT` | `0` | only symbols whose in-band range today reached this percentage (movers only); 0 = the whole b-good-2 scope |
/// | `LIVE_QUOTES_MAX_SYMBOLS` | `5000` | most symbols subscribed at once |
/// | `LIVE_QUOTES_QUEUE_MB` | `128` | frame text the quote thread's queue holds before it drops (at least 16) |
/// | `PRICE_BAND_MIN` / `PRICE_BAND_MAX` | `0.10` / `25.00` | the band (the server's own variables, read here too so both agree) |
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderConfig {
    pub mode: MarketDataMode,
    pub archive: ArchiveConfig,
    pub day: Option<NaiveDate>,
    pub start_et: Option<NaiveTime>,
    /// The exact instant a replay opens at, over `start_et` (a session put back after a restart).
    /// Set by the server, never by an environment variable.
    pub start_at: Option<market_events::UnixNanos>,
    pub speed: Speed,
    pub autoplay: bool,
    pub live: LiveConfig,
}

/// Live-mode settings. Read in every mode (so a typo fails at startup, not at the first switch
/// to live), used only in live mode.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveConfig {
    pub stream_base: String,
    pub feed: StreamFeed,
    /// The overnight session's feed (`ALPACA_STREAM_NIGHT_FEED`); used only with the `sip` day feed.
    pub night_feed: Option<StreamFeed>,
    pub symbols: LiveSymbols,
    /// `None` until both halves are set; `Debug` redacts them.
    pub credentials: Option<AlpacaCredentials>,
    /// Recording into the archive (`crate::recorder`); `None` with `LIVE_RECORD=0`.
    pub record: Option<RecorderConfig>,
    /// `ALPACA_READER_QUEUE_MB`, in bytes.
    pub reader_queue_bytes: usize,
    /// `LIVE_QUOTES=1`: the quote recording (`alpaca_stream::quotes`). `None` by default.
    pub quotes: Option<QuotesConfig>,
}

/// The quote recording's configuration: where it records, and what it subscribes. The excluded
/// security types are read from `assets.json` when the provider is built, not here.
#[derive(Clone, Debug, PartialEq)]
pub struct QuotesConfig {
    pub record: RecorderConfig,
    pub subscribe: QuoteRecording,
}

impl Default for LiveConfig {
    fn default() -> Self {
        LiveConfig {
            stream_base: AlpacaStreamConfig::DEFAULT_BASE.to_string(),
            feed: StreamFeed::Sip,
            night_feed: Some(StreamFeed::Boats),
            symbols: LiveSymbols::All,
            credentials: None,
            record: Some(RecorderConfig::new(ArchiveConfig::default())),
            reader_queue_bytes: crate::alpaca_stream::client::READER_QUEUE_BYTES,
            quotes: None,
        }
    }
}

impl Default for ProviderConfig {
    fn default() -> Self {
        ProviderConfig {
            mode: MarketDataMode::Replay,
            archive: ArchiveConfig::default(),
            day: None,
            start_et: NaiveTime::from_hms_opt(10, 40, 0),
            start_at: None,
            speed: Speed::Times(10),
            autoplay: true,
            live: LiveConfig::default(),
        }
    }
}

pub(crate) fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

impl ProviderConfig {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let var = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let mut c = ProviderConfig {
            archive: ArchiveConfig::from_lookup(&get)?,
            ..ProviderConfig::default()
        };
        if let Some(m) = var("MARKET_DATA_MODE") {
            c.mode = match m.to_ascii_lowercase().as_str() {
                "replay" | "sim" | "simulation" => MarketDataMode::Replay,
                "live" => MarketDataMode::Live,
                _ => {
                    return Err(format!(
                        "MARKET_DATA_MODE must be replay or live, got {m:?}"
                    ));
                }
            };
        }
        if let Some(d) = var("REPLAY_DAY") {
            c.day = Some(
                NaiveDate::parse_from_str(&d, "%Y-%m-%d")
                    .map_err(|_| format!("REPLAY_DAY is not YYYY-MM-DD: {d:?}"))?,
            );
        }
        if let Some(s) = var("REPLAY_START") {
            c.start_et = Some(
                NaiveTime::parse_from_str(&s, "%H:%M:%S")
                    .or_else(|_| NaiveTime::parse_from_str(&s, "%H:%M"))
                    .map_err(|_| format!("REPLAY_START is not HH:MM[:SS]: {s:?}"))?,
            );
        }
        if let Some(s) = var("REPLAY_SPEED") {
            c.speed = Speed::parse(&s).map_err(|e| format!("REPLAY_SPEED: {e}"))?;
        }
        if let Some(a) = var("REPLAY_AUTOPLAY") {
            c.autoplay = truthy(&a);
        }
        if let Some(b) = var("ALPACA_STREAM_BASE") {
            if !(b.starts_with("wss://") || b.starts_with("ws://")) {
                return Err(format!(
                    "ALPACA_STREAM_BASE must be a ws:// or wss:// URL, got {b:?}"
                ));
            }
            c.live.stream_base = b;
        }
        if let Some(f) = var("ALPACA_STREAM_FEED") {
            c.live.feed = StreamFeed::parse(&f).map_err(|e| format!("ALPACA_STREAM_FEED: {e}"))?;
        }
        if let Some(f) = var("ALPACA_STREAM_NIGHT_FEED") {
            c.live.night_feed = match f.to_ascii_lowercase().as_str() {
                "none" | "off" | "0" => None,
                _ => match StreamFeed::parse(&f) {
                    Ok(n @ (StreamFeed::Boats | StreamFeed::Overnight)) => Some(n),
                    Ok(other) => {
                        return Err(format!(
                            "ALPACA_STREAM_NIGHT_FEED must be boats, overnight or none, got {:?}",
                            other.as_str()
                        ));
                    }
                    Err(e) => return Err(format!("ALPACA_STREAM_NIGHT_FEED: {e}")),
                },
            };
        }
        if let Some(m) = var("ALPACA_READER_QUEUE_MB") {
            let mb = m.parse::<usize>().ok().filter(|mb| *mb >= 16).ok_or_else(|| {
                format!("ALPACA_READER_QUEUE_MB must be a whole number of MiB, at least 16, got {m:?}")
            })?;
            c.live.reader_queue_bytes = mb.saturating_mul(1 << 20);
        }
        if let Some(s) = var("LIVE_SYMBOLS") {
            c.live.symbols = LiveSymbols::parse(&s).map_err(|e| format!("LIVE_SYMBOLS: {e}"))?;
        }
        c.live.credentials = AlpacaCredentials::from_lookup(&get);
        c.live.record = if var("LIVE_RECORD").is_some_and(|v| !truthy(&v)) {
            None
        } else {
            // Into the same archive replay and the importer use: one store.
            let mut r = RecorderConfig::new(c.archive.clone());
            if let Some(n) = var("LIVE_RECORD_DAYS") {
                r.keep_days = n
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 2)
                    .ok_or_else(|| format!("LIVE_RECORD_DAYS must be a whole number of at least 2 (today and the day before), got {n:?}"))?;
            }
            if let Some(n) = var("LIVE_ORIGINAL_DAYS") {
                r.original.keep_trading_dates = n
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n >= market_archive::retention::MIN_KEEP_TRADING_DATES)
                    .ok_or_else(|| {
                        format!(
                            "LIVE_ORIGINAL_DAYS must be a whole number of completed trading dates, at least {}, got {n:?}",
                            market_archive::retention::MIN_KEEP_TRADING_DATES
                        )
                    })?;
            }
            if let Some(dir) = var("LIVE_ORIGINAL_DURABLE_DIR") {
                r.original.durable_dir = Some(std::path::PathBuf::from(dir));
            }
            if let Some(m) = var("LIVE_ORIGINAL_MIN_HEADROOM_MB") {
                let mb: u64 = m.parse().map_err(|_| {
                    format!("LIVE_ORIGINAL_MIN_HEADROOM_MB is not a whole number: {m}")
                })?;
                r.original.min_headroom_bytes = mb.saturating_mul(1024 * 1024);
            }
            Some(r)
        };
        c.live.quotes = quotes_config(&c, &var)?;
        Ok(c)
    }
}

/// `LIVE_QUOTES*` (the table on [`ProviderConfig`]). `None` unless `LIVE_QUOTES` is truthy.
fn quotes_config(
    c: &ProviderConfig,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<QuotesConfig>, String> {
    if !var("LIVE_QUOTES").is_some_and(|v| truthy(&v)) {
        return Ok(None);
    }
    let Some(trades) = &c.live.record else {
        return Err(
            "LIVE_QUOTES=1 needs LIVE_RECORD on: the quote set follows the recorded trades".into(),
        );
    };
    let price = |k: &str, d: market_events::Price| -> Result<market_events::Price, String> {
        match var(k) {
            None => Ok(d),
            Some(v) => v
                .parse::<market_events::Price>()
                .map_err(|e| format!("{k} is not a price: {v:?} ({e})")),
        }
    };
    let band = market_events::PriceBand::DEFAULT;
    let mut q = QuoteRecording::new(
        price("PRICE_BAND_MIN", band.min)?,
        price("PRICE_BAND_MAX", band.max)?,
    );
    let whole = |k: &str| -> Result<Option<u64>, String> {
        var(k)
            .map(|v| {
                v.parse::<u64>()
                    .map_err(|_| format!("{k} must be a whole number, got {v:?}"))
            })
            .transpose()
    };
    if let Some(s) = whole("LIVE_QUOTES_IDLE_SECS")? {
        if s < 60 {
            return Err(format!(
                "LIVE_QUOTES_IDLE_SECS must be at least 60, got {s}"
            ));
        }
        q.idle = std::time::Duration::from_secs(s);
    }
    if let Some(v) = var("LIVE_QUOTES_MIN_RANGE_PCT") {
        let p: f64 = v
            .parse()
            .ok()
            .filter(|p: &f64| p.is_finite() && *p >= 0.0)
            .ok_or_else(|| {
                format!("LIVE_QUOTES_MIN_RANGE_PCT must be a percentage >= 0, got {v:?}")
            })?;
        q.min_range = p / 100.0;
    }
    if let Some(n) = whole("LIVE_QUOTES_MAX_SYMBOLS")? {
        if n == 0 {
            return Err("LIVE_QUOTES_MAX_SYMBOLS must be at least 1".into());
        }
        q.max_symbols = n as usize;
    }
    if let Some(mb) = whole("LIVE_QUOTES_QUEUE_MB")? {
        if mb < 16 {
            return Err(format!(
                "LIVE_QUOTES_QUEUE_MB must be at least 16, got {mb}"
            ));
        }
        q.queue_bytes = (mb as usize).saturating_mul(1 << 20);
    }
    let mut archive = c.archive.clone();
    archive.root = var("LIVE_QUOTES_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| c.archive.root.join("quotes"));
    archive.min_free_bytes = match whole("LIVE_QUOTES_MIN_FREE_MB")? {
        Some(mb) => mb.saturating_mul(1 << 20),
        None => c.archive.min_free_bytes.saturating_add(10 << 30),
    };
    // Never pruned by age: retention is the recorder's (live days, then originals).
    archive.retention_days = 0;
    let mut record = RecorderConfig::new(archive);
    record.keep_days = trades.keep_days;
    record.original = trades.original.clone();
    // Its own durable directory: the originals' layout is one directory per date, and the trade
    // recording's originals already use those names under LIVE_ORIGINAL_DURABLE_DIR.
    record.original.durable_dir = var("LIVE_QUOTES_DURABLE_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            trades
                .original
                .durable_dir
                .as_ref()
                .map(|d| d.join("quotes"))
        });
    Ok(Some(QuotesConfig {
        record,
        subscribe: q,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_queue_bound_is_set_in_mib() {
        let c = ProviderConfig::from_lookup(|_| None).unwrap();
        assert_eq!(c.live.reader_queue_bytes, 512 << 20);
        let c =
            ProviderConfig::from_lookup(|k| (k == "ALPACA_READER_QUEUE_MB").then(|| "1024".into()))
                .unwrap();
        assert_eq!(c.live.reader_queue_bytes, 1 << 30);
        for bad in ["8", "lots", "-1"] {
            let e = ProviderConfig::from_lookup(|k| {
                (k == "ALPACA_READER_QUEUE_MB").then(|| bad.to_string())
            })
            .unwrap_err();
            assert!(e.contains("ALPACA_READER_QUEUE_MB"), "{e}");
        }
    }

    #[test]
    fn quotes_are_off_by_default_and_configured_beside_the_archive() {
        let c = ProviderConfig::from_lookup(|_| None).unwrap();
        assert_eq!(c.live.quotes, None);
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let c = ProviderConfig::from_lookup(env(&[
            ("LIVE_QUOTES", "1"),
            ("ARCHIVE_ROOT", "/data/archive"),
            ("LIVE_ORIGINAL_DURABLE_DIR", "/durable"),
            ("PRICE_BAND_MAX", "20"),
            ("LIVE_QUOTES_MIN_RANGE_PCT", "10"),
        ]))
        .unwrap();
        let q = c.live.quotes.expect("on");
        assert_eq!(
            q.record.archive.root,
            std::path::Path::new("/data/archive").join("quotes")
        );
        assert_eq!(
            q.record.archive.min_free_bytes,
            c.archive.min_free_bytes + (10 << 30)
        );
        assert_eq!(
            q.record.original.durable_dir,
            Some(std::path::Path::new("/durable").join("quotes"))
        );
        assert_eq!(q.subscribe.band_hi, market_events::Price::from_cents(2000));
        assert_eq!(q.subscribe.band_lo, market_events::Price::from_cents(10));
        assert!((q.subscribe.min_range - 0.10).abs() < 1e-12);
        assert_eq!(q.subscribe.max_symbols, QuoteRecording::DEFAULT_MAX_SYMBOLS);
        // Quotes follow the recorded trades: without the recording they cannot run.
        let e = ProviderConfig::from_lookup(env(&[("LIVE_QUOTES", "1"), ("LIVE_RECORD", "0")]))
            .unwrap_err();
        assert!(e.contains("LIVE_RECORD"), "{e}");
        for bad in [
            &[("LIVE_QUOTES", "1"), ("LIVE_QUOTES_IDLE_SECS", "5")][..],
            &[("LIVE_QUOTES", "1"), ("LIVE_QUOTES_QUEUE_MB", "1")][..],
            &[("LIVE_QUOTES", "1"), ("LIVE_QUOTES_MAX_SYMBOLS", "0")][..],
            &[("LIVE_QUOTES", "1"), ("LIVE_QUOTES_MIN_RANGE_PCT", "-3")][..],
        ] {
            let bad: &'static [(&'static str, &'static str)] =
                Box::leak(bad.to_vec().into_boxed_slice());
            assert!(ProviderConfig::from_lookup(env(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn defaults_to_replay_and_parses_overrides() {
        let c = ProviderConfig::from_lookup(|_| None).unwrap();
        assert_eq!(c.mode, MarketDataMode::Replay);
        assert_eq!(c.speed, Speed::Times(10));
        let c = ProviderConfig::from_lookup(|k| {
            match k {
                "MARKET_DATA_MODE" => Some("live"),
                "REPLAY_SPEED" => Some("max"),
                "REPLAY_START" => Some("09:30"),
                "REPLAY_DAY" => Some("2026-10-15"),
                _ => None,
            }
            .map(String::from)
        })
        .unwrap();
        assert_eq!(c.mode, MarketDataMode::Live);
        assert_eq!(c.speed, Speed::Max);
        assert_eq!(c.start_et, NaiveTime::from_hms_opt(9, 30, 0));
        assert!(
            ProviderConfig::from_lookup(|k| (k == "MARKET_DATA_MODE").then(|| "paper".into()))
                .is_err()
        );
    }

    #[test]
    fn live_settings_default_to_the_whole_sip_market() {
        let c = ProviderConfig::from_lookup(|_| None).unwrap();
        assert_eq!(c.live, LiveConfig::default());
        assert_eq!(c.live.stream_base, "wss://stream.data.alpaca.markets");
        assert_eq!(c.live.symbols, LiveSymbols::All);
        let get = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let c = ProviderConfig::from_lookup(get(&[
            ("ALPACA_STREAM_BASE", "ws://127.0.0.1:8791"),
            ("ALPACA_STREAM_FEED", "test"),
            ("LIVE_SYMBOLS", "fakepaca"),
            ("APCA_API_KEY_ID", "id"),
            ("APCA_API_SECRET_KEY", "secret"),
        ]))
        .unwrap();
        assert_eq!(c.live.feed, StreamFeed::Test);
        assert_eq!(LiveConfig::default().night_feed, Some(StreamFeed::Boats));
        let night = |v: &'static str| {
            ProviderConfig::from_lookup(move |k| {
                (k == "ALPACA_STREAM_NIGHT_FEED").then(|| v.to_string())
            })
        };
        assert_eq!(
            night("overnight").unwrap().live.night_feed,
            Some(StreamFeed::Overnight)
        );
        assert_eq!(night("none").unwrap().live.night_feed, None);
        assert!(
            night("iex").is_err(),
            "only an overnight feed can be the night feed"
        );
        assert_eq!(c.live.symbols, LiveSymbols::List(vec!["FAKEPACA".into()]));
        assert_eq!(
            c.live.credentials,
            Some(AlpacaCredentials {
                key_id: "id".into(),
                secret: "secret".into()
            })
        );
        // Half a key pair is no key pair.
        let c = ProviderConfig::from_lookup(get(&[("ALPACA_API_KEY", "id")])).unwrap();
        assert_eq!(c.live.credentials, None);
        assert!(ProviderConfig::from_lookup(get(&[("ALPACA_STREAM_BASE", "https://x")])).is_err());
        assert!(ProviderConfig::from_lookup(get(&[("ALPACA_STREAM_FEED", "delayed")])).is_err());
        assert!(ProviderConfig::from_lookup(get(&[("LIVE_SYMBOLS", "A B")])).is_err());
    }

    #[test]
    fn live_recording_goes_into_the_archive_and_can_be_turned_off() {
        let c = ProviderConfig::from_lookup(|k| match k {
            "ARCHIVE_ROOT" => Some("/app/data/archive".into()),
            "LIVE_RECORD_DAYS" => Some("7".into()),
            "LIVE_ORIGINAL_DAYS" => Some("10".into()),
            "LIVE_ORIGINAL_DURABLE_DIR" => Some("/mnt/research".into()),
            "LIVE_ORIGINAL_MIN_HEADROOM_MB" => Some("2048".into()),
            _ => None,
        })
        .unwrap();
        let r = c.live.record.unwrap();
        assert_eq!(r.archive, c.archive, "one store: the archive replay reads");
        assert_eq!(r.keep_days, 7);
        assert_eq!(r.original.keep_trading_dates, 10);
        assert_eq!(
            r.original.durable_dir,
            Some(std::path::PathBuf::from("/mnt/research"))
        );
        assert_eq!(r.original.min_headroom_bytes, 2048 * 1024 * 1024);
        // Defaults: five trading dates, no durable store (nothing past the window released).
        let d = ProviderConfig::from_lookup(|_| None)
            .unwrap()
            .live
            .record
            .unwrap();
        assert_eq!(d.original.keep_trading_dates, 5);
        assert_eq!(d.original.durable_dir, None);
        // Fewer than five completed trading dates is refused, not silently raised.
        for bad in ["0", "4", "-1"] {
            assert!(
                ProviderConfig::from_lookup(|k| (k == "LIVE_ORIGINAL_DAYS").then(|| bad.into()))
                    .is_err()
            );
        }
        let off = ProviderConfig::from_lookup(|k| (k == "LIVE_RECORD").then(|| "0".into()));
        assert_eq!(off.unwrap().live.record, None);
        assert!(
            ProviderConfig::from_lookup(|k| (k == "LIVE_RECORD_DAYS").then(|| "1".into())).is_err()
        );
    }
}
