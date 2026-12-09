# Multi-core ingest (ingest lanes)

Owner, 2026-12-02: "It's imperative that stockwatcher reaction time is exactly the same as the
real market... I can't afford any lags." Approved: "2. Multi-core ingest". This is the design,
the determinism argument and the measurements of the first milestone. Code: `crates/server/src/lanes.rs`
(the mechanism), `Market::apply` / `Market::apply_lanes` (`crates/server/src/market.rs`), the
determinism test `crates/server/src/lanes_tests.rs`, the recorded-day digest
`crates/server/src/market_ingest_digest.rs` + `tools/latency/compare-digests.py`.

Switch: `INGEST_LANES=1` (live market only). Off (the default) the ingest is the single-threaded
one, byte for byte the code that runs today: every lanes code path is behind
`Inner::lanes`, which is never set.

## 1. The problem

The live market applies every feed item on one thread, under one mutex (`Core`), in arrival
order. At the open and the close Alpaca delivers 50-80k events/s; the single-threaded ingest
ran 32-36k events/s on the VPS (`market_ingest_bench`, 2026-11-25 close, mimalloc). The reader
queue in front of it backs up (41 MB at the 12-01 open, tens of seconds on 11-27) and at the
close the 128 MiB queue fills and frames are dropped (1.9-4.0 M events on 11-27, 11-30, 12-01,
again 12-02 15:59). Everything decided at market time (Runners, Halt watcher, shelves, Ross and
Detection Panels, phone pushes) is as late as that backlog.

Where the time goes, per event, on this PC (24 threads; the VPS is ~1.7x slower per core),
section profile of the 2026-11-25 close, 15:30-16:01 ET, 5.97 M events, production
configuration (`STOCK_CONTEXT=1`, `DETECTION_PANEL=1`, everything else default):

