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
