//! Multi-core ingest: the stock context board and the per-print boards on their own cores
//! (`INGEST_LANES`, off by default). The design, the determinism argument and the measurements
//! are in `docs/perf/multicore-ingest.md`; this is the mechanism.
//!
//! # Shape
//!
//! The ingest stays the one place that orders the market: it takes every feed item in arrival
//! order, assigns the engine `seq`, and does the chart side of a print itself (chart engine,
//! quote board, tape, chart increments, alerts offer, journal, paper broker), under the core lock
//! as before. What used to follow on the same thread now goes to two worker threads ("lanes"),
//! each owning its state outright and applying its ops strictly in `seq` order:
//!
//! - the **board lane**: the Halt watcher's pressure board, the Runners board (every detector in
//!   it), the volume shelves, rw-mp5-1 and the HOD scanner ([`BoardState`]);
//! - the **context lane**: the stock context board (Ross Panel + Detection Panel), including the
//!   detection capture that `Market::refresh_detection` used to take after every event, so the
//!   ingest never waits for it ([`ContextState`]).
//!
//! Each lane sees exactly the calls the single-threaded ingest made on its state, with the same
//! arguments, in the same order, so after any prefix of the input its state is the state the
//! single-threaded ingest had after that prefix. The one dependency between the lanes, the
//! Detection Panel's cue notices (decided on the context lane, recorded by the Runners board's
//! b-good detector and offered to the alerts task), is kept in order by the board lane waiting
//! for the context lane to pass the notice's op (its ticket, `Progress`) before it applies
//! anything later.
//!
//! # Readers
//!
//! The lane state is *checked out* of [`crate::market::Core`] while the lanes run (`Core` holds
//! inert placeholders for those fields). Every reader takes the core through `Inner::core`,
//! which first **holds** the lanes: under the core lock (so the ingest can send nothing more) it
//! posts a park marker behind the last op sent, waits until each lane has applied everything
//! before it and parked, and swaps the lanes' state back into `Core`. The reader then sees every
//! field exactly as the single-threaded ingest would have left it at that point. Releasing the
//! last hold swaps the state out again and lets the lanes go on. Holds nest (`Lanes::depth`),
//! so the ingest can run an unusual item through the single-threaded code with the lanes held
//! while readers come and go.

use std::collections::VecDeque;
use std::panic::Location;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use chart_engine::wire::LuldUpdate;
use market_archive::PrevCloses;
use market_events::MarketEvent;

use crate::context::ContextBoard;
use crate::market::{Core, Inner, Market};
use crate::quotes::Counted;

/// Ops the ingest may run ahead of a lane before it waits (backpressure, never a drop).
pub const QUEUE: usize = 1 << 16;

/// A hold waiting this long for the lanes to park is logged (once per hold) with who holds it:
/// a healthy hold waits at most for the lanes' backlog, well under a second off the open.
const HOLD_WAIT_WARN: Duration = Duration::from_secs(10);