| Section | µs/event | share |
|---|---:|---:|
| stock context board (`ContextBoard::apply_trade`: the scanner's per-print `advance_to`, ledger, sweeps) | 6.04 | 38 % |
| chart engine (`apply_revising_with`) | 3.79 | 24 % |
| Runners board (`RocketBoard::apply_trade`: every detector) | 2.97 | 19 % |
| serialization of increments + tape ring | 1.04 | 7 % |
| clock advances (engine) | 0.30 | 2 % |
| shelves, mp5, HOD, Halt watcher | 0.87 | 5 % |
| quote board | 0.23 | 1.5 % |
| detection capture after every event (`refresh_detection(false)`) | 0.20 | 1.3 % |
| everything else (alerts offer, journal, paper, hold check, lock) | 0.4 | 3 % |

Three groups of about the same size, and they hardly talk to each other.

## 2. Threading model

```
 Alpaca reader ──► ingest thread (orders the market; the chart side of every print)
                     │  seq, chart engine, quote board, tape, chart increments, alerts offer,
                     │  admission journal, paper broker          ── under the core lock, as before
                     │
                     ├──► board lane    pressure (Halt watcher), Runners board (all detectors),
                     │                  volume shelves, rw-mp5-1, HOD scanner
                     │
                     └──► context lane  stock context board (Ross + Detection Panels) and the
                                        detection capture after each of its ops
```

- **The ingest thread stays the one place that orders the market.** It takes every item in
  arrival order, assigns `seq`, and does the chart side of a print itself: chart engine, quote
  board, tape history, chart increments (serialized and broadcast from here, so clients see
  frames in exactly the order they do today), the price-alerts offer, the admission journal,
  the paper broker. It then sends one op to each lane that has work for the print, **under the
  core lock** (that is what makes a reader's park land exactly between two items, §4).
- **Two lanes**, each a thread owning its state outright. A lane applies its ops strictly in
  `seq` order: the board lane gets `BoardOp::{Trade, Lulds, Held}` (the calls the ingest used to
  make on those boards, with the chart engine's verdict `Counted` and the band points it moved);
  the context lane gets `ContextOp::{Trade, Pending, Capture, Advance}`.
- **The two clock items take the lanes' path too** (since 2026-12-08, §4.1): a clock mark
  (`FeedItem::Advance`) finalizes the chart engine's bars on the ingest and sends the band points
  it moved to the board lane and the context board's clock call (`ContextOp::Advance`) to the
  context lane; the provider clock (`FeedItem::Clock`) sends only that clock call. Each runs once
  a second and a mark is the costliest item of the day at a 5-minute boundary, so holding the
  lanes for them is what made the marks stall (§4.1).
- **Unusual items run on the single-threaded code with the lanes held** (§4): statuses (halts,
  resumptions), corrections, cancels, replay control items, link changes, a provider clock that
  ends a replay's rebuild, and the first print after a provider error. They are rare, and running
  them through the very code that runs today is what keeps them trivially identical.
- Queues: `std::sync::mpsc::sync_channel`, 65,536 ops per lane. Events are shared by `Arc`, not
  cloned. No new dependency.

Per-symbol vs market-wide: the boards are *not* split by symbol. Each lane holds whole boards,
because several of them are market-wide on every print (the context engine advances its whole
market to each print's admit time and sweeps ledgers on every print; the Runners fast detector
checks the whole market's TRF batch traffic; b-good counts every alert of the day). Sharding
those by symbol would change what they decide; giving each a core of its own does not. What is
per-symbol is the chart side (engine, quote board, tape, chart frames), which is the next thing
to shard (§8).

## 3. Determinism

Claim: for any input sequence, with the lanes on the market emits the same frames, the same
alert inputs and Runners notices, and holds the same state at every reader, as the
single-threaded ingest, except for values that are wall-clock stamps or process identity (a
detection emission's `emitted_at`, a journal `boot`, a run epoch, readiness `observed_at`),
which differ between any two runs anyway.

Why:

1. **Each piece of state has exactly one writer at a time and sees the same calls in the same
   order.** The ingest's own state (engine, quotes, tape, seq, history holds) is touched by the
   ingest as before. A lane's state is touched only by its lane while checked out, and by
   readers only while checked in. The ingest sends a lane, in `seq` order, exactly the calls the
   single-threaded `apply` made on that lane's boards for that item, with the same arguments
   (the chart engine's verdict, the band points, the closes table, the `rebuilding` flag). A
   lane applies them in order. So after any prefix of the input each board is in the state the
   single-threaded ingest left it in after that prefix.
2. **Nothing in the event path crosses lanes except one thing, kept in order.** Checked call by
   call (`Market::apply_single`): the boards read only themselves and the engine's verdict; the
   context board reads only itself and the closes table. The one cross-lane edge is the
   Detection Panel's cue notices: decided on the context lane after op *k*, recorded by the
   Runners board's b-good (`record_alert` uses b-good's own clock, so *when* matters) and
   offered to the alerts task. The board lane, before it applies any op, waits until the context
   lane has finished every context op sent before it and applies their notices first (each op
   carries the ticket of the last context op sent before it: a per-op count, because the
   provider clock's op shares the previous item's `seq`). That is exactly the single-threaded
   order: event *k*'s notices after all of *k*'s board work and before any of *k+1*'s.
3. **Readers see a consistent cut.** A reader (`Inner::core`) takes the core lock (so the
   ingest can send nothing more), posts a park marker on both lanes behind the last op sent,
   waits until both have applied everything before it, and swaps their state into `Core`. It
   then reads every field exactly as the single-threaded ingest would have left it at that point.
   Unusual items run the same way (lanes held, the single-threaded code taking the lock as often
   as it likes; holds nest).
4. **The detection capture** that `refresh_detection(false)` took after every item now runs on
   the context lane after each of its ops, with that op's `seq` as the watermark and the same
   `detection_delivery` ordering. Transitions a reader left behind (a Runners pass calling
   `set_watched`, a history load) are captured by the next item, as before: releasing a hold
   marks a capture due, and the next item that sends the context lane nothing sends it a
   `Capture` op instead.
5. **Wall-clock inputs are not new.** The pre-existing wall-time dependencies (the context
   engine's 100 ms bulk budget, live clock extrapolation for the Runners pass, the movers' wall
   throttle, the evidence re-check) are the same with or without lanes; the bench holds them
   still so two runs can be compared (§6).

Shown, not just argued (§6): byte-identical chart frames, Runners frames, alert inputs, Runners
notices, Top Gainers by session, Halt watcher, Ross and Detection frames and final snapshots on
recorded windows, single vs lanes.

## 4. Readers, holds and backpressure

- `Inner::core()` is what every reader calls (113 sites, mechanically switched from
  `core.lock()`). Without lanes it is the plain lock. With lanes: lock, park both lanes behind the
  last op, check their state in, read; on drop check out and resume. A hold costs two thread
  hand-offs plus whatever the lanes still had queued (µs when they keep up).
- The ingest is blocked while a reader holds the core (as today). A reader that finds the lanes
  behind waits for them: it reads the market as of now, never a stale cut.
- **Backpressure, never a drop.** A full lane queue blocks the ingest (under the core lock), the
  reader queue in front of it absorbs, and past its limit the reader sheds, exactly as when the
  single-threaded ingest is slow. Nothing inside the server is dropped.
- Lock order: core → lane state (holders); a lane takes only its own state, `detection_delivery`
  (context lane) and the alert sink's channels. With lanes, `refresh_detection` takes core before
  `detection_delivery` (the context lane holds delivery but never core), so a hold can never wait
  on a lane waiting on the reader.
- **The rule that order implies: never take the core (a hold) while holding a lock a lane takes**
  (`detection_delivery`, `lstack`, the `info` lock, the detection runtime's state). Releasing the
  core resumes the lanes at once, so the context lane may already be waiting for that lock when
  the second `core()` parks it: the park never completes and the core lock stays held. This
  froze production on 2026-12-08 (`refresh_detection` kept `detection_delivery` across
  `offer_notices`, whose b-good step took the core again): the live ingest stopped at ~09:55:32Z
  and `/api/health` went only at ~11:55Z, when the last tokio worker parked on the core lock. The
  cue notices' l-stack and b-good steps now run under the core `refresh_detection` already holds
  (`lanes_tests::a_forced_capture_with_cue_notices_never_deadlocks_the_lanes`), and the ingest
  watchdog (`crates/server/src/watchdog.rs`, `INGEST_WATCHDOG_SECS`) reports any hold or item
  stuck past its limit, naming the source line that took the core.
- **A reader of the ingest's own state takes no hold** (`Inner::core_ingest`): the quotes
  publish and snapshot, the chart-zone and daily-chart flushes. They read only what the ingest
  alone writes (engine, quote board, chart context, `seq`), so the plain lock gives them the same
  cut a hold would, without parking the lanes or waiting for their queue. Under that guard the
  lanes' boards are placeholders: never read one through it.
- **Where the holds go** (`ingest lanes holds`, every minute): the line now names the six
  costliest call sites (`file:line n= held= max= wait=`), `held` being the time the ingest stood
  still for that site. The bench prints the whole table.

### 4.1 Clock items on the lanes (2026-12-08)

The first live session on lanes (12-08, `INGEST_LANES=1` from 13:55Z) logged socket -> done
spikes at round times: 8.6 s p50 / 12.2 s max over the open minute, 2.4-4.1 s at the hours,
0.6-1.5 s at the 5-minute marks, ~100 `slow event apply` and ~97 `slow clock advance` WARNs.
What the log shows:

- **Lanes did not make the marks worse than single-core; the marks were already the worst
  minutes single-threaded, and worse.** Same per-minute lines, 12-07 and 12-04 (single) vs 12-08
  (lanes), socket -> apply max per minute, median over the day's minutes of each kind: 5-minute
  marks 1.36 s / 3.29 s vs **0.64 s**; half hours 3.5 s / 11.0 s vs **0.87 s**; hours 4.9 s /
  11.9 s vs **3.1 s**; the open minute 52.7 s / 50.6 s vs **12.2 s**; other minutes 0.40 s /
  0.74 s vs **0.28 s**. The WARN counts are not comparable: single-threaded, an event waiting for
  a reader is mostly a `socket_to_apply` lag, not a `slow event apply`.
- **What stalls at the marks is the same work in both modes**: the clock mark finalizing every
  symbol's bars (`engine_ms` 370-650 at a 5-minute/hour boundary, 18-28k updates), the Runners
  pass of that second (`decide` max 0.44-0.8 s), and at second :02 of a minute the context
  board's barrier (`context_ms` 260-370). Their costs are the same single and laned (`latency
  budget` lines of both days).
- **What lanes added**: the clock mark and the provider clock ran with both lanes held. Held, the
  lanes stood idle through the engine's half second while the reader queue filled, the context
  board's barrier ran on the ingest thread instead of its lane, and every hold after it (the
  Runners pass, the 1 Hz publishes, 4 a second for detection) then waited, core lock held, for
  the lanes to work through the burst: one stall became several back to back.

So both clock items now take the lanes' path (§2) and the ingest-state readers take no hold
(§4). Bench (`market_ingest_bench`, `BENCH_PACE_FROM`, the 12-07 original recording, 04:00-09:25
played fast so the engines hold the day as production's did, then 09:25-10:16 paced 1x, the
runs side by side on this PC; per-event latency from `BENCH_EVENTS`, windows by receive time):

socket -> ingest done, ms, p50 / p95 / p99 / max (lanes off: round 1; before / after: round 2,
the two side by side; round 1's before and after matched these within noise):

| Window (12-07, ET) | Events | Lanes off | Lanes, before | Lanes, after |
|---|---:|---|---|---|
| all, 09:25-10:16 | 20.4 M | 0.31 / 83 / 2,792 / 3,055 | 0.09 / 1.05 / 9.3 / 250 | 0.09 / 1.07 / 9.4 / 240 |
| the open, 09:30:00-09:31:00 | 1.52 M | 904 / 3,012 / 3,040 / 3,055 | 0.38 / 5.7 / 24.1 / 80 | 0.39 / 5.2 / 24.8 / 84 |
| 10:00:00-10:00:10 (hour) | 114 k | 1.02 / 131 / 150 / 207 | 0.28 / 49.5 / 133 / 250 | 0.28 / 45.4 / 124 / 240 |
| 5-minute marks, :00-:10 s | 775 k | 0.50 / 24.1 / 109 / 213 | 0.17 / 8.4 / 85.8 / 197 | 0.17 / 8.2 / 88.8 / 222 |
| minute marks, :01-:05 s | 1.12 M | 0.30 / 2.4 / 10.1 / 35.5 | 0.09 / 0.59 / 8.9 / 36.2 | 0.10 / 0.61 / 8.2 / 37.8 |
| the rest | 16.9 M | 0.28 / 2.5 / 12.5 / 1,253 | 0.08 / 0.52 / 6.2 / 72.6 | 0.09 / 0.53 / 6.4 / 72.4 |

Holds: 33,419 before, 21,179 after (the clock items and the four ingest-state readers no longer
park the lanes). Read honestly: on this PC the fix is within noise, because here the marks are
cheap (clock advance max 0.22 s, context barrier small, the context lane never behind) and what
is left at a mark is the same work single-threaded too: the engine finalizing bars on the ingest
and the Runners pass in that second. The VPS pays several times more for each (§4.1 above); there
the context barrier's 0.26-0.37 s at second :02, which every minute stopped the ingest under the
Advance hold (most of the 100 `slow event apply` WARNs fell on second :02), now runs on the
context lane. What the bench does settle: lanes beat the single-threaded ingest at every window,
by 2-3 orders of magnitude at the open and at p99, and the fix costs nothing.

Determinism with the clock items on the lanes: `lanes_tests` (every run), and the recorded digest
of 12-07 09:55-10:02 (2.60 M events, with 12-04's history; `BENCH_UNTIMED_BUDGET=1`), lanes off vs
on: 5.05 M chart frames, 990 k alert inputs, 29 Runners notices and tags, every panel's frames
and the 70 final snapshots **identical** (wall-time keys ignored as in §6.1).

What would cut the marks further, single or laned (not done): the chart engine's boundary
finalization (`ChartEngine::advance_clock`, every symbol's due bars in one call) spread over
several calls, and the Runners pass's boundary work; both change *when* frames go out by
milliseconds, so each needs its own digest proof.

## 5. Memory and failure modes

- Memory: two queues of ≤ 65,536 ops (~64 B each) and the `Arc`'d events they hold (~200 B):
  ≤ 20 MB worst case, nothing at steady state. No state is duplicated: check-in/out swaps the
  boards' headers (`std::mem::swap`), never their contents.
- A lane panic marks it dead; the next send or hold panics with it, as the same panic inside the
  single-threaded ingest would have. No silent loss.
- Not covered by lanes yet (on purpose): the replay market (`INGEST_LANES` applies to the live
  market only); a print that produced a halt update (only statuses do, `ChartEngine::apply_status`;
  a debug assertion and an error log guard it).

## 6. Measurements

All on the owner's PC (24 logical CPUs, Windows 11, release + mimalloc), with the ingest bench
(`crates/server/src/market_ingest_bench.rs`) replaying recordings through the production
configuration (`STOCK_CONTEXT=1`, `DETECTION_PANEL=1`, everything else default). Recordings:
2026-11-25 (sealed, 7,087 symbols, previous day's history preloaded as production would have
it) and 2026-12-01 (the live recording, 13,734 symbols, no history on this machine). 11-27's
backup on the Pi was not usable (its day directory holds a partial `live/` that the bench reads
first); 11-25 and 12-01 cover an open and a close each.

**Caveat on throughput.** From about 22:30 ET two Android emulators and a contest referee replay
(other agents) were running on the same PC (82 % CPU load measured at the time), so the
throughput figures after that are lower and noisier than the machine can do. The pairs were run
back to back and both sides suffered; the quiet-machine rows are marked.

### 6.1 Determinism (digest of every output, single vs lanes)

`BENCH_DIGEST`: every broadcast frame (chart increments of the window's 40 busiest symbols,
quotes, Runners, Halt watcher, movers, Top Gainers by session, Ross, Detection, favorites,
symbols, HOD, pending, prewatch, toasts, clock), every alert input, every Runners notice and
b-good tag, and the final snapshot of every board and watched chart. Compared with
`tools/latency/compare-digests.py`, ignoring only wall-clock or process-identity keys:
`emitted_at` (detection emission stamp), `observed_at` (readiness), `runEpoch`, `boot`,
`journal_written` (the detection journal's writer thread's progress counter) and
`interrupted_symbols.from` (the history loader's wall-time stamp at startup).

| Window | Events | Chart frames | Alert inputs | Runners notices + tags | Result |
|---|---:|---:|---:|---:|---|
| 11-25 close 15:30-16:01 (history) | 5,966,195 | 5,112,253 | 2,781,300 | 29 | **identical** |
| 11-25 open 09:25-09:45 (history) | 2,272,139 | 4,748,396 | 1,161,083 | 71 | **identical** |
| 12-01 close 15:30-16:01 | 20,349,216 | 18,675,174 | 7,271,156 | 68 | identical except 6 of 1,859 detection frames: `monitored.symbols_today` ±1-2 (§6.2) |
| 12-01 open 09:25-09:45 | 7,017,878 | 17,032,097 | 2,718,452 | 268 | identical except HOD `rvol5` early in the window (§6.2) |
| synthetic session (`lanes_tests`, every `cargo test`) | ~6,500 | all | all | all | **identical** |

| 12-01 close, re-run off the wall clock (§6.2) | 20,349,216 | 18,675,174 | 7,271,156 | 68 | **identical** |
| 12-01 open, re-run off the wall clock (§6.2) | 7,017,878 | 17,032,097 | 2,718,452 | 268 | **identical** |

Control: two single-threaded runs of the 11-25 close differ in exactly the ignored keys and
nothing else, so the ignore list is what varies between any two runs, lanes or not.

### 6.2 The two 12-01 differences are the bench's wall clock, not the lanes

Both come from work whose timing depends on how fast the machine plays, which differs between
a single-threaded and a laned run of the same window (the laned one plays 2-3x faster):

- `symbols_today` counts symbols the scanner has decided at the current barrier. Live, a clock
  call stops taking bulk re-evaluations after 100 ms of wall time (`ClockBudget::LIVE`) and
  leaves the rest to the next calls; how many fit depends on the machine's speed at that
  moment. The count recovers within a frame or two and every other field (episodes, members,
  transitions) matched.
- HOD's `rvol5` needs rw-mp5-1's time-of-day table, which the first Runners pass of the day asks
  for and a thread reads from disk. When it lands in the replayed stream depends on how far the
  replay got meanwhile. With history (11-25) both runs had it before the first event.

The bench now takes both off the clock for digest runs (`BENCH_UNTIMED_BUDGET=1` drops the
budget's time arm, keeping its symbol cap; a digest run makes one Runners pass and waits 15 s
before the first event), and the 12-01 pairs were re-run that way: the last rows of the table
above.

How to run one comparison (any recorded day):

```text
BENCH_ARCHIVE=<fresh archive copy: metadata + the previous day only> BENCH_FEED=<feed root>
BENCH_DAY=2026-12-01 BENCH_FROM=15:30 BENCH_TO=16:01 BENCH_DIGEST=<dir> BENCH_UNTIMED_BUDGET=1
BENCH_LANES=0|1  cargo test -p stockwatcher-server --release --features bench-mimalloc --lib   ingest_bench::ingest_bench -- --ignored --nocapture --test-threads=1
python tools/latency/compare-digests.py <dir A> <dir B>   --ignore boot,observed_at,runEpoch,emitted_at,interrupted_symbols.from,journal_written
```

Each run needs its own fresh archive copy: the market writes into it (notice memory, detection
journal, ledgers) and reads some of that back at start.

### 6.3 Throughput (as fast as it goes)

`events/s` = events played / wall time, readers included (once a played second: the clock, the
Runners pass, every publish).

| Window | Machine | Single-threaded | Lanes | × |
|---|---|---:|---:|---:|
| 11-25 close, 15:58-16:00 (1.50 M, no history, digest) | quiet | 75.6k / 71.1k | **150.2k** | 2.0-2.1 |
| 11-25 close, 15:30-16:01 (5.97 M, history) | quiet (before) / loaded | 59.8k (quiet) | 92.5k (loaded) | ≥1.5 |
| same, loaded, back to back | loaded | 37.7k | 92.5k | 2.4 |
| same, lanes pinned to 4 logical CPUs | loaded | — | 99.9k | |
| same, lanes pinned to 8 logical CPUs | loaded | — | 80.5k | |
| 11-25 open 09:25-09:45 (2.27 M, history, digest) | loaded | 54.2k | 77.0k | 1.4 |
| 12-01 close 15:30-16:01 (20.3 M, digest) | loaded | 32.6k | 69.0k | 2.1 |
| 12-01 open 09:25-09:45 (7.02 M) | loaded | 27.0k | 77.9k | 2.9 |

Per-event cost on the ingest thread (the `apply` histogram): p50 10-12 µs → 4 µs, p99 41-49 µs →
20-29 µs. Readers' holds: 12-55 thousand per run (10-45 a second: the clock items, the Runners
pass, the publishes, and every status, which runs single-threaded), 0.02-0.16 ms each.

4 vs 8 workers: the lanes use three busy threads (ingest, board lane, context lane), so pinning
the process to 4 logical CPUs costs nothing measurable and 8 adds nothing (the 8-CPU run's lower
figure is the other agents' load on those CPUs). More cores only help once the chart side or
the context lane is split further (§8).

### 6.4 Reaction time at 1x (paced)

`BENCH_PACE=1` plays each event at its recorded arrival time and stamps its receive time with
that moment, so the latency histograms read exactly as a live session's would. Peak two minutes
of each session, loaded machine:

| Window (paced 1x) | Arrivals | Single: receive → done p50 / p95 / p99 / max | Lanes: receive → board & context lanes done p50 / p95 / p99 / max |
|---|---:|---|---|
| 12-01 close 15:58:30-16:00:30 | 2.91 M (24k/s avg) | 537 ms / 7.5 s / 7.5 s / 7.6 s | **1.3 ms / 13 ms / 84 ms / 0.54 s** |
| same, lanes pinned to 4 logical CPUs | | | 1.6 ms / 101 ms / 268 ms / 0.60 s |
| 12-01 open 09:29:30-09:31:30 | 1.41 M (peaks 80-96k/s at 09:30:01-06) | 2.1 s / 15.0 s / 15.5 s / 15.5 s | **1.3 ms / 3.2 s / 3.4 s / 3.4 s** |

(Single-threaded, "done" is the whole event applied, every board included. With lanes the chart
side alone: close p50 0.46 ms / p95 4.2 ms / max 0.54 s; open p50 0.39 ms but p95 3.1 s, because
at the open the ingest itself sat behind holds waiting for the context lane's backlog.)

The close keeps up outright. The open's first seconds bring 80-96k events/s, which is above what
the context lane does on this loaded machine (~6 µs a print, more under contention), so a
backlog of ~3 s builds at 09:30:01-07 and drains by ~09:30:10, against ~15 s single-threaded.
Holds made it worse there (each status runs single-threaded and waits for the backlog: 1,308
holds, 4.9 s of waiting). That is the remaining gap, and what §8's first item is for.

## 7. Risks

- **The context lane is the new floor.** It does ~6 µs per print here (~10 µs on the VPS by
  the usual 1.7x), so it caps the ingest at ~150k events/s on this PC and, by that ratio,
  ~90-100k/s on the VPS: above the 50-80k/s the open and close deliver, but with less margin
  than the numbers above suggest once steal (3-8 %) and Axonar take their share. Most of it is
  the scanner's per-print `advance_to` (a 256-symbol ledger sweep and the barrier check on every
  print, `stock-context/src/engine.rs`). §8 has the next steps.
- **Readers drain the pipeline.** Every reader parks both lanes (about a dozen times a second in
  the bench, ~20 µs each when the lanes keep up). In production more readers exist (each chart
  snapshot, API calls, the history loader at startup, the evidence task every 15 s). The minute
  log `ingest lanes holds` counts them and their wait; if a reader turns out to be frequent, it
  can read without a hold when it reads only the ingest's own state (the chart engine).
- **Lag at a reader becomes the reader's wait.** If the lanes fall behind (input above their
  capacity), a reader waits for them to catch up to "now" instead of reading a stale board. That
  is the honest answer, but a Runners pass then starts late by that backlog, as it would have
  single-threaded.
- **Windows numbers.** All figures are from this PC (24 logical CPUs, Windows). Thread wake-ups
  and mutexes behave differently on the Linux VPS; the VPS's own numbers come from the live log
  once it runs (`latency budget` and `ingest lanes latency` lines), or from the bench run there.
- **Two code paths.** Off, the ingest is today's; on, prints and quotes take `apply_lanes`,
  which repeats the single path's calls in the same order. A future change to the single path's
  event handling must be mirrored there; `lanes_tests` (every run) and the recorded digest
  (before a ship) catch a divergence as a diff.

## 8. What it would take to ship, and what comes next

Ship (after hours, owner's OK; the code can ship dark first, since `INGEST_LANES` defaults off):

1. Rebase on whatever `ship-low-latency` becomes on main; re-run `lanes_tests` and one recorded
   digest pair (the newest sealed day's open and close) on the merged code.
2. Deploy with `INGEST_LANES=0`; confirm nothing changed. Then set `INGEST_LANES=1` in the VPS
   `.env` and restart after 20:00 ET. Rollback is the same switch back to `0` and a restart.
3. Watch the next open and close: `latency budget` (`socket_to_apply` p99), `ingest lanes
   latency` (board / context lane p99), `ingest lanes holds`, and the Alpaca reader's drop
   counter, against the same minutes of the previous days.

Next, in order of what the measurements say:

1. **Context lane cost** (the floor). The scanner advances the whole market and sweeps 256
   symbols' ledgers on every print. Running the sweep and the barrier scan only when a print's
   admit time crosses something due would cut most of it, but it changes *when* ledgers retire,
   so it needs its own exactness proof (and a digest diff) before it can go in.
2. **Shard the chart side by symbol** (`N` engine workers; the ingest routes by symbol and keeps
   ordering). The engine is per-symbol except its clock (replicated through the clock marks) and
   the prior-date drop queue (memory housekeeping, per worker). Readers that rank the whole
   market (movers, quotes) merge per-worker results in the same total order. This is what makes
   more than three cores useful; today the ingest (~5.5 µs/print) is just under the context lane.
3. **Split the Runners board** into per-symbol detectors and the market-wide ones (the fast
   detector's TRF batch check, b-good's day count). Contest-scored decisions, so only with the
   digest showing identical notices.
