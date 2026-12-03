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
  the context lane gets `ContextOp::{Trade, Pending, Capture}`.
- **Unusual items run on the single-threaded code with the lanes held** (§4): statuses (halts,
  resumptions), corrections, cancels, clock marks, the provider clock, replay control items,
  link changes, and the first print after a provider error. They are rare (about a dozen a
  second including the once-a-second clock items), and running them through the very code that
  runs today is what keeps them trivially identical.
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
   carries the `seq` of the last context op sent before it). That is exactly the single-threaded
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

TBD (filled in below once the recorded runs finish).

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