/// Whether the live market runs its ingest on lanes (`INGEST_LANES`, off by default).
pub fn lanes_from(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// What the board lane owns while it runs.
pub(crate) struct BoardState {
    pub(crate) pressure: crate::pressure::PressureBoard,
    pub(crate) rocket: crate::rocket::RocketBoard,
    pub(crate) zones: crate::zones::ZoneBoard,
    pub(crate) mp5: crate::mp5_gate::Mp5Live,
    pub(crate) hod: crate::hod::HodScanner,
}

impl BoardState {
    fn placeholder() -> Self {
        BoardState {
            pressure: crate::pressure::PressureBoard::new(),
            rocket: crate::rocket::RocketBoard::disabled(),
            zones: crate::zones::ZoneBoard::disabled(),
            mp5: crate::mp5_gate::Mp5Live::new(),
            hod: crate::hod::HodScanner::new(),
        }
    }

    /// Exchanges this state with `core`'s fields (a check-in or a check-out: moves, no copies).
    fn swap(&mut self, core: &mut Core) {
        std::mem::swap(&mut self.pressure, &mut core.pressure);
        std::mem::swap(&mut self.rocket, &mut core.rocket);
        std::mem::swap(&mut self.zones, &mut core.zones);
        std::mem::swap(&mut self.mp5, &mut core.mp5);
        std::mem::swap(&mut self.hod, &mut core.hod);
    }
}

/// What the context lane owns while it runs.
pub(crate) struct ContextState {
    pub(crate) context: Option<ContextBoard>,
}

impl ContextState {
    fn swap(&mut self, core: &mut Core) {
        std::mem::swap(&mut self.context, &mut core.context);
    }
}

/// One print for the board lane: the calls the single-threaded ingest made on these boards for
/// it, with the chart engine's verdict.
pub(crate) enum BoardOp {
    /// A print the chart engine applied: `counted` is its tape row's verdict, `lulds` the band
    /// points it moved (applied after the print, as before).
    Trade {
        seq: u64,
        e: Arc<MarketEvent>,
        counted: Counted,
        lulds: Vec<LuldUpdate>,
        at: Instant,
    },
    /// Band points only (an event without a tape row that moved a band).
    Lulds {
        seq: u64,
        lulds: Vec<LuldUpdate>,
        at: Instant,
    },
    /// A print held back for its loading history (`crate::history::hold_unloaded`): the
    /// provisional board rows. `ask_load`: the ingest did not already request the symbol's load,
    /// so the lane asks for it when its detectors want the history.
    Held {
        seq: u64,
        e: Arc<MarketEvent>,
        ask_load: bool,
        preload: bool,
        at: Instant,
    },
}

impl BoardOp {
    fn seq(&self) -> u64 {
        match self {
            BoardOp::Trade { seq, .. } | BoardOp::Lulds { seq, .. } | BoardOp::Held { seq, .. } => {
                *seq
            }
        }
    }
}

/// One op for the context lane.
pub(crate) enum ContextOp {
    /// A print for the stock context board, with the chart engine's verdict (a held print's is
    /// the conditions-only one, as before).
    Trade {
        seq: u64,
        e: Arc<MarketEvent>,
        counted: Counted,
        closes: Arc<PrevCloses>,
        held: bool,
        rebuilding: bool,
        at: Instant,
    },
    /// A held event that is not a print the board takes: only its history-pending flag.
    Pending {
        seq: u64,
        symbol: String,
        rebuilding: bool,
    },
    /// No board call, only the detection capture `refresh_detection(false)` took after every
    /// item: sent after a hold, when a reader may have left transitions for the next item.
    Capture { seq: u64, rebuilding: bool },
    /// The context board's clock call of a clock mark or of the provider's clock
    /// (`ContextBoard::advance`, `Market::apply_advance_lanes`), then the capture.
    Advance {
        seq: u64,
        now: market_events::UnixNanos,
        rebuilding: bool,
    },
}

enum Msg<Op> {
    Op(Op),
    /// Park here; the `u64` is the last context op sent before it (the board lane applies its
    /// notices first).
    Park(Arc<Park>, u64),
}

/// One hold's rendezvous: every lane arrives, then waits to be resumed.
struct Park {
    state: Mutex<(usize, bool)>,
    cv: Condvar,
}

impl Park {
    fn new() -> Arc<Park> {
        Arc::new(Park {
            state: Mutex::new((0, false)),
            cv: Condvar::new(),
        })
    }

    fn arrive_and_wait(&self) {
        let mut g = self.state.lock().expect("park");
        g.0 += 1;
        self.cv.notify_all();
        while !g.1 {
            g = self.cv.wait(g).expect("park");
        }
    }

    fn wait_arrived(&self, n: usize, alive: &[&AtomicBool], lanes: &Lanes) {
        let started = Instant::now();
        let mut warned = false;
        let mut g = self.state.lock().expect("park");
        while g.0 < n {
            let (ng, _) = self
                .cv
                .wait_timeout(g, Duration::from_millis(50))
                .expect("park");
            g = ng;
            if g.0 < n && alive.iter().any(|a| !a.load(Ordering::SeqCst)) {
                panic!("an ingest lane died (see its panic above)");
            }
            if !warned && started.elapsed() >= HOLD_WAIT_WARN {
                // Never silent: a hold that cannot complete keeps the core lock, and with it the
                // ingest and every reader (2026-12-08). Logged from the waiting thread itself, so
                // it reaches the log even when every tokio worker is parked behind this one.
                warned = true;
                let arrived = g.0;
                drop(g);
                tracing::error!(
                    waited_ms = started.elapsed().as_millis() as u64,
                    arrived,
                    of = n,
                    lanes = %lanes.diagnostics(),
                    "ingest lanes: a hold is still waiting for the lanes to park; the core lock \
                     is held meanwhile (ingest and readers stopped): likely a lock cycle with a lane"
                );
                g = self.state.lock().expect("park");
            }
        }
    }

    fn arrived(&self) -> Option<usize> {
        self.state.try_lock().ok().map(|g| g.0)
    }

    fn resume(&self) {
        self.state.lock().expect("park").1 = true;
        self.cv.notify_all();
    }
}

/// One context op's cue notices for the board lane: `(ticket, seq, rebuilding, notices)`.
type Notices = (u64, u64, bool, Vec<crate::rocket::Notice>);

/// The context lane's progress: the ticket of the last op it finished, and its notices for the
/// board lane (each with its op's ticket, then its `seq`). The board lane waits on it (rarely
/// long: the context lane is usually ahead).
///
/// Tickets, not `seq`s: a context op's ticket is its place in the context lane's queue (1, 2,
/// 3, ... per op sent), while two context ops can share a `seq` (the provider clock has none of
/// its own and carries the last item's, as its single-threaded capture did). The board lane
/// waits for "every context op sent before mine", which only a per-op count says exactly.
struct Progress {
    done: AtomicU64,
    waiting: AtomicUsize,
    m: Mutex<VecDeque<Notices>>,
    cv: Condvar,
}

impl Progress {
    fn advance(&self, ticket: u64, notices: Option<(u64, bool, Vec<crate::rocket::Notice>)>) {
        if let Some((seq, rebuilding, n)) = notices {
            self.m
                .lock()
                .expect("progress")
                .push_back((ticket, seq, rebuilding, n));
        }
        self.done.store(ticket, Ordering::SeqCst);
        if self.waiting.load(Ordering::SeqCst) > 0 {
            let _g = self.m.lock().expect("progress");
            self.cv.notify_all();
        }
    }

    /// Waits until the context lane finished every op up to ticket `seq`, then takes its
    /// notices up to there, in order: `(seq, rebuilding, notices)` each.
    fn wait_take(
        &self,
        seq: u64,
        alive: &AtomicBool,
    ) -> Vec<(u64, bool, Vec<crate::rocket::Notice>)> {
        let mut spins = 0u32;
        while self.done.load(Ordering::SeqCst) < seq {
            if spins < 256 {
                std::hint::spin_loop();
                spins += 1;
                continue;
            }
            self.waiting.fetch_add(1, Ordering::SeqCst);
            let mut g = self.m.lock().expect("progress");
            while self.done.load(Ordering::SeqCst) < seq {
                if !alive.load(Ordering::SeqCst) {
                    panic!("the context lane died (see its panic above)");
                }
                g = self
                    .cv
                    .wait_timeout(g, Duration::from_millis(5))
                    .expect("progress")
                    .0;
            }
            drop(g);
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            break;
        }
        let mut q = self.m.lock().expect("progress");
        if q.front().is_none_or(|n| n.0 > seq) {
            return Vec::new();
        }
        let mut out = Vec::new();
        while q.front().is_some_and(|n| n.0 <= seq) {
            let (_, s, rebuilding, n) = q.pop_front().expect("checked");
            out.push((s, rebuilding, n));
        }
        out
    }
}

/// Marks its lane dead when the lane's thread ends, however (a panic unwinds through it).
struct AliveGuard(Arc<AtomicBool>);

impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The two lanes, their queues and the state they own (module docs).
pub(crate) struct Lanes {
    board_tx: SyncSender<Msg<(BoardOp, u64)>>,
    context_tx: SyncSender<Msg<(ContextOp, u64)>>,
    board: Arc<Mutex<BoardState>>,
    context: Arc<Mutex<ContextState>>,
    board_alive: Arc<AtomicBool>,
    context_alive: Arc<AtomicBool>,
    /// The ticket of the last op sent to the context lane (`Progress`: the board lane waits for
    /// it before its next op). Written under the core lock.
    context_sent: AtomicU64,
    /// Whether the context board exists (the ingest reads it without the state).
    pub(crate) context_present: AtomicBool,
    /// A hold was released since the last op the context lane saw: the next item's capture.
    pub(crate) capture_due: AtomicBool,
    /// Symbols the board lane's detectors want loaded (a held print), taken by the ingest.
    load_requests: Mutex<Vec<String>>,
    /// The park in progress while held.
    park: Mutex<Option<Arc<Park>>>,
    /// Nested holds in force (`Lanes::hold`). Only touched under the core lock; atomic only so
    /// the struct is `Sync`.
    depth: std::sync::atomic::AtomicU32,
    /// Holds that had to wait (bench and log figures).
    pub(crate) holds: AtomicU64,
    pub(crate) hold_wait_ns: AtomicU64,
    /// The context lane's progress (its `done` is the last context op it finished).
    progress: Arc<Progress>,
    /// The `seq` of the last op the board lane finished (diagnostics).
    board_done: Arc<AtomicU64>,
    /// The `seq` of the last op sent to the board lane (diagnostics). Under the core lock.
    board_sent: AtomicU64,
    /// The hold now waiting for the lanes to park, if any: where it was taken, on which thread,
    /// since when (the watchdog's and the hold's own diagnostics).
    waiter: Mutex<Option<Waiter>>,
    /// The outermost hold in force: where it was taken, when, and how long it waited for the
    /// lanes to park (for [`Lanes::sites`]). Only touched under the core lock.
    holder: Mutex<Option<(&'static Location<'static>, Instant, u64)>>,
    /// Time the ingest spent blocked in `send_*` on a full lane queue since the last
    /// [`Lanes::take_send_wait`] (the ingest's slow-event diagnostics).
    send_wait_ns: AtomicU64,
    /// Per call site, since the last [`Lanes::take_sites`]: what each place that holds the lanes
    /// costs. A hold stops the ingest for its whole length (it is under the core lock), so
    /// `held` is what the site cost the ingest, and `wait` the part spent draining the lanes.
    sites: Mutex<std::collections::HashMap<&'static Location<'static>, SiteStat>>,
}

/// One call site's holds ([`Lanes::take_sites`]).
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct SiteStat {
    pub(crate) holds: u64,
    /// Waiting for the lanes to park, ns.
    pub(crate) wait_ns: u64,
    /// From the hold to its release (wait included), ns.
    pub(crate) held_ns: u64,
    pub(crate) max_held_ns: u64,
}

/// A hold in progress (see [`Lanes::diagnostics`]).
struct Waiter {
    at: &'static Location<'static>,
    thread: String,
    since: Instant,
}

impl Lanes {
    /// Starts both lanes and checks the board and context state out of `core` (the caller holds
    /// the core lock; the market has no lanes yet).
    pub(crate) fn start(market: &Market, core: &mut Core) -> Lanes {
        let weak = Arc::downgrade(&market.0);
        let (btx, brx) = sync_channel::<Msg<(BoardOp, u64)>>(QUEUE);
        let (ctx, crx) = sync_channel::<Msg<(ContextOp, u64)>>(QUEUE);
        let board = Arc::new(Mutex::new(BoardState::placeholder()));
        let context = Arc::new(Mutex::new(ContextState { context: None }));
        let progress = Arc::new(Progress {
            done: AtomicU64::new(0),
            waiting: AtomicUsize::new(0),
            m: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
        });
        let board_alive = Arc::new(AtomicBool::new(true));
        let context_alive = Arc::new(AtomicBool::new(true));
        let board_done = Arc::new(AtomicU64::new(core.seq));
        let lanes = Lanes {
            board_tx: btx,
            context_tx: ctx,
            board: board.clone(),
            context: context.clone(),
            board_alive: board_alive.clone(),
            context_alive: context_alive.clone(),
            context_sent: AtomicU64::new(0),
            context_present: AtomicBool::new(false),
            capture_due: AtomicBool::new(false),
            load_requests: Mutex::new(Vec::new()),
            park: Mutex::new(None),
            depth: std::sync::atomic::AtomicU32::new(0),
            holds: AtomicU64::new(0),
            hold_wait_ns: AtomicU64::new(0),
            progress: progress.clone(),
            board_done: board_done.clone(),
            board_sent: AtomicU64::new(core.seq),
            waiter: Mutex::new(None),
            holder: Mutex::new(None),
            send_wait_ns: AtomicU64::new(0),
            sites: Mutex::new(std::collections::HashMap::new()),
        };
        lanes.check_out(core);
        {
            let (w, p, ca) = (weak.clone(), progress.clone(), context_alive.clone());
            std::thread::Builder::new()
                .name("ingest-boards".into())
                .spawn(move || board_lane(brx, board, w, p, board_alive, ca, board_done))
                .expect("the board lane starts");
        }
        std::thread::Builder::new()
            .name("ingest-context".into())
            .spawn(move || context_lane(crx, context, weak, progress, context_alive))
            .expect("the context lane starts");
        lanes
    }

    fn check_out(&self, core: &mut Core) {
        self.board.lock().expect("board lane").swap(core);
        let mut c = self.context.lock().expect("context lane");
        c.swap(core);
        self.context_present
            .store(c.context.is_some(), Ordering::Relaxed);
    }

    /// Takes a hold (module docs). The caller holds the core lock; `at` is where its caller
    /// took the core (diagnostics).
    pub(crate) fn hold(&self, core: &mut Core, at: &'static Location<'static>) {
        if self.depth.load(Ordering::Relaxed) == 0 {
            let started = Instant::now();
            let park = Park::new();
            let before = self.context_sent.load(Ordering::Relaxed);
            *self.waiter.lock().expect("hold waiter") = Some(Waiter {
                at,
                thread: std::thread::current()
                    .name()
                    .unwrap_or("unnamed")
                    .to_string(),
                since: started,
            });
            *self.park.lock().expect("park slot") = Some(park.clone());
            let _ = self.board_tx.send(Msg::Park(park.clone(), before));
            let _ = self.context_tx.send(Msg::Park(park.clone(), before));
            park.wait_arrived(2, &[&self.board_alive, &self.context_alive], self);
            *self.waiter.lock().expect("hold waiter") = None;
            // Both lanes are parked and hold no state lock.
            self.board.lock().expect("board lane").swap(core);
            self.context.lock().expect("context lane").swap(core);
            // The park stays in its slot (set above) for `release` to resume.
            drop(park);
            let waited = started.elapsed().as_nanos() as u64;
            self.holds.fetch_add(1, Ordering::Relaxed);
            self.hold_wait_ns.fetch_add(waited, Ordering::Relaxed);
            *self.holder.lock().expect("hold holder") = Some((at, started, waited));
        }
        self.depth.fetch_add(1, Ordering::Relaxed);
    }

    /// Releases a hold; the last one checks the state out again and resumes the lanes. The
    /// caller holds the core lock.
    pub(crate) fn release(&self, core: &mut Core) {
        if self.depth.fetch_sub(1, Ordering::Relaxed) == 1 {
            if let Some((at, since, waited)) = self.holder.lock().expect("hold holder").take() {
                let held = since.elapsed().as_nanos() as u64;
                let mut sites = self.sites.lock().expect("hold sites");
                let st = sites.entry(at).or_default();
                st.holds += 1;
                st.wait_ns += waited;
                st.held_ns += held;
                st.max_held_ns = st.max_held_ns.max(held);
            }
            self.check_out(core);
            self.capture_due.store(true, Ordering::Relaxed);
            if let Some(p) = self.park.lock().expect("park slot").take() {
                p.resume();
            }
        }
    }

    /// Sends a board op. Under the core lock (its order is the ingest's).
    pub(crate) fn send_board(&self, op: BoardOp) {
        // The notices of every context op sent before this one must be applied first.
        let before = self.context_sent.load(Ordering::Relaxed);
        let seq = op.seq();
        if !self.send_timed(&self.board_tx, Msg::Op((op, before))) {
            panic!("the board lane died (see its panic above)");
        }
        self.board_sent.store(seq, Ordering::Relaxed);
    }

    /// Sends a context op. Under the core lock (which also makes the ticket count race-free).
    pub(crate) fn send_context(&self, op: ContextOp) {
        let ticket = self.context_sent.load(Ordering::Relaxed) + 1;
        self.capture_due.store(false, Ordering::Relaxed);
        if !self.send_timed(&self.context_tx, Msg::Op((op, ticket))) {
            panic!("the context lane died (see its panic above)");
        }
        self.context_sent.store(ticket, Ordering::Relaxed);
    }

    /// Sends, timing the wait when the queue is full. False when the lane is gone.
    fn send_timed<T>(&self, tx: &SyncSender<T>, m: T) -> bool {
        match tx.try_send(m) {
            Ok(()) => true,
            Err(std::sync::mpsc::TrySendError::Full(m)) => {
                let started = Instant::now();
                let ok = tx.send(m).is_ok();
                self.send_wait_ns
                    .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
                ok
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => false,
        }
    }

    /// The ingest's wait on full lane queues since the last call.
    pub(crate) fn take_send_wait(&self) -> Duration {
        Duration::from_nanos(self.send_wait_ns.swap(0, Ordering::Relaxed))
    }

    /// The minute's holds (`ingest lanes holds`): how many readers parked the lanes and how
    /// long they waited for them, i.e. what the lanes cost the readers. Nothing without holds.
    pub(crate) fn log_minute(&self) {
        let n = self.holds.swap(0, Ordering::Relaxed);
        let ns = self.hold_wait_ns.swap(0, Ordering::Relaxed);
        let sites = self.take_sites();
        if n > 0 {
            tracing::info!(
                holds = n,
                wait_ms = ns as f64 / 1e6,
                mean_wait_ms = ns as f64 / 1e6 / n as f64,
                // The costliest call sites (by time held, i.e. time the ingest stood still).
                sites = %site_summary(&sites, 6),
                "ingest lanes holds (last minute)"
            );
        }
    }

    /// Every call site's holds since the last call, costliest (time held) first.
    pub(crate) fn take_sites(&self) -> Vec<(&'static Location<'static>, SiteStat)> {
        let mut v: Vec<_> = std::mem::take(&mut *self.sites.lock().expect("hold sites"))
            .into_iter()
            .collect();
        v.sort_by_key(|(_, s)| std::cmp::Reverse(s.held_ns));
        v
    }

    /// What the lanes are doing, for a stall report (`crate::watchdog`, a hold's own warning):
    /// how far each lane is behind what was sent to it, whether it is alive, and the hold now
    /// waiting for them, if any (where its caller took the core, on which thread, for how
    /// long). Lock-free or `try_lock` only: it is called exactly when something is stuck.
    pub(crate) fn diagnostics(&self) -> serde_json::Value {
        let waiter = match self.waiter.try_lock() {
            Ok(g) => g.as_ref().map_or(serde_json::Value::Null, |w| {
                serde_json::json!({
                    "at": format!("{}:{}", w.at.file(), w.at.line()),
                    "thread": w.thread,
                    "waiting_ms": w.since.elapsed().as_millis() as u64,
                })
            }),
            Err(_) => serde_json::Value::String("busy".into()),
        };
        let arrived = self
            .park
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|p| p.arrived()));
        serde_json::json!({
            "depth": self.depth.load(Ordering::Relaxed),
            "board": {
                "sent": self.board_sent.load(Ordering::Relaxed),
                "done": self.board_done.load(Ordering::Relaxed),
                "alive": self.board_alive.load(Ordering::SeqCst),
            },
            "context": {
                "sent": self.context_sent.load(Ordering::Relaxed),
                "done": self.progress.done.load(Ordering::SeqCst),
                "alive": self.context_alive.load(Ordering::SeqCst),
            },
            "hold_waiting": waiter,
            "park_arrived": arrived,
        })
    }

    /// How long the hold now waiting for the lanes has waited, if one is.
    pub(crate) fn hold_waiting(&self) -> Option<Duration> {
        self.waiter
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().map(|w| w.since.elapsed()))
    }

    /// Symbols the board lane asked to have loaded since the last call.
    pub(crate) fn take_load_requests(&self) -> Vec<String> {
        let mut g = self.load_requests.lock().expect("load requests");
        if g.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut *g)
        }
    }
}

