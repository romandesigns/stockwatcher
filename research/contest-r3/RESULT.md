# merge-r3a result (2026-12-07)

| set | volume | recall [LB] | precision v1 [LB] | precision good [LB, UB] | folds | lead p50 |
|---|---|---|---|---|---|---|
| judge (168 Train days) | +5.41 % | +1.92 [+1.56] | +0.37 [+0.22] | -0.13 [-0.30, +0.04] | 4/4 | -88 s |
| val-fresh47 (2024-12-30..2025-03-31, the one look) | +5.95 % | +2.04 [+1.56] | -0.05 [-0.27] | -0.29 [-0.47, -0.11] | 3/4 | -143 s |

Baseline: live-main overlay e53aa588 (detection-identical to live 2b3f1ce8). Scores:
E:\sw-contest\r3\scores\merge-r3a\alerts-judge-vs-live-main, E:\sw-contest\val\scores\merge-r3a\alerts-val-fresh47.

**Verdict: NO SHIP.** Wins judge, fails validation: precision v1 not significantly up and precision good significantly
down (running: good -0.17 [UB -0.08] on validation, -0.03 on judge). Recall gain (+2 pp) and volume (+6 %) replicate;
the precision cost of the pre-market climb does not go away at +15 %. The validation look for val-fresh47 is used.
