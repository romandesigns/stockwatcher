# merge-r3 declaration addendum (2026-12-07 ~02:15 ET, written before any validation look)

## merge-r3a on the 168 judge days vs live-main (scored 02:01 ET)
volume +5.41 %, recall +1.92 pp [LB +1.56], precision v1 +0.37 pp [LB +0.22], 4/4 folds, win_alerts true,
precision_good -0.13 pp [LB -0.30, UB +0.04] (not significant), lead p50 -88 s.
Per detector: running +3.76 % vol / +1.74 pp rec / good -0.03; lstack +3.09 % / +0.17 pp; followup -0.64 % vol,
good -0.16 [UB -0.06]; fast -1.13 % / -0.18 pp; pullback +0.26 pp; rw-mp5-1 -0.06 pp.
=> meets the declared judge target (volume <= +8 % with margin, precision good not significantly negative, LBs > 0).

## r3b: not run (judge evidence)
The declared r3b trigger "keeps the target but loses most of the recall (< +2 pp)" is touched (+1.92 pp, about half of
merge-r2's +3.91). A milder threshold was checked on judge first (judge_sim3.py, merge-r2's judge stream): the climb
entries between +13 and +15 % have precision good 11.9-18.0 % (stack 21.1 %), and the S1 what-ifs put precision good
significantly negative at every milder step (UB -0.08 at 13 %, -0.05 at 13.5 %, -0.03 at 14 %, +0.004 at 15 %). r3a ran
+0.03 pp better on good than its what-if at 15 %, not enough to clear 14 %. A milder r3b would buy roughly +0.4-0.8 pp
recall at the likely cost of the precision-good target, so merge-r3a is the chosen variant for the one validation look.
