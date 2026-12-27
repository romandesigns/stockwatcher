# ec-1 "early climb": measurements behind `crate::early_climb`

2026-12-27. Goal: ring earlier on stocks that go on to climb 20 % and more, without changing any
alert that already works.

## What was wrong

A "run" is a stock whose price reaches 1.20 × the lowest print of the prior 60 minutes, on at least
$100k and 50 prints, from a base of $0.10–$25. Counted over the full recorded tape of 21 sessions
(2026-11-25..12-24), so stocks that never alerted are in the denominator: 2,890 runs, 137 a day.

| Phone rules before ec-1 | |
|---|---|
| rang before the stock was up 20 % | 55.7 % |
| rang while it was still under +12 % | 17.4 % |
| rang at least 5 minutes before +20 % | 31.9 % |
| same, 09:30–10:00 runs / climbs of 30+ minutes | 51 % / 48 % |

The median run takes 21 minutes from +5 % to +20 %, so the miss was the rules, not the speed.

## The rule

`logic.rs` on 15-second bars. A candidate closed 5–20 % above its 60-minute low at a new 5-minute
high, on at least $20k and 20 prints in 5 minutes. A gradient-boosted model over 32 facts known at the
bar's end scores it; at 0.198 or more it fires, once an hour a stock. The target was "+10 % before −5 %
within 30 minutes, after slippage". Fitted on 2021-10..2022-12, configuration and threshold chosen on
2023, checked on 2024-01..06. Target, budget and pass rule were written down before fitting. The
sealed 2025-04..09 sessions were not opened.

## Result on the 21 sessions (one look)

| | before +20 % | under +12 % | ≥5 min ahead | extra notices a day |
|---|---|---|---|---|
| before | 55.7 % | 17.4 % | 31.9 % | – |
| with ec-1, as shipped (`Quiet`) | 63.1 % | 20.9 % | 36.5 % | 51 |

| with ec-1, after the phone's "Group repeat alerts" | 62.1 % | 20.4 % | 36.0 % | 44 |

The runs it newly catches were up a median 14 % with 16 % left to their top, about 6 minutes before
+20 %. The numbers come from `logic.rs` itself fed the recorded prints in arrival order.

Controls at the same number of notices: a random early mover catches 57.3 % (2.7 % of its notices reach
+10 % first), "biggest 60-minute gain" 69.9 % but with only 7 % left to the top, "biggest 5-minute gain"
64.9 % with 12 % left. So "caught before +20 %" alone rewards ringing at +19 %; read it with the
distance left.

## What it is not

- **Not a trade signal.** 17 % of its notices reach +10 % before −5 % (all rings: 16.7 %); buying every
  one loses about 2.3 % after slippage, before the spread.
- The 21 sessions had been used for earlier choices of other rules. The proof is the sessions from
  2026-12-28 on: at least 20 of them and 100 notices before judging it.

## Two decisions in the wiring

- ec-1's notices never enter Opportunities, l-stack-1 or b-good, which were built on a stream without
  them (`Quiet::take`).
- It stays silent on a stock that rang in the last hour (`Quiet::admit`), by the default switches.
  Counting breakouts and halt gauges as rings, or every held notice, moves the catch by at most
  half a point.
