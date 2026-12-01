# Round 2, contestant D3 (detectors, learned models): CLAIM

Written 2026-12-01 ~01:45 ET. Branch `r2/d3`, head **`191369ce`**, worktree `E:\sw-wt\r2-d3`, referee key
`r2-d3`, baseline key **`contest-merge`** (870b9add). Declaration: `round2\D3\DECLARATION.md` (committed in
`ecc94fd5` before any score).

## Result in one line

**l-stack-1 (config R1) wins on the 56-day `quick` list** against `contest-merge` under the round-1 win rules,
both as the combined stack (`win_alerts: true`) and as a new detector (`detectors_vs_baseline.lstack.win: true`,
placebo passed). This is the quick list. The official 168-day `judge` pass has **not** been run. Under the
owner's judging order (01-PLAN.md, 2026-11-29 22:00 ET), the judges run it for the best entry in the area.

Referee output: `E:\sw-contest\referee\scores\r2-d3\alerts-quick\alerts.json` (and `alerts.parquet`).
`baseline.key == "contest-merge"` was checked. The build head is `191369ce`, the tree is clean, and the
referee seal `12c950ec...a338` was verified before the score and again afterwards.

## What changed

There is one new detector, `l-stack-1` (notice kind `lstack`, data kind `model.pick`), in
`crates/server/src/lstack/`. It does not replace anything: it adds picks on top of the stack
(augment-not-replace).

- **Candidates.** It reads only the notices the live market already computes but no default switch sends:
  Signals triggers, breakouts, Halt watcher gauges and the cut Run +20% rows.
- **Lanes.** Two frozen XGBoost models score each candidate from 29 features of that day's notice stream so
  far:
  - lane B (recall): stocks with no default-sent alert yet today;
  - lane A (precision): any candidate.
- **Picks.** A pick is re-offered as an `lstack` notice at the source notice's instant and price. The online
  rule is at most 1 pick per stock per day, 600 s apart, with capA 20 and capB 15 a day.
- **Fit.** The models were fit on dev48 = `train[2::28]` ∪ `train[1::28]`, both disjoint from judge. θA and θB
  come from out-of-fold scores at rateA 25 and rateB 10 a day.
- **Switches.** The detector is behind the device's model-picks switch and its own detector switch, both on
  by default.
- **No new inputs.** It uses no NBBO quotes and no data outside Train.

## Referee numbers: quick (56 days), candidate vs contest-merge

Combined stack (`vs_baseline`):

| Metric | contest-merge | r2-d3 | Δ | 95 % bootstrap (LB … UB) |
|---|---|---|---|---|
| Alerts/day | 242.61 | 252.54 | **+4.09 %** (limit +10 %) | |
| Precision v1 | 16.97 % | 17.29 % | **+0.316 pp** | **+0.185 … +0.449 pp** |
| Recall (2,572 windows) | 31.22 % (803) | 31.42 % (808) | **+0.194 pp** (+5 windows) | **+0.038 … +0.398 pp** |
| Precision good-v1 | 20.58 % | 20.65 % | +0.072 pp | −0.070 … +0.218 pp (not gated) |
| Lead p50 | 1,177 s | 1,203 s | +26 s | (not gated) |
| Net/trade v1 | −2.943 % | −2.939 % | +0.004 pp | |

Folds (chronological, not gated):

| Fold | ΔPrec v1 | ΔRec |
|---|---|---|
| 1 | +0.234 pp | 0 |
| 2 | +0.306 pp | 0 |
| 3 | +0.615 pp | 0 |
| 4 | +0.162 pp | +0.524 pp |

Precision is up in all four folds. **Recall comes entirely from fold 4**, so `folds_both_up` is 1.

Per detector (`detectors_vs_baseline.lstack`, new detector, add-on to the baseline stack):

