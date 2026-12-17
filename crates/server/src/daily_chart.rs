//! The `1d` and `1w` charts (owner, 2026-12-05: "add daily and weekly time frames").
//!
//! The engine keeps one trading date of candles, so these two timeframes are built here, outside
//! it, from two sources (the aggregation itself is chart_engine::daily, which also states the
//! session convention: regular-hours prices, whole-day volume):
//!
//! - **Earlier dates**: the provider's raw daily bars the archive already keeps
//!   (`$ARCHIVE_ROOT/daily-bars/raw/<date>.json`, written nightly by `swimport maintain`; the VPS
//!   holds every date since 2023-07-14 with `DAILY_BARS_KEEP_DAYS=0`). Nothing is fetched from a
//!   provider here, ever. Put on the chart day's share basis by the splits of the corporate-actions
//!   ledger effective by that day (chart_engine::daily::adjust_for_splits), never a later one, so
//!   a replay shows prices as they were quoted then.
//! - **The chart's own day** (today live, the replay day on the practice page): from the engine's
//!   own intraday candles, so the bar moves with the tape and a replay holds nothing past its
//!   clock. The provider's bar of that day or any later one is never read.
//!
//! # The index (`$ARCHIVE_ROOT/chart-daily/index.bin`)
//!
//! A raw date file holds every symbol of one date (~13k symbols, ~1 MB); a chart needs one symbol
//! across every date. Reading 850 files per chart is out, and keeping every symbol's history in
//! memory is ~250 MB, so the files are transposed once into a per-symbol index on disk and a chart
//! reads its symbol's slice (~24 KB) from it:
//!
//! - **Built** on a background thread whenever the raw files changed (their names, sizes and
//!   modification times: [`fingerprint`], checked at most every [`RECHECK`]), in [`SHARDS`] passes
//!   by symbol hash so it never holds more than a quarter of the history (~60 MB); written to a
//!   temporary file and renamed. Until the first build ends a chart has today's bar only; when it
//!   ends, every connection watching a `1d`/`1w` chart takes a fresh snapshot (`OutKind::Loaded`).
//!   An older index keeps serving while a newer one builds.
//! - **Format** (little-endian): records of [`RECORD`] bytes (`i32` days from CE, `f32` o/h/l/c,
//!   `u64` volume), grouped by symbol, ascending by date; then the directory as JSON
//!   ([`Footer`]); then its length (`u64`) and [`MAGIC`]. Prices are stored as `f32` and read
//!   back rounded to $0.0001, the SIP's own tick.
//! - **Per symbol**, the slices read are cached ([`CACHE_SYMBOLS`]), raw: the splits are applied
//!   per snapshot, as they depend on the chart's day.
//!
//! # Live updates
//!
//! A `1d`/`1w` slot holds a [`DailyLease`]. Once a second (the market's broadcast tick, [`flush`])
//! the forming bar of every watched (symbol, timeframe) is rebuilt from the engine's candles and
//! broadcast as a `chart.update` when it changed, with the slot's `chart.indicators` recomputed
//! over the daily bars when someone holds studies on it. Under the core lock, but only cache reads
//! and one candle copy per watched symbol.
//!
//! # Not here
//!
//! Levels, zones, gaps, halts, LULD bands and the volume profile are intraday features: a daily
//! chart has none (crate::ws does not acquire levels or zones for it).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use chart_engine::daily::{DayBar, Split, adjust_for_splits, day_from_candles, week_of, weeks};
use chart_engine::indicators::IndicatorSpec;
use chart_engine::wire::{CandleUpdate, CandleWire, ChartUpdate};
use chart_engine::{ChartEngine, Timeframe};
use chrono::{Datelike, NaiveDate};
use market_archive::Archive;
use serde::{Deserialize, Serialize};

use crate::indicators::{ChartKey, Studies};

/// Where the index lives under `ARCHIVE_ROOT`.
pub const INDEX_DIR: &str = "chart-daily";
const INDEX_FILE: &str = "index.bin";
pub const MAGIC: &[u8; 8] = b"SWDAILY1";
/// Bytes per stored bar: `i32` day, four `f32` prices, `u64` volume.
pub const RECORD: usize = 4 + 16 + 8;
/// Passes over the raw files per build (module docs).
pub const SHARDS: u64 = 4;
/// How often a warm looks at the raw files and the ledger again.
pub const RECHECK: Duration = Duration::from_secs(60);
/// Symbols whose stored bars stay in memory.
pub const CACHE_SYMBOLS: usize = 512;
/// The intraday timeframes the day's own bar may be built from, preferred first: any of them
/// gives the same bar (no candle straddles a session), 5 m is the fewest candles.
const DAY_SOURCES: [Timeframe; 5] = [
    Timeframe::M5,
    Timeframe::M1,
    Timeframe::S30,
    Timeframe::S15,
    Timeframe::S10,
];

