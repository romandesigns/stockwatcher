# Ross selection quality v1: observation before selection changes

Owner request, 2026-12-29: strengthen the quality of stocks reaching the Ross
Panel before implementing the parallel Blood engine. The price band remains
**$0.10–$25 inclusive**. The objective is stock selection, not automated entries,
exits, position sizing or a reproduction of a presenter's account returns.

## Baseline and boundaries

Baseline: `83f3d626a06e5bdaf934c9dfdc27a76016908870`, pillars-v6,
ross-panel-v1 (news required) or the explicitly selected news-optional v2.
Keep existing policy files, membership, ranking, alerts and frozen research
unchanged during measurement. A retained member is not necessarily qualified
now. Evidence of news is not evidence of favorable news. A T1 halt is pending
news, and an offering warning is independent of the headline that passed news.

The supplied Ross Cameron captions motivate candidate measurements; they do
not validate thresholds or identify an exact scanner RVOL denominator. Do not
import a $2–$20 restriction, a mandatory 25-million-share floor, a return target,
or a candle rejection rule from illustrative examples.

## Measurements to expose at the existing causal decision cutoff

- Current five-pillar qualification and the reasons any retained pillar is
  failing or unknown; news-optional membership must remain visibly distinct.
- Coverage/integrity status accompanies RVOL and rotation; daily shares are not yet exposed. Float rotation is meaningful only
  with usable actual float and a trustworthy day numerator. Shares outstanding
  are not float. Missing, stale, future, incomplete or ambiguous inputs must not
  produce an apparently exact rotation or a zero standing for missing evidence.
- Daily RVOL explicitly means cumulative shares divided by the previous 30
  comparable sessions' mean full-day volume. It is not same-time RVOL.
- Existing one-minute movement and distance from the known day high, with
  unavailable momentum kept unavailable.
- Catalyst provider, publication time and source-reported favorability, including
  undetermined/mixed/adverse states, without inferring sentiment from price. Current production adapters report undetermined, not a validated sentiment classification. Missing classification stays distinct from undetermined.
- Existing dilution and pending-news warnings.

These are selection evidence, not a combined quality score or forecast.

## Candidate evaluation, separate from this observation release

Before examining future outcomes, freeze exact candidate definitions for
recent-volume persistence, pullback selling pressure, float rotation, catalyst
classification and tradability. First audit whether the archive contains
point-in-time quotes, float and news revisions. Missing liquidity is not good
liquidity. Retrospectively fetched evidence cannot be backdated into eligibility.

Compare each candidate against the unchanged baseline on the same ordered
events. Include rejected and held candidates, not only delivered alerts or
eventual winners. Record symbol, trading date, policy identity, decision cutoff,
input evidence identity, missing reasons, membership episode and decision.

Report panel stock-minutes, unique stocks, admissions/removals, retention,
time-to-attention, missed qualifying movers, later adverse excursions and
continuation, plus data coverage. Use predeclared horizons and outcome rules;
cluster uncertainty by trading day. Do not merge different existing outcome
definitions into a single success rate. Analyze price and session strata,
including sub-dollar stocks, without changing the owner's band.

Previously inspected sessions are exploratory. Reserve fresh sessions after
the candidate freeze; do not tune on the holdout, access sealed H2, or claim
profitability from gross price paths. If execution is evaluated separately,
include spread, available liquidity, costs and slippage.

Admission/ranking changes require demonstrably better selection at an agreed
alert/panel burden, not merely fewer stocks. Keep a versioned off switch and
baseline comparison. The prior `mp5-wick-v1` study did not establish improvement;
its blocking filter remains off.

## Verification and release evidence

Test missing/future/stale evidence, corrections and cancels, outstanding-only
float fallback, coverage, restart/history pending and live/replay isolation.
Test shared web/mobile wording and older-server compatibility. Replaying the
same events must retain baseline membership/ranking. Measure work per barrier
and serialized-row growth before deployment. Source tests and CI are not
installed-device proof or fresh-session strategy validation.

## Implementation status

`ross-evidence-v1` adds presentation-safe RVOL on members, near rows and
Favorites, an explicit lower-bound label for incomplete coverage, actual-float
rotation observations, source-reported catalyst state, and retained-policy
membership wording through the existing shared values card/sheet. Raw pillar
decisions and frozen policy definitions remain unchanged. Existing tests cover
replay, corrections, membership and history; new tests cover the observation
helpers, a real engine panel, near-row serialization, and client unknown/bound
wording. Separate fresh-session selection efficacy and installed-device review
remain outstanding. No admission/ranking improvement is claimed by this patch.

Second correctness slice: unranked rows do not advertise raw diagnostic recent
returns as current momentum. A pending history or known partial coverage also
withholds distance from the day high, including the nested legacy fallback.
A missing one-minute endpoint alone preserves an independently known high.
Halts hide current momentum; a halt does not override known partial coverage.
Admission and ordering criteria remain unchanged.

Open provenance audit: `window_untrusted` is broader than price momentum. The
revision rebuild checks the earliest of the retained setup-bar and price-window
starts. Do not use this coarse flag as a new ranking gate without distinguishing
which endpoint history is actually unprovable. This patch does not claim to
resolve that separate audit or establish forward selection efficacy.


Revision-extremum follow-up: an unresolved correction or cancellation that
could remove the known day high, or introduce a higher OHLC price, makes that
extremum unreportable. It does not invent a replacement high. Lower-price busts
and non-OHLC replacements do not taint an otherwise known high. Existing
net-of-unplaced volume admission remains unchanged. The separate ledger-cap
price-endpoint proof requires its own regression and investigation.