/// `file:line n=.. held=..ms max=..ms wait=..ms; ...` for the first `top` sites.
pub(crate) fn site_summary(sites: &[(&'static Location<'static>, SiteStat)], top: usize) -> String {
    sites
        .iter()
        .take(top)
        .map(|(at, s)| {
            let file = at.file().rsplit(['/', '\\']).next().unwrap_or(at.file());
            format!(
                "{file}:{} n={} held={:.0}ms max={:.1}ms wait={:.0}ms",
                at.line(),
                s.holds,
                s.held_ns as f64 / 1e6,
                s.max_held_ns as f64 / 1e6,
                s.wait_ns as f64 / 1e6
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Runs a lane: applies ops in order, in batches under one hold of its state lock, and parks
/// where a hold asks it to (dropping the state lock so the holder can check it in).
fn run_lane<S, Op>(
    rx: Receiver<Msg<Op>>,
    state: Arc<Mutex<S>>,
    mut apply: impl FnMut(&mut S, Op),
    mut before_park: impl FnMut(&mut S, u64),
) {
    while let Ok(first) = rx.recv() {
        let mut st = state.lock().expect("lane state");
        let mut next = Some(first);
        while let Some(m) = next.take() {
            match m {
                Msg::Op(op) => apply(&mut st, op),
                Msg::Park(p, before) => {
                    before_park(&mut st, before);
                    drop(st);
                    p.arrive_and_wait();
                    st = state.lock().expect("lane state");
                }
            }
            next = rx.try_recv().ok();
        }
    }
}

fn board_lane(
    rx: Receiver<Msg<(BoardOp, u64)>>,
    state: Arc<Mutex<BoardState>>,
    market: Weak<Inner>,
    progress: Arc<Progress>,
    alive: Arc<AtomicBool>,
    context_alive: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
) {
    let _alive = AliveGuard(alive);
    // The last context op the board lane has applied the notices of.
    let through = std::cell::Cell::new(0u64);
    let last_seq = std::cell::Cell::new(0u64);
    let notices = |st: &mut BoardState, upto: u64| {
        for (seq, rebuilding, n) in progress.wait_take(upto, &context_alive) {
            if let Some(inner) = market.upgrade() {
                Market(inner).offer_notices_from_lane(&mut st.rocket, seq, rebuilding, n);
            }
        }
    };
    run_lane(
        rx,
        state,
        |st, (op, before)| {
            if before > through.get() {
                notices(st, before);
                through.set(before);
            }
            // The ingest's order, which is the whole determinism argument.
            debug_assert!(op.seq() > last_seq.get(), "board ops out of order");
            last_seq.set(op.seq());
            let seq = op.seq();
            let at = match op {
                BoardOp::Trade {
                    e,
                    counted,
                    lulds,
                    at,
                    ..
                } => {
                    if let MarketEvent::Trade(t) = &*e {
                        st.pressure.apply_trade(t, counted);
                        st.rocket.apply_trade(t, counted);
                        st.zones.apply_trade(t, counted);
                        st.mp5.apply_trade(t, counted);
                        st.hod.apply_trade(t, counted);
                    }
                    for l in &lulds {
                        st.pressure.apply_luld(&l.symbol, &l.point);
                    }
                    at
                }
                BoardOp::Lulds { lulds, at, .. } => {
                    for l in &lulds {
                        st.pressure.apply_luld(&l.symbol, &l.point);
                    }
                    at
                }
                BoardOp::Held {
                    e,
                    ask_load,
                    preload,
                    at,
                    ..
                } => {
                    if let MarketEvent::Trade(t) = &*e {
                        let counted = Counted::from_effect(t);
                        if ask_load
                            && (st.rocket.burst_wants_history(t)
                                || (preload && st.zones.wants_history(t)))
                            && let Some(inner) = market.upgrade()
                            && let Some(l) = inner.lanes.get()
                        {
                            l.load_requests
                                .lock()
                                .expect("load requests")
                                .push(t.symbol.clone());
                        }
                        st.pressure.apply_trade(t, counted);
                        st.rocket.apply_unrestored_trade(t, counted);
                    }
                    at
                }
            };
            done.store(seq, Ordering::Relaxed);
            if let Some(inner) = market.upgrade() {
                inner
                    .latency
                    .board_lane
                    .record(at.elapsed().as_nanos() as i64);
            }
        },
        |st, before| {
            // Every context op sent before the park: its notices land before the reader looks.
            if before > through.get() {
                notices(st, before);
                through.set(before);
            }
        },
    );
}

fn context_lane(
    rx: Receiver<Msg<(ContextOp, u64)>>,
    state: Arc<Mutex<ContextState>>,
    market: Weak<Inner>,
    progress: Arc<Progress>,
    alive: Arc<AtomicBool>,
) {
    let _alive = AliveGuard(alive);
    run_lane(
        rx,
        state,
        |st, (op, ticket)| {
            let (seq, rebuilding, at) = match &op {
                ContextOp::Trade {
                    seq,
                    rebuilding,
                    at,
                    ..
                } => (*seq, *rebuilding, Some(*at)),
                ContextOp::Pending {
                    seq, rebuilding, ..
                }
                | ContextOp::Capture { seq, rebuilding }
                | ContextOp::Advance {
                    seq, rebuilding, ..
                } => (*seq, *rebuilding, None),
            };
            let Some(cx) = st.context.as_mut() else {
                progress.advance(ticket, None);
                return;
            };
            let op_started = Instant::now();
            let kind = match &op {
                ContextOp::Trade { .. } => "trade",
                ContextOp::Pending { .. } => "pending",
                ContextOp::Capture { .. } => "capture",
                ContextOp::Advance { .. } => "advance",
            };
            match op {
                ContextOp::Trade {
                    e,
                    counted,
                    closes,
                    held,
                    ..
                } => {
                    if let MarketEvent::Trade(t) = &*e {
                        if held {
                            cx.set_history_pending(&t.symbol, true);
                        }
                        cx.apply_trade(t, counted, &closes);
                    }
                }
                ContextOp::Pending { symbol, .. } => cx.set_history_pending(&symbol, true),
                ContextOp::Capture { .. } => {}
                ContextOp::Advance { now, .. } => cx.advance(now),
            }
            // What `refresh_detection(false)` took after this item on the single-threaded ingest.
            let notices = market
                .upgrade()
                .and_then(|inner| Market(inner).capture_on_lane(cx, seq, rebuilding));
            progress.advance(ticket, notices.map(|n| (seq, rebuilding, n)));
            let took = op_started.elapsed();
            if took >= crate::market::SLOW_HOLD {
                tracing::warn!(
                    kind,
                    seq,
                    took_ms = took.as_millis() as u64,
                    "slow context lane op (a hold waits for it, the core lock held)"
                );
            }
            if let (Some(at), Some(inner)) = (at, market.upgrade()) {
                inner
                    .latency
                    .context_lane
                    .record(at.elapsed().as_nanos() as i64);
            }
        },
        |_, _| {},
    );
}