#[derive(Serialize, Deserialize)]
struct Footer {
    schema: u32,
    fingerprint: String,
    dates: usize,
    first: Option<NaiveDate>,
    last: Option<NaiveDate>,
    /// `[symbol, first record, records]`, ascending by symbol within each shard.
    symbols: Vec<(String, u64, u32)>,
}

struct IndexFile {
    path: PathBuf,
    fingerprint: String,
    dir: HashMap<String, (u64, u32)>,
}

#[derive(Default)]
struct StoreState {
    index: Option<Arc<IndexFile>>,
    /// The fingerprint being built, while a build runs.
    building: Option<String>,
    checked: Option<Instant>,
    splits: Arc<HashMap<String, Vec<Split>>>,
    ledger_stamp: Option<(u64, Option<SystemTime>)>,
    bars: HashMap<String, Arc<Vec<DayBar>>>,
    order: VecDeque<String>,
    /// `1d`/`1w` slots per (symbol, timeframe) and the forming bar each was last sent.
    watch: HashMap<(String, Timeframe), (usize, Option<CandleWire>)>,
    /// The studies of the slots on a daily chart key (one entry per lease).
    studies: HashMap<ChartKey, Vec<Studies>>,
}

/// One archive's daily history (module docs).
pub struct Store {
    archive: Archive,
    state: Mutex<StoreState>,
}

static STORES: LazyLock<Mutex<HashMap<PathBuf, Arc<Store>>>> = LazyLock::new(Mutex::default);

/// The store of `archive`, shared by every market of the process reading it.
pub fn store(archive: &Archive) -> Arc<Store> {
    STORES
        .lock()
        .expect("daily stores")
        .entry(archive.root().to_path_buf())
        .or_insert_with(|| {
            Arc::new(Store {
                archive: archive.clone(),
                state: Mutex::new(StoreState::default()),
            })
        })
        .clone()
}

fn index_path(archive: &Archive) -> PathBuf {
    archive.root().join(INDEX_DIR).join(INDEX_FILE)
}

/// The raw files' identity: every name, size and modification time, hashed. Cheap (a directory
/// listing), so a warm can ask it every [`RECHECK`].
pub fn fingerprint(archive: &Archive) -> String {
    use sha2::Digest as _;
    let dir = archive.daily_bars_dir().join("raw");
    let mut rows: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    name.ends_with(".json").then_some(())?;
                    let m = e.metadata().ok()?;
                    let t = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos());
                    Some(format!("{name}:{}:{t}", m.len()))
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_unstable();
    let mut h = sha2::Sha256::new();
    for r in &rows {
        h.update(r.as_bytes());
        h.update(b"\n");
    }
    format!("{}:{:x}", rows.len(), h.finalize())
}

fn shard_of(symbol: &str) -> u64 {
    // FNV-1a: stable across runs and builds, unlike the std hasher.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in symbol.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h % SHARDS
}

#[derive(Deserialize)]
struct SlimBar {
    o: Option<f64>,
    h: Option<f64>,
    l: Option<f64>,
    c: f64,
    v: Option<u64>,
}

/// Just what the index needs of a raw date file (`market_archive::RawDayBars`); the rest is
/// skipped unparsed.
#[derive(Deserialize)]
struct SlimDay<'a> {
    schema: u32,
    date: NaiveDate,
    adjustment: market_archive::Adjustment,
    #[serde(borrow)]
    bars: HashMap<&'a str, SlimBar>,
}

fn encode(day: NaiveDate, b: &SlimBar, out: &mut Vec<u8>) {
    let c = b.c;
    let (o, h, l) = (b.o.unwrap_or(c), b.h.unwrap_or(c), b.l.unwrap_or(c));
    out.extend_from_slice(&day.num_days_from_ce().to_le_bytes());
    for p in [o, h, l, c] {
        out.extend_from_slice(&(p as f32).to_le_bytes());
    }
    out.extend_from_slice(&b.v.unwrap_or(0).to_le_bytes());
}

fn price(b: &[u8]) -> f64 {
    let x = f32::from_le_bytes(b.try_into().expect("4 bytes")) as f64;
    (x * 10_000.0).round() / 10_000.0
}