| Metric | Value |
|---|---|
| Picks | 558 in 56 days (9.96/day) |
| Stack Δvolume | +4.10 % |
| ΔPrec v1 | +0.307 pp, LB **+0.179 pp** |
| ΔRec | +0.194 pp, LB **+0.038 pp** |
| Placebo | 558 same-stock-day random bars. Candidate vs base∪placebo: ΔPrec v1 +0.645 pp, LB **+0.487 pp** (passes) |
| `win` | **true** |
| Move profile | 18 catching alerts; 33 % before move start; move remaining p50 57 % (the stack's own detectors run 9–16 % before start, about 54 % remaining) |

Other detectors show `changed: true` only through the known ~1 s replay jitter (fast, followup, shelf: Δvolume
−0.007 %, ΔRec 0, `win: false`). No other stream moved.

## Checks beyond the score

- **Rust/research parity on the referee's own replays** (`E:\sw-contest\r2\d3\parity_quick.py`, declared):
  all 56 quick days, 643 Rust `lstack` notices against 643 offline picks from `feat.py` + the frozen R1
  models + `online_rule`. **643/643 match, 0 only-Rust, 0 only-Python.** Output: `E:\sw-contest\r2\d3\parity-r2-d3.json`.
  - 643 notices against 558 scored alerts: the scorer drops picks outside the universe or dedupes them on
    (day, sym, a_ns).
- **Unit tests.** `cargo test -p stockwatcher-server --lib` gives 694 passed, 0 failed, 11 ignored (none of
  them new). The tests include `lstack::tests::parity_with_the_research_rows_margins_and_picks`, which checks
  bit-identical float32 rows, margins and picks. Log: `E:\sw-contest\r2\d3\libtest.log`.
- **Privacy and test diff vs 870b9add** (`r2compare.py privacy`): **pass**. No secrets, no new hosts, no
  referee files touched, 0 test lines removed and 4 added.
  - The one flagged "skip" is `.lines().skip(1)` in the parity test. It skips the CSV header, not a test.
- **Not run by D3: the gate** (CI plus the golden20 diff under the repeatability rule). It needs a replay slot,
  and the judges run it on the finalists.

## Trials used

Every trial counts. 4 of the declared 25 were used, plus R1:

- E1–E3: dev24 offline exploration, recorded in the declaration.
- S1–S4: the declared dev24b holdout screen.
- R1: one referee config.
- R2 (reserved for a fault) was **not** used.

## Failures and caveats (read these)

1. **R1 did not qualify under my own declared selection rule.** On the unseen dev24b screen, none of S1–S4
   had ΔPrec v1 LB > 0. The LBs ran from −0.16 to −0.20 pp, with ΔRec LB +0.09 to +0.20 pp and volume
   +3.8 to +5.5 %. The fallback rule (largest min(ΔPrec LB, ΔRec LB)) picked S3 (rateA 25, rateB 10).
   - It went to the referee labelled as a non-qualifier, as declared (`E:\sw-contest\r2\d3\selected.json`).
   - The quick result is better than the dev screen, partly because R1 was refit on 48 days rather than 24.
     Quick may also simply be a favourable sample.
   - **The judge pass is the real test**, and a precision LB this close to zero on dev24b is a reason to
     expect it could shrink.
2. **The recall gain is small and concentrated.** It is +5 windows on quick, all in fold 4, with a recall LB of
   only +0.038 pp. Most of the value is precision from lane A (re-alerts on already-alerted stocks), which
   adds no recall or lead.
3. **b-good-2 is absent from the referee** (silent on Train). Live, b-good-2's picks will count as sent notices
   in the model state, and the real stack will overlap with lane B more than the referee shows. The live gain
   may be lower.
4. **Breakouts.** Desktop users who enabled breakouts already receive some of these candidates. The features
   use the fresh-install verdict, as the referee does.
5. **n-seq-1 (BACKLOG B5) was not run (0 trials).** It is a tag, not a sender, and it depends on NBBO quotes
   and b-good-1 output the referee does not have. It is also in-sample on judge. Declaration §1 explains
   this; B5 stays for the live b-good-1 ledger.

## Trade-offs

- **Cost:** +4.1 % alerts (about 10 more a day).
- **Gain:** about +0.3 pp precision and about +0.2 pp recall on quick.
- **Compute:** about 550 candidate notices a day go through two depth-3, 300-tree models, which is negligible.
  It runs in Rust in the server (heavy-work-in-Rust rule).
- **Size:** the model files add about 16k lines of text (`l-stack-{a,b}.xgb.txt`) to the server crate.

## Rollback

- **Live:** turn off the l-stack-1 detector switch (or the model-picks switch) in Settings → Detectors. The
  stack goes back to exactly contest-merge, because lstack only adds notices.
- **Code:** revert `191369ce`, `3e0fd1c8` and `ecc94fd5` on top of 870b9add. `crates/server/src/lstack/` is
  self-contained.

## Files

- Score: `E:\sw-contest\referee\scores\r2-d3\alerts-quick\alerts.json`
- Replays: `E:\sw-contest\referee\runs\r2-d3\alerts\<day>\`
- Build: `E:\sw-contest\referee\overlay\r2-d3\build.json`, `E:\sw-contest\r2\d3\inject.log`
- Research, dev screen, selection and parity: `E:\sw-contest\r2\d3\`. Its scripts are mirrored in
  `E:\sw-wt\r2-d3\research\contest-r2-d3\`.
