# wk-1 "waking up": flat for a long stretch, then a gradual climb

Owner, 2026-12-28: detect a stock whose price was flat for a very significant part of its session and
that then starts to climb, very gradually, with a volume profile that supports the momentum.

## Was it covered already?

No. Over the full tape of 21 sessions (2026-11-25..12-24), 1,064 stock moments fit the description
with hindsight (90 flat minutes inside 5 %, then +10 % in 20-120 minutes, no 3 minutes holding more
than 40 % of it, at least $100k and 1.5 times the flat stretch's volume):

| | caught during the climb, before +10 % | never rang |
|---|---|---|
| alerts before ec-1 | 23 % | 64 % |
| with ec-1 | 26 % | 62 % |

## The rule

`crates/server/src/early_climb/waking.rs`, once a minute; its header lists every number. Fixed rules, no
model. The numbers were chosen on 84 sessions of 2021-10-29..2024-06-28 (every eighth). There, volume
at 3 times the flat stretch's and building lifts "+10 % before -5 %" from 7 % (volume not supporting)
to 10 %, which is why volume is part of the rule. The last 10 minutes must also trade at the climb's own
average or more, so volume that came and went does not count (training days: 55 % of climbs caught
instead of 56 %). As shipped: 39.8 alerts a day there, 54 % of the climbs caught.

## Result on the 21 sessions (numbers fixed on the training days; rerun for the last-10-minutes condition and
a fix to the "gradual" check, both settled on the training days)

| | before | with wk-1 |
|---|---|---|
| gradual climbs caught before +10 % | 26 % | 60 % |
| alerts a day (phone rules) | 665 | 737 |

New alerts come at a median 6 % above the flat range, 45 minutes into the climb. The Rust rule, fed the
recorded prints of two days, fires in the same minute as the study 143 times of 144.

## What it is not

**Not a trade signal.** 9 % of its alerts reach +10 % before -5 %, 10 % peak at +10 % or more within
three hours, and buying each one is about -0.4 % an hour later, before the spread. Those 21 sessions
were looked at for other rules too: the proof is the sessions from 2026-12-28 on.

## Wiring

Kind `v2.wake`, detector `wk-1`, device switch `modelPick`, live and replay, kill switch
`EARLY_CLIMB=0` (shared with ec-1). Silent on a stock that rang, or got an ec-1 notice, in the last hour;
it never silences ec-1, which was measured alone (`Quiet`).

# fb-1 "burst from flat": the sudden twin

Owner, 2026-12-28: a very flat stock, then all of a sudden a significant burst that continues with
bullish candles, validated by a gradually increasing volume profile.

**Was it covered?** Partly. 249 such bursts in the same 21 sessions (90 flat minutes inside 4 %, then
+10 % within 15 minutes, 60 % of them green, 5 times the flat volume and growing): 59 % rang by the
+10 % mark, counting ec-1 and wk-1; the first alert came at a median +9.7 %; 19 % never rang.

**The rule** (`Sym::burst` in `waking.rs`, once a minute): 90 minutes inside 4 %, out of that range
for at most 10 minutes and now 4-15 % above its top, at least two green minutes and 60 % of them,
within 1.5 % of the burst's high, at least $30k at 5 times the flat stretch's dollars a minute, and the
later half trading at least as much as the earlier. Chosen on the 84 training days: 18.7 alerts a day,
48 % of the bursts there; asking for only +3 % caught the same share with half as many alerts again.

**On the 21 sessions (one look):** bursts alerted in time 59 % -> 85 %, about 35 more alerts a day, at a
median 5 % above the flat range. 13 % reach +10 % before -5 %; buying each one is about -0.6 % an hour
later. Not a trade signal. The Rust rule fires on all 69 of the study's alerts on two raw days, plus 6.

Kind `v2.flatburst`, detector `fb-1`, the rest as wk-1. wk-1 and fb-1 silence each other for an hour.