fn decode(rec: &[u8]) -> Option<DayBar> {
    let day = i32::from_le_bytes(rec[0..4].try_into().ok()?);
    Some(DayBar {
        date: NaiveDate::from_num_days_from_ce_opt(day)?,
        o: price(&rec[4..8]),
        h: price(&rec[8..12]),
        l: price(&rec[12..16]),
        c: price(&rec[16..20]),
        v: u64::from_le_bytes(rec[20..28].try_into().ok()?),
        n: 0,
    })
}

/// Builds the index of `archive`'s raw daily bars into `path` (module docs). Unreadable or
/// foreign files are skipped with a warning; a bar with no positive close is not stored.
pub fn build_index(archive: &Archive, fingerprint: &str, path: &Path) -> std::io::Result<()> {
    let dates = archive.raw_bar_dates().unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("bin.tmp");
    let mut out = BufWriter::new(File::create(&tmp)?);
    let mut symbols: Vec<(String, u64, u32)> = Vec::new();
    let mut next: u64 = 0;
    let mut bad: HashSet<NaiveDate> = HashSet::new();
    for shard in 0..SHARDS {
        let mut by: HashMap<String, Vec<u8>> = HashMap::new();
        for d in &dates {
            if bad.contains(d) {
                continue;
            }
            let p = archive.raw_bars_path(*d);
            let bytes = match std::fs::read(&p) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(date = %d, error = %e, "daily chart index: raw bars unreadable, left out");
                    bad.insert(*d);
                    continue;
                }
            };
            let day: SlimDay = match serde_json::from_slice(&bytes) {
                Ok(x) => x,
                Err(e) => {
                    tracing::warn!(date = %d, error = %e, "daily chart index: raw bars unparsable, left out");
                    bad.insert(*d);
                    continue;
                }
            };
            if day.schema != market_archive::daily_bars::DAILY_BARS_SCHEMA
                || day.date != *d
                || day.adjustment != market_archive::Adjustment::Raw
            {
                tracing::warn!(date = %d, "daily chart index: not a raw bars file of its date, left out");
                bad.insert(*d);
                continue;
            }
            for (s, b) in &day.bars {
                if shard_of(s) != shard || !(b.c.is_finite() && b.c > 0.0) {
                    continue;
                }
                encode(*d, b, by.entry((*s).to_string()).or_default());
            }
        }
        let mut names: Vec<String> = by.keys().cloned().collect();
        names.sort_unstable();
        for s in names {
            let recs = &by[&s];
            out.write_all(recs)?;
            let n = (recs.len() / RECORD) as u32;
            symbols.push((s, next, n));
            next += u64::from(n);
        }
    }
    let good: Vec<NaiveDate> = dates.iter().filter(|d| !bad.contains(d)).copied().collect();
    let footer = serde_json::to_vec(&Footer {
        schema: 1,
        fingerprint: fingerprint.to_string(),
        dates: good.len(),
        first: good.first().copied(),
        last: good.last().copied(),
        symbols,
    })?;
    out.write_all(&footer)?;
    out.write_all(&(footer.len() as u64).to_le_bytes())?;
    out.write_all(MAGIC)?;
    let f = out.into_inner().map_err(|e| e.into_error())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

fn open_index(path: &Path) -> std::io::Result<IndexFile> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if len < 16 {
        return Err(bad("too short"));
    }
    let mut tail = [0u8; 16];
    f.seek(SeekFrom::Start(len - 16))?;
    f.read_exact(&mut tail)?;
    if &tail[8..] != MAGIC {
        return Err(bad("not a daily chart index"));
    }
    let n = u64::from_le_bytes(tail[..8].try_into().expect("8 bytes"));
    if n > len - 16 {
        return Err(bad("footer length"));
    }
    let mut buf = vec![0u8; n as usize];
    f.seek(SeekFrom::Start(len - 16 - n))?;
    f.read_exact(&mut buf)?;
    let footer: Footer = serde_json::from_slice(&buf).map_err(|e| bad(&e.to_string()))?;
    if footer.schema != 1 {
        return Err(bad("schema"));
    }
    Ok(IndexFile {
        path: path.to_path_buf(),
        fingerprint: footer.fingerprint,
        dir: footer
            .symbols
            .into_iter()
            .map(|(s, at, n)| (s, (at, n)))
            .collect(),
    })
}

