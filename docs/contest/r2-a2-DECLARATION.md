# Contest round 2, contestant A2 (alerts, lead: recall): DECLARATION

Written and committed on 2026-11-29 **before any referee score of a declared config** (no `referee.py score`,
`replay.py` or `score_alerts.py` run of my key exists yet). Branch `r2/a2` (worktree `D:\sw-wt\r2-a2`) off the
round-2 baseline **870b9add** (referee key `contest-merge`). Copy committed on the branch as
`docs/contest/r2-a2-DECLARATION.md`. Binding with `round2\01-PLAN.md`, `00-PLAN.md` and `REFEREE.md`.

## What I looked at before declaring (none of it is a score of my key)

- The plan files, MERGE.md, BACKLOG.md, round 1's C2 CLAIM/VERDICT (its recall add-ons all lost on precision).
- The baseline's quick alert table (`scores\contest-merge\alerts-quick\alerts.parquet`) for **diagnosis only**:
  how the stack misses windows (803 caught, 1,011 alerted only after ignition, 739 never alerted, of 2,572).
  No threshold was fitted on it.
- Offline research on the v2 cache (Train only, every day through `common.train_day`; the frozen `labels.label_rows`
  imported read-only, its shared label cache never written). Scripts: `round2\A2\research\` (`scan.py`,
  `evalscan.py`, `devstack.py`, `addon.py`, `feats.py`); outputs in `D:\sw-wt\r2-a2-research\`.

## Day sets (fixed)

All disjoint from `judge` (= train[0::4]; asserted in `scan.py`), so also from `quick` and `golden20`.

| Set | Days | Use |
|---|---|---|
| `dev24` | train[2::28], 24 days: the days round 1 replayed with the **baseline code** through the sealed hook (`runs\c2-dev`, head 197b4b2a = 4c7cc928 + a doc; its alert logic equals 870b9add's, MERGE.md quick: 0.000 % volume change) | add-on screen against the real baseline stack, with the referee's own `Ctx.compare` (day-block bootstrap) |
| `dev42` | train[2::16], 42 days | the candidate's own precision and raw window catches (no stack there) |
| `conf42` | train[10::16], 42 days | the same, a second untouched set, looked at once after choosing |

**Official claim:** the referee's `judge` pass vs `contest-merge`. `quick` is only a no-regression check.

## The offline exploration (research, before this declaration; all counted honestly here)

Candidate family: a stock at least G off a low on a fresh high, in band, at a 15 s barrier close, first per
symbol-day, at least $10k in the last 5 minutes. Lows: day low (`day`), day low with a 1-hour fresh high (`day60`),
60-minute low with a 1-hour fresh high (`h60`, which is exactly the live `running` path's inputs). G in
{6, 8, 10, 12, 15} %. Filters tried: $50k in 5 min, RVOL30 >= 3, time of day (< 09:30, < 10:00), $20k / $25k.
About 70 rule variants were looked at offline in all.

Finding: all-day variants raise recall a lot (up to +14 pp on dev24) but are 4–14 % precise, below the stack's
~17 %, so they lose precision (as C2's did in round 1). **Before 09:30 ET the same rule is 20–25 % precise**, and
after 09:30 it falls to 4–11 %. On dev24, `h60 G12 pre-market` as an add-on: +7.9 % volume, dPrec v1 +0.47 pp
[LB +0.18], dRec +3.70 pp [LB +2.78], 3 of 4 folds both up. dev42: 20.0 a day at 24.1 %. conf42 (looked at once,
after the choice): 21.5 a day at 21.0 %.

## Declared configs (referee; cap 25, 4 used, each a trial whether it wins or loses)

All are a change to the live **running** path (`crates/server/src/rocket/running.rs`, `decide_at`), so their
alerts arrive as `running` rows or, on a stock that already has a Runners row, as `followup` notices: both are
sent by default already. No new notice kind, no new switch, no change to any other detector.

| Config | Rule (added before 09:30 ET only, on top of the unchanged all-day rule) | Status |
|---|---|---|
| **A2-P12** | +12 % off the 60-min low, fresh 1-hour high, band $0.10–25, >= $10k in 5 min, no RVOL30 | **primary**: quick, then judge |
| A2-P12q | A2-P12, and the symbol's 20-day median daily range above 6 % when it is known (dev42 and conf42 both showed the quiet names at 11–16 %) | reserve, only if replay time allows |
| A2-P10 | A2-P12 at +10 % | reserve |
| A2-P15 | A2-P12 at +15 % | reserve |

Hypothesis for A2-P12 on `judge`: combined stack volume +5 to +9 %, dPrec v1 LB > 0, dRec LB > 0 (`win_alerts`).
Expected per-detector: `running` changed, with most of the recall; `followup` changed too.

Selection rule (fixed now): the official claim is A2-P12's `judge` pass. A reserve config is replayed only if
A2-P12's quick pass shows a stack precision LB below 0, and then only one of them, chosen by the offline dev
numbers above (not by quick), and the claim says so. No threshold is re-tuned on quick or judge output.

## Rules I follow

- Train only; never Validation, the holdout or anything dated 2026-10-21 or later.
- The referee is never modified; `referee.py verify` before every scoring run.
- At most 1 replay slot (`slot.py run --owner r2-a2 --slots 1 --wait`), `--workers 1`.
- Builds on D:/E: only, `CARGO_INCREMENTAL=0`, scratch target `D:\sw-wt\r2-a2-target` deleted at the end.
- No push, no deploy, nothing on the VPS, no change to the main checkout.
