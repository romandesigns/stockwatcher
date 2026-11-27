# Contestant C1 (lead: server speed): declaration

Written 2026-11-27, before any referee score of a C1 candidate. Branch `contest/c1` off
4c7cc92869300ee08823ecc58b830e81cdd5cf0a, worktree `E:\sw-wt\contest-c1`. `origin/main` at start
(after `git fetch`): c1a14fbc876e990939f3e37c2f504ce76377e930 (two commits past the referee
baseline; the referee compares against 4c7cc928, so C1 branches from that).

A copy of this file is committed on `contest/c1` as `docs/contest/c1-DECLARATION.md`; that
commit's time is the declaration time. Amendments are appended below, dated, and committed before
the amended item is scored.

## What the baseline shows (read from the referee's own baseline run, Train day 2022-03-07)

- The detection publish (`publish_detection`) runs about 71 ms every market second (p50 70.6 ms,
  p99 94.9 ms, max 3.76 s at 10:11:17 ET) and adds up to 3,469 s of the day's 5,395 s wall time.
  Every second it sends a full replacement frame of about 4 MB (235.7 GB a day): the retained
  2,048 transitions, the snapshot and the context, deep-cloned from the runtime state, turned into a
  `serde_json::Value` again by `json!` and then serialized from scratch.
- The 1 Hz publishes (`tick`) cost p50 4.4 ms; the Runners decision (`decide`) p50 0.35 ms, p99
  24 ms, with pre-market spikes to 229 ms; the clock call p99 21.7 ms.
- One print through `Market::apply` (`event`): p50 33 µs, p99 111 µs, p99.9 508 µs, max 87 ms.
- The merged hold p99 (145 µs) sits in the event tail, pushed up by ~170 k non-event holds a day
  that are all over 100 µs (detect, tick, most decides). A 20 % p99 win needs both the non-event
  holds under ~110 µs and a shorter event tail; the max win needs the detection spike gone.

## Server hypotheses (each must keep golden20 identical and the flood tests passing)

- **S1. Detection frame without re-serialization.** Keep each retained transition's JSON (and the
  snapshot, context, profile and provenance JSON) as a string made once when it is accepted, and
  assemble the replacement frame by concatenation, byte-identical to today's frame (serde_json's
  sorted keys, no `preserve_order`). No deep clone of the runtime state under its mutex. Expected:
  detect p50 from ~70 ms to a few ms, the 3.76 s spike gone. Wire bytes unchanged.
- **S2. Cheaper `accept`.** Compare the new snapshot/context/telemetry with the last one by their
  serialized strings (one serialization each, reused by S1) rather than a deep `Value` equality.
- **S3. Detection refresh under the core lock.** Measure `take_detection` (the snapshot walk and the
  context clone) and cut what is redundant, only where the captured content is identical.
- **S4. The 1 Hz publishes.** Profile `publish_quotes`, `publish_pressure`, `drain_context`,
  `publish_context`, `publish_favorites`, `publish_movers`, `publish_symbols`; remove repeated
  whole-market work whose output is the same (caching, early exits when nothing changed).
- **S5. The Runners decision spikes.** Find what `decide_rocket` does in its 100-230 ms seconds
  (pre-market and after hours) and spread or remove it without changing any decision.
- **S6. The event-apply tail.** Profile the prints over 145 µs (allocation, map growth, chart
  serialization under the lock, per-print detector work) and shorten the path without changing any
  output.
- **S7. News coverage re-decides the whole market.** A market-wide coverage record (one per news
  poll) marks every symbol dirty, and every news summary cites the coverage id, so every poll
  re-decides ~13,000 symbols (spread by ClockBudget, but still the whole market's CPU under the
  lock). Hypothesis: re-decide at a poll only the symbols whose news pillar can change. This is
  live-only: Train replays carry no news polls, so the referee cannot measure it; it is done only if
  it can be shown output-equivalent by unit tests, and it is reported as unmeasured.
- **S8. Alpaca reader / closing rush.** The reader thread already shipped. No change is planned
  unless profiling of the 1x close windows shows reader-side lag; the frozen flood tests must pass.

## Alerts and detectors

- No detector configuration changes and **no new detectors** (0 of the 25 new-detector configs
  used). C1's server changes are meant to leave every offered notice identical (golden20 diff), so
  C1 expects "no change" on the alerts and detector scorecards, and claims no alert win.

## Client

- No client change is planned in round 1 by C1 (C4 leads the client). If S1 changes nothing on
  the wire, the client score should be at the noise floor; it is still run for the guardrail.

## Scoring plan

1. Development measurements: the referee's own `replay.py` on a C1 dev key, on part of a busy5
   day (REF_TO), to see each step's effect.
2. Official: `referee.py score --area gate`, `--area server`, `--area client`, and
   `--area alerts --days quick` (as the guardrail that nothing in the alert stack moved).