fn read_symbol(index: &IndexFile, symbol: &str) -> std::io::Result<Vec<DayBar>> {
    let Some(&(at, n)) = index.dir.get(symbol) else {
        return Ok(Vec::new());
    };
    let mut f = File::open(&index.path)?;
    f.seek(SeekFrom::Start(at * RECORD as u64))?;
    let mut buf = vec![0u8; n as usize * RECORD];
    f.read_exact(&mut buf)?;
    Ok(buf
        .as_chunks::<RECORD>()
        .0
        .iter()
        .filter_map(|r| decode(r))
        .collect())
}

fn load_splits(archive: &Archive) -> HashMap<String, Vec<Split>> {
    let mut out: HashMap<String, Vec<Split>> = HashMap::new();
    match archive.read_action_ledger() {
        Ok(l) => {
            for s in market_archive::splits_from_ledger(&l) {
                out.entry(s.symbol).or_default().push(Split {
                    effective: s.effective,
                    factor: s.factor,
                });
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "daily chart: corporate-actions ledger unreadable; bars are raw")
        }
    }
    for v in out.values_mut() {
        v.sort_by_key(|s| s.effective);
        v.dedup_by_key(|s| s.effective);
    }
    out
}

fn ledger_stamp(archive: &Archive) -> Option<(u64, Option<SystemTime>)> {
    let m = std::fs::metadata(archive.corporate_actions_root().join("ledger.json")).ok()?;
    Some((m.len(), m.modified().ok()))
}

impl Store {
    /// Makes `symbol`'s stored bars available to [`Store::days`]: opens or (re)builds the index
    /// when due and reads the symbol's slice. Blocking (file reads): never under the core lock.
    /// `on_built` runs once a background build has finished and been adopted.
    pub fn warm(self: &Arc<Self>, symbol: &str, on_built: impl FnOnce() + Send + 'static) {
        let due = {
            let s = self.state.lock().expect("daily store");
            s.checked.is_none_or(|t| t.elapsed() >= RECHECK)
        };
        if due {
            self.refresh(on_built);
        }
        let index = {
            let s = self.state.lock().expect("daily store");
            if s.bars.contains_key(symbol) {
                return;
            }
            s.index.clone()
        };
        let Some(index) = index else { return };
        let bars = read_symbol(&index, symbol).unwrap_or_else(|e| {
            tracing::warn!(symbol, error = %e, "daily chart index unreadable");
            Vec::new()
        });
        let mut s = self.state.lock().expect("daily store");
        if s.index.as_ref().is_some_and(|i| Arc::ptr_eq(i, &index))
            && s.bars.insert(symbol.to_string(), Arc::new(bars)).is_none()
        {
            s.order.push_back(symbol.to_string());
            while s.order.len() > CACHE_SYMBOLS {
                if let Some(old) = s.order.pop_front() {
                    s.bars.remove(&old);
                }
            }
        }
    }

