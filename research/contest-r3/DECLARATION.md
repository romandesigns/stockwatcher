# Contest round 3: merge-r3 declaration (written before any merge-r3 score)

2026-12-06. Owner-approved path after merge-r2 failed the validation look.

## Starting point

merge-r2 (`contest/merge-r2`, scored as 5bb394d5 = 5dbe0d30 minus an archive-only rebase) is
live main plus two changes: **running v3** (a pre-market climb entry: +12 % off the 60-min low,
fresh 1-hour high, $10k in 5 min, no RVOL30) and **l-stack-1**. Every other per-detector change
in the scorecards (`fast` −16 %, `followup` +21 %, `pullback`, `rw-mp5-1`) is a side effect of
the climb rows: a later Fast move or Run +20% on a stock that already has a climb row becomes a
follow-up instead of its own row (`RocketBoard::follow_up`). So "dropping followup" and
"reverting fast" are not separate code changes. Reverting `fast` alone (a Fast row instead of a
follow-up at the same instant) changes only the detector label, not the stack: the scorer counts
one alert per (day, symbol, instant) whatever its kind. Its −0.43 pp in the per-detector table is
an artifact of that decomposition (the baseline stack with fewer Fast rows and without the
follow-ups that replaced them).

## Evidence used: JUDGE ONLY

`judge_sim.py` / `judge_sim2.py` (this directory): what-ifs on merge-r2's scored 168-day judge
stream (`E:\sw-contest\r2\scores\merge-r2\alerts-judge-vs-live-main\alerts.parquet`) against
live-main's, recomputed with the sealed referee's own `Ctx.compare`. No Validation data was read
for these choices (val47 is named only as the failure being repaired).

| what-if on judge (vs live-main) | volume | Δrecall [LB] | Δprec v1 [LB] | Δprec good [LB, UB] |
|---|---|---|---|---|
| S0 merge-r2 as scored | +9.98 % | +3.91 [+3.42] | +0.44 [+0.28] | −0.28 [−0.45, −0.12] |
| S1 no follow-up notices on climb rows (1,726 of them: 1,099 Fast, 627 Run) | +5.86 % | +3.75 [+3.28] | +0.26 [+0.09] | −0.27 [−0.45, −0.09] |
| S1 + drop climb entries under +15 % (lower bound: no later re-entry simulated) | +2.50 % | +1.19 [+0.91] | +0.23 [+0.06] | −0.16 [−0.33, +0.00] |

Climb entries scored on judge (2,483), by gain at entry (stack: prec v1 17.6 %, good 21.1 %):

| gain | n | prec v1 | prec good | windows caught only by them |
|---|---|---|---|---|
| +12–15 % | 1,406 | 18.9 % | 17.5 % | 188 (2.40 pp) |
| +15–20 % | 670 | 21.5 % | 20.4 % | 73 (0.93 pp) |
| +20 % + | 407 | 24.8 % | 21.0 % | 0 |

## Cuts, and why (judge)

1. **No follow-up notice on a pre-market climb row** (the path is still recorded on the row:
   `also` chip and log line). S1: −4.1 pp volume for −0.15 pp recall, precision v1 still
   significantly up. This is the bulk of the volume over the target.
2. **PRE_REQ +12 % → +15 %.** S1 alone leaves precision_good significantly negative (UB −0.09)
   at +5.9 % volume. The +12–15 % entries are 56 % of the climb entries and the only bucket
   clearly below the stack on precision good (17.5 % vs 21.1 %) and on precision v1. Most of
   their unique recall should survive as a later entry at +15 % (a +20 % window has to pass
   +15 % before its ignition); the 2.40 pp in the table is what is at risk, the S1 + drop row is
   the floor.

Not cut: **l-stack-1** (judge: +3.04 % volume, recall +0.14 [LB +0.07], prec v1 +0.19
[LB +0.12], good +0.03, the only change positive on all three). **`fast`** is not reverted
(above: no stack effect). Regular-hours running is unchanged (v3 only added the pre-market rule).

## Variants (at most two on judge) and the decision rule

- **merge-r3a** = cuts 1 + 2 (branch `contest/merge-r3`). Expected on judge: volume about
  +3–5 %, recall +2–3.5 pp, precision good near zero.
- **merge-r3b**, only if needed, declared from merge-r3a's judge result before it is scored:
  if r3a fails the target on precision good or volume, a stricter climb; if r3a keeps the
  target but loses most of the recall (gain < +2 pp), a milder threshold between +12 and +15 %.
- **Target on judge, with margin:** volume ≤ +8 %, precision good not significantly negative
  (UB ≥ 0), recall and precision v1 LBs > 0. The variant that meets it with the most recall gets
  the one validation look on a fresh 47-day set (Validation sessions not in val47, the newest 47),
  scored once against live-main (e53aa588 overlay; detection-identical to live 2b3f1ce8).
- **Ship rule (owner):** wins judge and validation, volume ≤ +10 %, precision good not
  significantly negative.
