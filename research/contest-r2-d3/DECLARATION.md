# Round 2, contestant D3 (detectors, learned models): DECLARATION

Written 2026-11-29 ~13:30 ET, **before any referee score of any D3 config** and before any dev24b result
exists (its baseline replay was still running). Branch `r2/d3`, worktree `E:\sw-wt\r2-d3`, referee key
`r2-d3`, baseline key `contest-merge` (870b9add). Research scratch: `E:\sw-contest\r2\d3\`.

## 0. Data rules I follow

- Train only. Every day file is opened through the referee's `common.train_day` guard (imported read-only).
- **Development days are disjoint from `judge`:**
  - `dev24` = `train[2::28]`, 24 days. These are round 1's C2 dev days, replayed under the sealed hook at
    key `c2-dev`. That key is 4c7cc928 plus a declaration-only commit, so its notice path is the round-1
    baseline's: MERGE.md shows zero notice change from 4c7cc928 to 870b9add beyond one-second jitter.
  - `dev24b` = `train[1::28]`, 24 days. These are new baseline replays at key `contest-merge`, under one slot,
    owner `r2-d3`.
  - Neither list shares a day with `judge` (checked in code).
- The `quick` table was opened once, for **diagnosis only**: what the stack's unsent notices could add
  (`diag_unsent.py`). Nothing was fitted on it. No judge-day number is used for any choice.
- No NBBO quotes, no Validation, no holdout, nothing on or after 2026-10-21. The models read only the
  notices the live market already offers.

## 1. The neural near-miss n-seq-1: not scoreable in this referee (raised first, per raise-data-gaps-first)

n-seq-1 (`60-neural/finalists/n-seq-1.json`) is a **confidence tier over b-good-1's tag**. It cannot be
honestly scored or won in round 2, for four independent reasons:

1. **It sends nothing.** It re-ranks alerts that are already delivered, as b-good-1's tag does, so the
   alert set and therefore stack precision and recall are unchanged by construction. A tier can only remove
   alerts if it is used as a filter, and a filter cannot raise recall (the win rule needs ΔRec LB > 0).
2. **The referee does not capture b-good-1.** REFEREE.md §5 says b-good is silent on most of Train under the
   live path, and the tag is set by the spread stage, which the hook does not run.
3. **Its signal is the NBBO channels.** N-seq.md says "the rich channels are the signal": spread, imbalance
   and quote age. Rule 8 forbids research-only NBBO quotes for detectors, because they exist only on mover
   days.
4. **It is in-sample on judge.** It was refit on 2021-10-29..2024-04-24, which contains 156 of the 168 judge
   days, and calibrated on 2024-05-02..06-28, which contains 10 more.

**Decision: n-seq-1 is not run** (0 trials). Its reported +0.5 pp tier precision is a property of a tag, and
this referee cannot measure a tag. B5 should be judged on the live b-good-1 ledger after b-good runs live
(owner option A), not here.

The same logic rules out pure stacking filters over the existing detectors: they can raise precision but not
recall. Anything in my area that can win has to **add** alerts that catch movers.

## 2. Hypothesis: a learned stacker over the stack's own unsent notices (`l-stack-1`)

The live market already computes about 550 notices a day that no default switch sends: Signals triggers
(about 170/day), breakouts (about 155/day), Halt watcher gauges (about 42/day) and the cut "Run +20%"
rows (about 6/day). On dev24 (diagnosis, `diag_unsent.py`):

- These notices catch runner windows the stack misses: triggers 85, Halt watcher 19, rw-mp5-1 failures 12.
- Sending them all fails on precision (v1 11–16 %, against the stack's 17.6 %).

**H1.** Two small XGBoost models that read only the notice stream can pick a few of them each day, so that
the union with the stack raises **both** precision v1 and recall, within +10 % volume:

- lane A (precision): any candidate;
- lane B (recall): a candidate on a stock with no default-sent alert yet today.

**Inputs.** 29 features, all functions of the notices offered so far that day, in offer order:

- the candidate's kind, log price and minutes since 04:00 ET;
- `from_flag_pct` and the Signals sequence number;
- per stock: counts by kind, the number of default-sent notices, seconds since the last notice, the last sent
  notice and the first notice, price ratios to the first, max, min and last notice, a sent notice within 30
  min, and notices in the last 5 and 30 min;
- market-wide: notices and sent notices in the last 5 min.

Crossings, halted/resumed and its own picks are excluded from the state. Because the inputs are the offered
notices themselves, the Rust port has **exact input parity by construction**. `crates/server/src/lstack/tests.rs`
replays a recorded day and demands bit-identical float32 rows, margins and picks against the research's
`feat.py`.

**Target and model.** v1 HIT. XGBoost `binary:logistic`, 300 trees, depth 3, η 0.05, subsample 0.8,
colsample 0.8, min_child_weight 5, seed 1. These are fixed and not tuned.

**Online rule (fixed).**

- At most 1 pick per stock per day, 600 s apart.
- Lane B is tried first when the stock has no sent alert today: score ≥ θB, at most capB = 15 a day.
- Otherwise lane A: score ≥ θA, at most capA = 20 a day.
- θ is set on out-of-fold scores (4 chronological day folds within the fitting days) so that rateA and rateB
  candidates a day clear it.
- Each pick is re-offered as a new notice kind `lstack` (detector `l-stack-1`, data kind `model.pick`) at the
  source notice's instant and price. It sits under the device's model-picks switch and its own detector
  switch, both on by default.

## 3. Trials (at most 25; every one counts, losers included)

### Development screen (offline, dev days only, no replay of D3 code)

Already run while designing, on dev24 only (chronological 4-fold OOF), recorded here as exploration
trials E1–E3:

| Trial | Script | What |
|---|---|---|
| E1 | `screen.py` | lane-A-style picks only. They raise precision but add no recall. |
| E2 | `screen.py` | candidate filters × targets (hit / in-window / both) |
| E3 | `combo.py` / `screen2.py` | two lanes, a grid of rates and caps |

**Declared holdout screen (S1–S4).** The models are fit on **dev24 only**, θ comes from dev24 OOF, and the
rule is applied to the **unseen dev24b** with capA 20 and capB 15 (`final.py` + `holdout.py`):

| Trial | rateA | rateB |
|---|---|---|
| S1 | 15 | 10 |
| S2 | 15 | 15 |
| S3 | 25 | 10 |
| S4 | 25 | 15 |

**Selection rule (declared now).**

- Among S1–S4 with dev24b ΔPrec(v1) LB > 0 and volume ≤ +8 %, take the largest dev24b ΔRec LB. On a tie,
  take the larger ΔPrec LB.
- If none qualifies, take the trial with the largest min(ΔPrec LB, ΔRec LB). It still goes to the referee,
  labelled as a non-qualifier, and the claim says so.

### Referee configs

| Config | What | Days |
|---|---|---|
| **R1** | The selected (rateA, rateB). Models **refit on dev48** (dev24 ∪ dev24b), θ from dev48 OOF, frozen into `l-stack-{a,b}.xgb.txt` and committed. | `quick` first: the no-regression check plus a parity check that the referee's `lstack` alerts equal `feat.py`'s offline picks on the same replays. Then `judge`, the official pass, as replay slots allow. Every call uses `--base contest-merge`. |
| R2 | Reserved for a build, parity or compute fault in R1 only: the same config, fixed. Never a re-tune after seeing quick. | — |

Win rules: as in 01-PLAN.md §6. l-stack-1 is a **new detector id**, so it needs the placebo
(`referee.py score` runs it). If R1 does not beat contest-merge under those rules, CLAIM.md says "no win".

## 4. Known differences and trade-offs (declared up front)

- **b-good-2.** Live, b-good-2's picks count as default-sent notices in the state. They are silent on Train
  in the referee, so the models never saw one, and the referee's stack has no b-good-2 to overlap with. The
  live value over the real stack (b-good-2 included from 11-30) may therefore be lower than the referee
  shows.
- **Breakouts are not sent by default but are on for desktop users who enabled them.** The state uses the
  fresh-install verdict (the referee's definition), not each user's own switches.
- **Lead time.** A lane-A pick re-sends an already-alerted stock: it can raise precision, but it adds no
  recall or lead. Lane B is where recall comes from.