    fn refresh(self: &Arc<Self>, on_built: impl FnOnce() + Send + 'static) {
        let path = index_path(&self.archive);
        let fp = fingerprint(&self.archive);
        let stamp = ledger_stamp(&self.archive);
        let (need_open, need_build, need_splits) = {
            let mut s = self.state.lock().expect("daily store");
            s.checked = Some(Instant::now());
            let current = s.index.as_ref().is_some_and(|i| i.fingerprint == fp);
            (
                s.index.is_none(),
                !current && s.building.as_deref() != Some(fp.as_str()),
                s.ledger_stamp != stamp || s.splits.is_empty() && stamp.is_some(),
            )
        };
        if need_splits {
            let splits = Arc::new(load_splits(&self.archive));
            let mut s = self.state.lock().expect("daily store");
            s.splits = splits;
            s.ledger_stamp = stamp;
        }
        let mut current = false;
        if need_open && let Ok(ix) = open_index(&path) {
            current = ix.fingerprint == fp;
            let mut s = self.state.lock().expect("daily store");
            if s.index.is_none() {
                s.index = Some(Arc::new(ix));
            }
        }
        if !need_build || current || fp.starts_with("0:") {
            return;
        }
        {
            let mut s = self.state.lock().expect("daily store");
            if s.building.is_some() {
                return;
            }
            s.building = Some(fp.clone());
        }
        let store = self.clone();
        let spawned = std::thread::Builder::new()
            .name("daily-chart-index".into())
            .spawn(move || {
                let started = Instant::now();
                let r = build_index(&store.archive, &fp, &path).and_then(|_| open_index(&path));
                let mut s = store.state.lock().expect("daily store");
                s.building = None;
                match r {
                    Ok(ix) => {
                        tracing::info!(
                            symbols = ix.dir.len(),
                            ms = started.elapsed().as_millis() as u64,
                            "daily chart index built"
                        );
                        s.index = Some(Arc::new(ix));
                        s.bars.clear();
                        s.order.clear();
                        drop(s);
                        on_built();
                    }
                    Err(e) => tracing::warn!(error = %e, "daily chart index build failed"),
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "daily chart index: no build thread");
            self.state.lock().expect("daily store").building = None;
        }
    }

    /// The symbols with a `1d`/`1w` slot.
    fn watched_symbols(&self) -> Vec<String> {
        let s = self.state.lock().expect("daily store");
        let mut v: Vec<String> = s.watch.keys().map(|(sym, _)| sym.clone()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// `symbol`'s days before `today`, on `today`'s share basis, from the cache only (empty when
    /// not warmed or not in the index).
    pub fn days(&self, symbol: &str, today: NaiveDate) -> Vec<DayBar> {
        let (bars, splits) = {
            let s = self.state.lock().expect("daily store");
            (s.bars.get(symbol).cloned(), s.splits.get(symbol).cloned())
        };
        let mut out: Vec<DayBar> = bars
            .map(|b| b.iter().filter(|d| d.date < today).copied().collect())
            .unwrap_or_default();
        if let Some(sp) = splits {
            adjust_for_splits(&mut out, &sp, today);
        }
        out
    }

    pub fn acquire(&self, symbol: &str, tf: Timeframe) {
        let mut s = self.state.lock().expect("daily store");
        s.watch.entry((symbol.to_string(), tf)).or_default().0 += 1;
    }

    pub fn release(&self, symbol: &str, tf: Timeframe) {
        let mut s = self.state.lock().expect("daily store");
        let k = (symbol.to_string(), tf);
        if let Some(e) = s.watch.get_mut(&k) {
            e.0 = e.0.saturating_sub(1);
            if e.0 == 0 {
                s.watch.remove(&k);
            }
        }
    }

    pub fn studies_acquire(&self, st: &Studies) {
        let mut s = self.state.lock().expect("daily store");
        s.studies
            .entry(st.chart.clone())
            .or_default()
            .push(st.clone());
    }

    pub fn studies_release(&self, st: &Studies) {
        let mut s = self.state.lock().expect("daily store");
        if let Some(v) = s.studies.get_mut(&st.chart) {
            let keys: Vec<String> = st.specs.iter().map(IndicatorSpec::key).collect();
            if let Some(i) = v.iter().position(|x| {
                x.specs
                    .iter()
                    .map(IndicatorSpec::key)
                    .eq(keys.iter().cloned())
            }) {
                v.swap_remove(i);
            }
            if v.is_empty() {
                s.studies.remove(&st.chart);
            }
        }
    }
}

/// The day's own bar from the engine's candles of `symbol` (chart_engine::daily).
pub fn today_bar(engine: &ChartEngine, symbol: &str, today: NaiveDate) -> Option<DayBar> {
    let tfs = &engine.config().timeframes;
    let tf = DAY_SOURCES.into_iter().find(|t| tfs.contains(t))?;
    let snap = engine.snapshot(symbol, tf, None)?;
    day_from_candles(today, &snap.candles)
}

/// The `1d` or `1w` candles of `symbol` as of `today` (module docs): stored days before it plus
/// the engine's day, the last one (or its week) still forming.
pub fn candles(
    store: Option<&Store>,
    engine: &ChartEngine,
    symbol: &str,
    tf: Timeframe,
    today: NaiveDate,
) -> Vec<CandleWire> {
    let mut days = store.map(|s| s.days(symbol, today)).unwrap_or_default();
    if let Some(b) = today_bar(engine, symbol, today) {
        days.push(b);
    }
    match tf {
        Timeframe::W1 => {
            let this_week = week_of(today);
            weeks(&days)
                .iter()
                .map(|w| chart_engine::daily::wire(w, week_of(w.date) == this_week))
                .collect()
        }
        _ => days
            .iter()
            .map(|d| chart_engine::daily::wire(d, d.date == today))
            .collect(),
    }
}

/// `chart.indicators` over daily candles: every bar is its date's regular session.
pub fn indicators_frame(studies: &Studies, candles: &[CandleWire]) -> String {
    crate::indicators::bars_snapshot(
        &studies.chart,
        candles,
        &studies.specs,
        studies.limit,
        studies.compact,
    )
}

/// The union of the studies held on `key`, if any.
fn studies_on(store: &Store, key: &ChartKey) -> Option<Studies> {
    let s = store.state.lock().expect("daily store");
    let held = s.studies.get(key)?;
    Some(Studies::union(key.clone(), held.iter()))
}

/// One second's live frames (module docs): per watched (symbol, timeframe) whose forming bar
/// changed, a `chart.update`, then the `chart.indicators` of each chart key on it with studies.
/// `today` is the market clock's trading date; call under the core lock.
pub fn flush(
    store: &Store,
    engine: &ChartEngine,
    today: NaiveDate,
    profile_bin: f64,
) -> Vec<Frame> {
    let mut out = Vec::new();
    let watched: Vec<(String, Timeframe)> = {
        let s = store.state.lock().expect("daily store");
        s.watch.keys().cloned().collect()
    };
    for (symbol, tf) in watched {
        let all = candles(Some(store), engine, &symbol, tf, today);
        let Some(last) = all.last().filter(|c| !c.is_final).cloned() else {
            continue;
        };
        {
            let mut s = store.state.lock().expect("daily store");
            let Some(e) = s.watch.get_mut(&(symbol.clone(), tf)) else {
                continue;
            };
            if e.1.as_ref() == Some(&last) {
                continue;
            }
            e.1 = Some(last.clone());
        }
        let update = ChartUpdate::Candle(CandleUpdate {
            symbol: symbol.clone(),
            timeframe: tf,
            session: format!("{today}/regular"),
            candle: last,
            profile_bin,
            profile: Vec::new(),
            derived: None,
        });
        let json = serde_json::to_string(&update).expect("wire types serialize");
        out.push(Frame::Candle {
            symbol: symbol.clone(),
            tf,
            update: Box::new(update),
            json,
        });
        for rth in [false, true] {
            let key = ChartKey {
                symbol: symbol.clone(),
                timeframe: tf,
                rth,
            };
            if let Some(st) = studies_on(store, &key) {
                out.push(Frame::Indicators {
                    symbol: symbol.clone(),
                    tf,
                    rth,
                    json: indicators_frame(&st, &all),
                });
            }
        }
    }
    out
}

/// What [`flush`] publishes; the market turns it into its broadcast items.
pub enum Frame {
    Candle {
        symbol: String,
        tf: Timeframe,
        update: Box<ChartUpdate>,
        json: String,
    },
    Indicators {
        symbol: String,
        tf: Timeframe,
        rth: bool,
        json: String,
    },
}

/// The symbols to resnapshot once an index build lands.
pub fn watched_symbols(store: &Store) -> Vec<String> {
    store.watched_symbols()
}

/// A `1d`/`1w` slot's hold on its chart's live bar: released when dropped.
pub struct DailyLease {
    store: Arc<Store>,
    symbol: String,
    tf: Timeframe,
}

impl DailyLease {
    pub fn new(store: Arc<Store>, symbol: &str, tf: Timeframe) -> Self {
        store.acquire(symbol, tf);
        DailyLease {
            store,
            symbol: symbol.to_string(),
            tf,
        }
    }
}

impl Drop for DailyLease {
    fn drop(&mut self) {
        self.store.release(&self.symbol, self.tf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_archive::{ArchiveConfig, BarFetch, DailyBar, RawDayBars};
    use market_events::session::et;
    use market_events::{MarketEvent, Price, Trade};

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn archive(dir: &Path) -> Archive {
        Archive::new(ArchiveConfig {
            root: dir.join("archive"),
            retention_days: 0,
            min_free_bytes: 0,
        })
    }

    fn fetch(date: NaiveDate) -> BarFetch {
        BarFetch {
            retrieved_at: chrono::Utc::now(),
            provider: "alpaca".into(),
            feed: "sip".into(),
            adjustment: market_archive::Adjustment::Raw,
            timeframe: "1Day".into(),
            from: date,
            to: date,
            symbols: 2,
            symbols_per_request: 100,
            requests: 1,
            asof: None,
            command: "test".into(),
        }
    }

    fn write_day(a: &Archive, date: &str, bars: &[(&str, f64, f64, f64, f64, u64)]) {
        let date = d(date);
        let mut day = RawDayBars::new(date, fetch(date));
        for (s, o, h, l, c, v) in bars {
            day.bars.insert(
                s.to_string(),
                DailyBar {
                    o: Some(*o),
                    h: Some(*h),
                    l: Some(*l),
                    c: *c,
                    v: Some(*v),
                    n: Some(10),
                    vw: None,
                },
            );
        }
        a.write_raw_bars(&day).unwrap();
    }

    fn warm_now(store: &Arc<Store>, symbol: &str) {
        // First warm starts the build; wait for it, then warm again to read the slice.
        let (tx, rx) = std::sync::mpsc::channel();
        store.warm(symbol, move || {
            let _ = tx.send(());
        });
        let built = rx.recv_timeout(Duration::from_secs(20)).is_ok();
        assert!(built, "index built");
        store.warm(symbol, || {});
    }

    fn trade(date: NaiveDate, h: u32, m: u32, cents: i64, size: u64, seq: u64) -> MarketEvent {
        MarketEvent::Trade(Trade::new(
            "SMPL",
            et(date, h, m, 0, 0).unwrap(),
            Price::from_cents(cents),
            size,
            seq,
        ))
    }

    #[test]
    fn the_index_round_trips_every_symbols_bars() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(tmp.path());
        write_day(
            &a,
            "2026-11-30",
            &[
                ("SMPL", 1.0, 1.5, 0.9, 1.2345, 1000),
                ("FXLO", 20.0, 21.0, 19.5, 20.5, 7),
            ],
        );
        write_day(&a, "2026-12-01", &[("SMPL", 1.2, 1.3, 1.1, 1.25, 2000)]);
        let fp = fingerprint(&a);
        let path = index_path(&a);
        build_index(&a, &fp, &path).unwrap();
        let ix = open_index(&path).unwrap();
        assert_eq!(ix.fingerprint, fp);
        let smpl = read_symbol(&ix, "SMPL").unwrap();
        assert_eq!(smpl.len(), 2);
        assert_eq!(
            (
                smpl[0].date,
                smpl[0].o,
                smpl[0].h,
                smpl[0].l,
                smpl[0].c,
                smpl[0].v
            ),
            (d("2026-11-30"), 1.0, 1.5, 0.9, 1.2345, 1000)
        );
        assert_eq!(smpl[1].date, d("2026-12-01"));
        assert_eq!(read_symbol(&ix, "FXLO").unwrap()[0].c, 20.5);
        assert!(read_symbol(&ix, "NONE").unwrap().is_empty());
        // A changed file changes the fingerprint (the warm rebuilds).
        write_day(&a, "2026-12-02", &[("SMPL", 1.25, 1.4, 1.2, 1.3, 10)]);
        assert_ne!(fingerprint(&a), fp);
    }

    #[test]
    fn the_chart_day_comes_from_the_engine_and_later_dates_never_leak() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(tmp.path());
        // A replay of 2026-12-02: the archive also has that day's and the next day's bars, which
        // the chart must not show (they describe the replay's future).
        write_day(&a, "2026-11-30", &[("SMPL", 1.0, 1.5, 0.9, 1.2, 1000)]);
        write_day(&a, "2026-12-01", &[("SMPL", 1.2, 1.3, 1.1, 1.25, 2000)]);
        write_day(&a, "2026-12-02", &[("SMPL", 1.25, 9.0, 1.2, 8.0, 99_999)]);
        write_day(&a, "2026-12-03", &[("SMPL", 8.0, 9.5, 7.0, 9.0, 99_999)]);
        let store = store(&a);
        warm_now(&store, "SMPL");
        let day = d("2026-12-02");
        let mut engine = ChartEngine::default();
        engine.apply(&trade(day, 8, 0, 140, 500, 1)); // pre-market: volume only
        engine.apply(&trade(day, 9, 31, 130, 100, 2));
        engine.apply(&trade(day, 10, 15, 150, 100, 3));
        engine.apply(&trade(day, 10, 20, 145, 100, 4)); // the replay clock is here
        let d1 = candles(Some(&store), &engine, "SMPL", Timeframe::D1, day);
        assert_eq!(d1.len(), 3);
        let last = d1.last().unwrap();
        assert_eq!(
            (last.o, last.h, last.l, last.c, last.v),
            (1.30, 1.50, 1.30, 1.45, 800)
        );
        assert!(!last.is_final && d1[1].is_final);
        assert!(
            d1.iter().all(|c| c.h < 9.0),
            "no bar of the replay day or later from the archive"
        );
        // Weekly: Mon 11-30 + Tue 12-01 + the replay day, one forming week.
        let w1 = candles(Some(&store), &engine, "SMPL", Timeframe::W1, day);
        assert_eq!(w1.len(), 1);
        assert_eq!(
            (w1[0].o, w1[0].h, w1[0].l, w1[0].c, w1[0].v),
            (1.0, 1.5, 0.9, 1.45, 1000 + 2000 + 800)
        );
        assert_eq!(w1[0].t_ns, et(d("2026-11-30"), 9, 30, 0, 0).unwrap().0);
        assert!(!w1[0].is_final);
    }

    #[test]
    fn splits_known_by_the_chart_day_restate_the_earlier_bars() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(tmp.path());
        write_day(
            &a,
            "2026-11-27",
            &[("SMPL", 0.10, 0.12, 0.09, 0.11, 1_000_000)],
        );
        write_day(&a, "2026-12-02", &[("SMPL", 1.0, 1.2, 0.9, 1.1, 50_000)]);
        let ledger: market_archive::ActionLedger = serde_json::from_value(serde_json::json!({
            "x": {"first_observed": "2026-11-25T08:30:00Z", "first_retrieval": "r.json", "versions": [[
                "2026-11-25T08:30:00Z", "r.json",
                {"id": "x", "kind": "reverse_split", "symbol": "SMPL", "new_symbol": null,
                 "alternate_symbol": null, "effective_date": "2026-12-01", "process_date": "2026-12-01",
                 "old_rate": 10.0, "new_rate": 1.0, "quality": null, "complete": true, "raw": {}}
            ]]}
        }))
        .unwrap();
        let p = a.corporate_actions_root().join("ledger.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, serde_json::to_vec(&ledger).unwrap()).unwrap();
        let store = store(&a);
        warm_now(&store, "SMPL");
        let engine = ChartEngine::default();
        let live = candles(
            Some(&store),
            &engine,
            "SMPL",
            Timeframe::D1,
            d("2026-12-03"),
        );
        assert_eq!(live.len(), 2);
        assert!(
            (live[0].c - 1.1).abs() < 1e-9 && live[0].v == 100_000,
            "{:?}",
            live[0]
        );
        assert_eq!(live[1].c, 1.1);
        // A replay of 11-30, the day before the split took effect: as quoted then.
        let replay = candles(
            Some(&store),
            &engine,
            "SMPL",
            Timeframe::D1,
            d("2026-11-30"),
        );
        assert_eq!(replay.len(), 1);
        assert_eq!(replay[0].c, 0.11);
    }

    #[test]
    fn live_frames_go_out_when_the_forming_bar_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(tmp.path());
        write_day(&a, "2026-12-01", &[("SMPL", 1.2, 1.3, 1.1, 1.25, 2000)]);
        let store = store(&a);
        warm_now(&store, "SMPL");
        let day = d("2026-12-02");
        let mut engine = ChartEngine::default();
        let lease = DailyLease::new(store.clone(), "SMPL", Timeframe::D1);
        assert!(
            flush(&store, &engine, day, 0.01).is_empty(),
            "no bar before the open"
        );
        engine.apply(&trade(day, 9, 31, 130, 100, 1));
        let f = flush(&store, &engine, day, 0.01);
        assert_eq!(f.len(), 1);
        let Frame::Candle { json, .. } = &f[0] else {
            panic!()
        };
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v["type"], "chart.update");
        assert_eq!(v["timeframe"], "1d");
        assert_eq!(v["candle"]["c"], 1.3);
        assert!(
            flush(&store, &engine, day, 0.01).is_empty(),
            "unchanged: nothing"
        );
        // Studies on the chart: the indicators ride along.
        let st = crate::indicators::parse_request(
            "SMPL",
            Timeframe::D1,
            Some(&serde_json::json!([{"id": "e", "kind": "ema", "period": 2}])),
            Some(false),
        )
        .unwrap()
        .unwrap();
        store.studies_acquire(&st);
        engine.apply(&trade(day, 10, 0, 140, 100, 2));
        let f = flush(&store, &engine, day, 0.01);
        assert_eq!(f.len(), 2);
        let Frame::Indicators { json, .. } = &f[1] else {
            panic!()
        };
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v["type"], "chart.indicators");
        assert_eq!(v["timeframe"], "1d");
        assert_eq!(v["t"].as_array().unwrap().len(), 2);
        store.studies_release(&st);
        drop(lease);
        engine.apply(&trade(day, 10, 5, 150, 100, 3));
        assert!(
            flush(&store, &engine, day, 0.01).is_empty(),
            "nobody watching"
        );
    }
}