# Volume must confirm the candles (owner, 2026-12-28, the same night)

"To prevent noise, the gradually increasing volume profile must validate the candles." Both rules now
also ask that volume rises STEADILY: the rank correlation of volume with time (`rising`), at least 0.7
over a climb's stretches and 0.3 over a burst's few minutes; and one minute may hold at most half of a
climb's dollars. A stock whose volume confirms later still
fires, later. These are the shipped numbers; the tables above are before this condition.

| | training days: alerts a day, +10 % before -5 % | 21 sessions: caught in time | new alerts a day |
|---|---|---|---|
| wk-1 | 39.8 -> 28.5, 9.5 % -> 10.0 % | 26 % -> 53 % (was 60 %) | 52 (was 72) |
| fb-1 | 18.5 -> 14.7, 13.3 % -> 14.3 % | 57 % -> 77 % (was 85 %) | 28 (was 35) |

So it removes about a quarter of the new alerts for a small gain in quality. Green-candle volume shares
were tried too and added nothing.

# 30 seconds instead of a minute for fb-1? Tested, not shipped (2026-12-28)

The owner asked for 30-second candles, volume still confirming. 36 variants on the training days. True
30-second candles catch fewer bursts (41 % against 47 % at best). The best was one-minute candles re-read
every 30 seconds at 10 times the flat volume: same catch, 15.9 % against 14.3 % reaching +10 % before -5 %,
19 s earlier on average. One look at the 21 sessions did not confirm the speed: 2 s LATER on average
(31 % earlier, 17 % later), bursts in time 76 % against 77 %, 13 % -> 14 % follow-through (90 % range of
the all-fires difference -0.4 to +3.0 points, so it may be chance), 25 new alerts a day against 28.
Being earlier was the point, so the minute stays.

## Flag break (fl-1), 2026-12-28

The owner asked for flags confirmed by volume. The old `bull_flag_v0` was superseded on 2026-10-21 and
nothing replaced it, so flags only rang by accident, through other alerts.

Rule (`waking.rs` `Sym::flag`), at a one-minute close: a pole of at least 15 % within 10 minutes on
$50K or more; 3 to 15 minutes of rest giving back at most 40 % of it; the first close over the rest's
high; the breaking minute's dollars at least 1.5 times the rest's average minute. Once per 30 minutes.

Chosen from 36 settings on 84 sessions of 2021-10..2024-06, then looked at once on the 21 sessions of
2026-11-25..12-24:

| | a day | +10 % before -5 % | -5 % first | average |
|---|---|---|---|---|
| 2021-2024 | 5.1 | 30.7 % | 61.9 % | -0.01 % |
| 2026 | 14.9 | 25.3 % (90 % range 22-29 %) | | -0.39 % |

Better than the other alerts' 17 %, still not an edge. 77 % of them come within 2 minutes of some other
alert, but only 13 % within 2 minutes of a pullback trigger: what is new is that the notice says it is a
flag. Requiring the flag's own volume to dry up scored worse (25-27 %) on 2021-2024, so it is not asked.
The Rust rule on raw prints fired at the study's minutes for 55 of 56 on three days, plus 2 of its own.

## The AI panel's model, 2026-12-28

b-good-2 said 40-46 % and 17.6 % of 165 picks came true (12-17..12-24), the same as those stocks at
other times. l-stack-1's 365 picks: 23.0 % against 14.4 %. By the panel's own outcome rule (no slippage)
26.6 % of 384 (90 % range 22-30 %), where its raw score said 31 %.

The panel now shows l-stack-1's picks with `lstack::odds`. The fit is nearly flat (slope 0.26, 90 % range
-0.16 to 0.64): fitted on one half of the sessions and tested on the other, one flat rate did as well.
So the odds are honest on average, and the order of the picks says little. These sessions also set the
odds, so only days from 2026-12-29 can confirm them.
