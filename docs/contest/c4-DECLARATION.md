# Contest C4 declaration (round 1)

- **Contestant:** C4, lead area: client and data efficiency.
- **Declared:** 2026-11-27, before any referee score of a C4 candidate.
- **Branch:** local `contest/c4`, worktree `E:\sw-wt\contest-c4`, off referee baseline `4c7cc92869300ee08823ecc58b830e81cdd5cf0a`.
- **origin/main at start (fetched):** `c1a14fbc876e990939f3e37c2f504ce76377e930`. The referee's baseline is 4c7cc928, so C4 branches from that commit, as the brief says.
- **Data:** Train only. Local diagnosis runs replay Train day 2023-03-13, the referee's client day, through the referee's own read-only `pit` module. No Validation, holdout or post-2026-10-21 data.

## What the diagnosis found (baseline 4c7cc928, before any change)

The diagnosis used headless Edge on Practice at 1x, 30x and a switch, with a CPU profile and a WebSocket frame tap.

- **Detection frames dominate the socket.** Each `detection.update` is a full replacement of about 3 to 5 MB, sent every 3 s. That is 1.6 MB/s of the 1.67 MB/s Practice receives at 1x.
  - Transitions (up to 2,048 retained) are about 70 % of a frame.
  - The `recent` episodes are about 30 %.
- **Lag resyncs resend everything.** At 30x on 390x844, the page lags the server about once a second. Every lag resync resends a fresh detection snapshot of about 4.8 MB, so the page receives 67 MB in 15 s.
- **React render time is about 16 % of wall time at 1x on desktop.**
  - Base UI `Tip` (Tooltip) instances in the panel rows cost the most: about 0.7 s in every 15 s.
  - The row sparklines (`RowLine`) come next, at about 0.2 s.
- **Some frames are parsed three times.** Frames whose `type` is not their first key (movers, favorites, ross, pending, prewatch; serde sorts the keys) miss the web feed's prefix shortcut, so they are parsed as a chart frame, then as a paper frame, then by the shared client.
- **`detectionSnapshotView` is O(episodes × transitions).** It filters the whole timeline once per episode.

## Changes C4 will try

Each change is scored with the referee. None of them may change what the pages look like.

### Client (lead)

- **CL1. Detection timeline index.** `detectionSnapshotView` groups the transitions by episode once instead of filtering per episode. The output is identical.
- **CL2. Frame routing.** The web feed's shortcut recognises shared-protocol frames whose `type` is not their first key, so they are parsed once.
- **CL3. Delta detection frames (client half).** The client opts in with a `delta` capability on `detection.subscribe`.
  - It rebuilds the full replacement frame from the previous frame plus the delta: the transitions after its last sequence, and the `recent` episodes that changed.
  - The existing reconcile code then runs unchanged.
  - A delta whose base does not match the client's state triggers a resync.
- **CL4. Row render cost.** Panel rows skip re-rendering when their inputs are unchanged.
  - Memo on row components, plus stable props (no new object or closure per tick).
  - `RowLine` paths are memoised.
  - Tooltip wrappers mount their Base UI popup machinery lazily, on first hover or focus, instead of on every row render. The DOM and the look before the first hover stay identical.
- **CL5. Clock-driven re-renders.** Components that only need the minute, or a coarse "ago" label, stop re-rendering on every `replay.clock` tick, wherever the displayed text cannot change.

### Server (data efficiency)

- **SV1. Lag resync without a full detection resend.** On a lagged socket of the same epoch, the detection state is sent as the next coalesced update once the push interval allows, not as an immediate full snapshot. A new epoch still gets a snapshot at once.
- **SV2. Delta detection frames (server half).** This is opt-in per connection.
  - Old clients, including installed phone builds, keep receiving full replacements byte for byte.
  - Transition JSON is serialised once per transition, when it is accepted, not once per frame.
  - The full frame stays available (snapshot, old clients, the referee hook's `OutKind::Detection { frame, .. }`).
- **SV3. Type-first frames.** The movers, favorites, ross, pending and prewatch frames are written with `type` as the first key, through the existing `frame_with_type`. Only the key order changes; the content is the same.

### Alerts and detectors

- **No detector, alert-rule or threshold change.** **No new detectors (0 of the 25 configs are used).**
- The alert stack must stay golden20-identical. C4 claims no alert or detector win, and will report the referee's alerts pass only to show there is no regression.

## Win criteria C4 will claim against (from REFEREE.md, unchanged)

- **Client:** busy-share ratio ≤ 0.8 and longest-task ratio ≤ 0.8 (or "still none") on every Practice phase at both viewports, with no visual change and the gate passing.
- **Server:** C4 makes no hold-time claim unless the referee's speed pass shows one. Bytes per client are reported as measured.
- **Gate:** pass, with golden20 identical.

## Amendments

Each amendment is dated and added here before the amended item is scored.

### A1 (2026-11-27, ~09:40 ET, before any score of it)

The first referee client pass of d796a136 (2026-11-27) is reported as is in CLAIM.md. Its paused frame did not seek (seeked=false, the PC was out of memory), and the phone viewport got busier: the page no longer lags, so it now takes every tape and candle frame, and each one re-renders the Practice page (PracticeApp), which re-renders every dashboard panel. A local render-origin count confirms it: PracticeApp and DashboardPanels are the only update roots on Practice.

- **CL4b. Panel views memoized.** DashboardPanels draws each panel view (Favorites, Signals, Top Gainers, Ross, News pending, Watch, HOD, Runners, Halt watcher, Hot stocks) through React.memo. Their props are store snapshots and stable callbacks, so a Practice re-render for the chart clock, a tape print or a candle no longer re-renders the panels; a panel still re-renders when its own channel changes. Output and DOM are unchanged.
- No other change is added. No detector, alert or threshold change.

