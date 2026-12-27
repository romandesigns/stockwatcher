# Simulated chart trading (paper broker)

## Fill audit snapshot (additive, version 1)

Every new simulator fill carries an optional `audit` block, in both `paper.fill` and the retained
`paper.state.fills`, so an unexpected fill can be explained afterwards from the order's own terms:

```json
{"version":1,"priceMicros":"16150001","orderType":"stop","stopPriceMicros":"16150000","limitPriceMicros":null,"createdAt":1800000000000,"placedSeq":"41","fillSeq":"42"}
```

- Prices are exact micro-dollar integers as strings (JSON numbers would round them). Stop and
  limit are the values **in effect at execution**, after any modify, not the original submission.
- `createdAt` is the provider clock at placement (virtual in replay, wall in live), `null` when no
  clock had been published (the order's own `createdAt` keeps its `0` sentinel). The fill's `t`
  stays the filling trade's execution time.
- `placedSeq` / `fillSeq` are this process's account state sequence at order creation and at the
  fill (all fills of one `on_trade` share one). They order account changes only, not market
  admission, and survive account resets.
- Older fills and Alpaca paper have no block; missing fields mean unknown, never a default.

The snapshot lives and dies with the
fill (200 retained, cleared on reset); it is not a durable order journal and keeps no modification
history, trigger-print identity or receive times.
Status: contract, 2026-10-17. Owner decision: chart trading in this phase is **simulator only**. Orders
fill inside our own server against the replay (or live) tape. No broker, no keys, no money, and nothing
leaves the process. Every message carries `"simulated": true` so no client can mistake it for a real
account. Real routing can later sit behind the same messages.

**Since 2026-10-30 it does:** the live market can route these same messages to the owner's Alpaca
PAPER account instead (Settings → Trading). Frames then carry `simulated: false`,
`broker: "alpaca_paper"`; the simulator's carry `broker: "simulator"`. Contract and safety rules:
[alpaca-paper.md](alpaca-paper.md). Replay is always the simulator.

## Where things live

| Piece | Location | Notes |
|---|---|---|
| Matching, orders, positions | `crates/paper-broker` (pure, deterministic) | No I/O, no clock of its own: it is fed trades and the virtual time |
| Wiring | `crates/server` (`market.rs` feeds it every tape trade; `ws.rs` parses commands and broadcasts state) | One paper account per server process (single-user app behind the API token) |
| TS wire types, order-line layout, hit testing | `packages/chart-core/src/trading.ts` | Chart-only logic, no transport |
| Order lines, drag-to-modify, cancel, order ticket UI | `packages/chart-web`, `packages/chart-native` | The chart emits intents; the host app sends them |

## Client → server

```jsonc
{ "type": "order.place", "clientOrderId": "c-1697", "symbol": "SMPL", "side": "buy",
  "orderType": "limit", "qty": 100, "limitPrice": 3.38 }
// orderType: "market" | "limit" | "stop" | "stop_limit"
// limitPrice: required for limit and stop_limit; stopPrice: required for stop and stop_limit
{ "type": "order.modify", "id": "o-7", "limitPrice": 3.36 }   // any of qty, limitPrice, stopPrice
{ "type": "order.cancel", "id": "o-7" }
{ "type": "paper.reset" }                                      // flat account, all orders gone
{ "type": "paper.trades.clear" }                               // the past trades list emptied, the account as it was
```

Prices are dollars as JSON numbers. The server converts them to micro-dollars and **rejects** any price
that is not on the tick grid: $0.01 at or above $1.00, $0.0001 below (the Reg NMS sub-penny rule). The
chart snaps dragged prices to that grid, so a rejection means a client bug. `qty` is a positive whole
number of shares, at most 1,000,000.

## Server → client

`paper.state` is broadcast to every connection after any change, and sent once right after `welcome`.
It is the whole truth, so clients replace their copy and never merge.

```jsonc
{ "type": "paper.state", "simulated": true, "seq": 12,
  "account": { "startingCash": 100000, "cash": 99662, "realizedPnl": 0 },
  "orders": [ {
      "id": "o-7", "clientOrderId": "c-1697", "symbol": "SMPL", "side": "buy", "orderType": "limit",
      "qty": 100, "filledQty": 0, "avgFillPrice": null, "limitPrice": 3.38, "stopPrice": null,
      "status": "open",            // "open" | "triggered" | "filled" | "cancelled" | "rejected"
      "rejectReason": null,        // e.g. "sub_penny", "bad_qty", "unknown_symbol", "missing_price", "not_open"
      "createdAt": 1760540400000,  // virtual clock, epoch ms
      "updatedAt": 1760540400000 } ],
  "positions": [ { "symbol": "SMPL", "qty": 100, "avgPrice": 3.38, "realizedPnl": 0 } ] }
```

- `orders` holds every open or triggered order, plus finished ones from the last 50 status changes, so a
  client can show a fill or a rejection that just happened.
- A position `qty` is signed: shorting is allowed in the simulator. A flat position is dropped from the
  list, but its realized P&L stays in `account.realizedPnl`.
- Unrealized P&L is not sent. Clients compute it from the last trade they already have.

`paper.fill` is sent alongside `paper.state` for each fill, so clients can play a haptic cue or show a
toast without diffing:

```jsonc
{ "type": "paper.fill", "simulated": true, "orderId": "o-7", "symbol": "SMPL", "side": "buy",
  "qty": 100, "price": 3.38, "t": 1760540412345 }
```

A malformed or unknown command gets the existing `error` message (`code: "bad_order"`). A well-formed order
that fails validation is created with `status: "rejected"` and a `rejectReason`, so the rejection shows up
in state.

## Realism (owner, 2026-12-26)

An audit bought $3.56M of a small cap on the $100,000 account, filled at once at the last print. Now:

| Rule | What happens |
|---|---|
| **Cash only** | An order that costs more than `account.buyingPower` is `rejected` with `insufficient_buying_power` (and `paper.state.notice` says so, once). Judged at its limit, its stop, or the last print (the market's last price before the simulator has seen one); other working entries reserve their cost. Shorts are still allowed, inside the same cash: their proceeds are not spendable. Closing a position never needs cash |
| **The spread** | A market order or a hit stop buys at the estimated ask and sells at the estimated bid, never better than the print |
| **Size** | A print fills at most the shares it traded; the rest keeps working (`open` with `filledQty`, or `triggered` for a hit stop). If the price outruns the cash, the rest is `cancelled` with `insufficient_buying_power` |

**The estimate.** When an order is placed the server asks Alpaca for the stock's quotes in the last
minute of this market's own clock (`Market::paper_submit`; works for replayed days) and hands the
spread to the broker. At a fill, the range of the last 5 prints (10 s at most) is widened evenly to
that spread. Checked against 28,822 recorded NBBO quotes (147 stock-days, 2026-12-22/23), error
against the real ask or bid, average: 2 bp with the quote of the moment, 9-20 bp with one five
minutes old, 64 bp too cheap from the prints alone, 90 bp too cheap at the print (as before). With no
quote (overnight, no keys, `ALERT_SPREAD=0`) the prints alone decide, so a fill is then optimistic.

**What is still not modelled:** the queue at a limit, hidden size, a stop's spread when it widened
after the order was placed, fees, borrow for shorts, and an open loss on a short (it does not reduce
buying power until covered).

**One order, one fill record.** `paper.fill` goes out when an order finishes, for the whole order at
its average price; `paper.state.fills` keeps one entry per order, updated while it fills. Part fills
are broadcast at most every 250 ms.

**Brackets.** The exits open on the entry's first shares and cover what it has bought. The first exit
to act cancels the rest of the entry; a target's part fill comes off the stop's `qty`; a hit stop
cancels the target. Cancelling a part-filled entry keeps its exits, for the shares it bought.

## Matching rules (deliberately conservative)

The broker only sees **price-qualifying trades**, the same filter that updates OHLC
(`trade_effect(...).updates_ohlc`). Volume-only prints such as odd lots and average-price trades never
fill or trigger anything.

| Order | Fills when a qualifying trade prints at P | Fill price |
|---|---|---|
| market | the first trade after it was placed | the estimated ask (buy) or bid (sell) |
| buy limit L, waiting below the market | P **< L** (traded through; a touch at L does not fill) | L |
| sell limit L, waiting above it | P **> L** | L |
| limit already at the market when it arrives | the estimated ask (buy) or bid (sell) is within L | that ask or bid, never L; once a print is outside L it waits like the rows above |
| buy stop S | P ≥ S triggers it, and it fills on the same trade as a market order | as a market order |
| sell stop S | P ≤ S | as a market order |
| stop-limit S/L | P crosses S: becomes a limit L (status `triggered`), checked from the **next** trade | as a limit arriving on that trade |

- A limit is the worst price an order accepts. Until 2026-12-26 a buy limit placed above the market
  filled at the limit itself, so four breakout entries in one replay session each paid their maximum.
- Size, price and cash: "Realism" above. Orders on one print share its shares.
- Fills are applied in order of arrival. Within one trade, orders fill in creation order.
- Modifying an open order keeps its id. Modifying a filled, cancelled or rejected order rejects the
  modification (`error` with `code: "not_open"`) and leaves the order alone.
- **Time travel resets the broker.** A replay `seek`, or a `day` switch (which rebuilds exactly like a
  seek), rebuilds the market from the session start, and the account goes back to flat with no orders.
  Orders cannot survive the tape being rewritten under them. `step`, `play`, `pause` and `speed` do not
  reset it.
- State lives only in memory. A server restart is a reset.
- **Finished trades outlive all of that** (owner, 2026-12-26; `crates/server/src/trade_log.rs`). The
  broker builds round trips from its own fills (`paper-broker` `trades.rs`: flat to flat, added to
  and sold in parts is one trade, a fill crossing zero closes one and opens the next), and each
  market keeps its newest 500 in `DATA_DIR/paper-trades/{live,replay}.json`, never mixed. A
  position still open at a reset is not a trade, and what was already sold of it is not listed.
  `GET /api/paper/trades?source=` returns them newest first with totals over exactly those;
  `paper.state.lastTradeId` moves when one closes, so clients read again then and never poll. The
  practice page's Trades panel shows the replay's; the live log is written but not shown yet.
  `paper.reset` leaves the log alone too; `paper.trades.clear` (the Trades panel's options) empties it
  and moves `lastTradeId`; with `"today": true` only the trades of the replayed day go. Each log entry
  also keeps `made_at`, when it was really made (`madeAt` on the wire; absent on older trades).
- **Performance** (owner, 2026-12-27; `apps/web/src/practice/TradePerformance.tsx`, figures in
  `packages/app-state/src/tradePerformance.ts`): the Trades panel's other button. Result, win rate, running result, averages, best
  and worst, by day, hour and stock, and the history. Everything comes from the list the page
  already has. The running result starts at $0, not at the account's money: a reset starts the account over
  but keeps the trades, so no single starting amount is true. "This week" goes by `madeAt`, the days
  chart by the replayed day. The history has a fixed height and scrolls inside.
- **Trades options** (owner, 2026-12-27; synced `practiceTrading`, `packages/app-state/src/practiceTrading.ts`):
  what each new practice trade starts from: its size (a share of the account lost at the stop, or a
  number of shares), a stop and a target in percent, and whether to ask first. The page turns them into
  an ordinary order with a bracket (`apps/web/src/practice/usePracticeTrading.tsx`), so everything can
  still be changed on the trade, and an order that closes a position gets neither. The server reads
  `feeUsd` only: the replay simulator charges it once per round trip, when it opens, and `result` in the
  past trades is after it. The live market does not use these options.
- **The same on the phone** (`apps/mobile/src/practice/`): a Trades card first among the practice cards,
  one line until opened, with both sheets behind its two buttons. The figures and what an order becomes
  (`practiceOrder`, `practiceSize`) are the shared package's, so a size, a stop or a total cannot differ
  from the web. Only the practice screen wraps its trading (`usePracticeTrading`); live orders never do.
- The account starts with $100,000 and has no margin ("Realism").

## Bracket orders (position tool, 2026-10-17)

The chart's position tool (Long/Short drawing: entry, target and stop zones; design canvas
https://claude.ai/artifact/UkBuQdEMyZjAYmdMsTzatW) places one **bracket**: an entry plus two linked
exits that cancel each other (OCO).

```jsonc
{ "type": "order.place", "clientOrderId": "c-1", "symbol": "SMPL", "side": "buy",
  "orderType": "limit", "qty": 1428, "limitPrice": 3.38,
  "bracket": { "takeProfit": 3.50, "stopLoss": 3.31 } }
```

- `bracket` is optional on any entry (`market`, `limit`, `stop`, `stop_limit`). At least one
  leg is required when it is present (both for Alpaca paper); a leg left out is simply not created.
  With both, the broker creates **three** orders in one step: the entry, then
  `takeProfit` as a limit on the opposite side, then `stopLoss` as a stop on the opposite side, each
  for the entry's `qty`. For a buy entry these are a sell limit and a sell stop; for a sell (short)
  entry, a buy limit and a buy stop.
- New order fields, present on every order and `null` outside a bracket:
  - `parentId`: on the two exits, the entry's id.
  - `role`: `"entry" | "take_profit" | "stop_loss"`.
  - `ocoGroup`: the same string on the entry and both exits, e.g. `"b-3"`.
- New status `"pending"`: an exit waiting for its entry to fill. It neither fills nor triggers. It
  counts as working for display (`isWorking` on the client includes it), so its line shows, faintly.
- **Validation** (first failure wins, after the entry's own checks): both legs are on the tick grid
  (`sub_penny`) and positive (`bad_price`). Then `bad_bracket`: for a buy entry,
  `takeProfit > stopLoss` and, when the entry has a price (its limit, or its stop for a stop entry),
  `takeProfit > entry > stopLoss`; for a sell entry, the mirror. A rejected bracket creates the entry
  as `rejected` with that reason, and no exits.
- **Lifecycle:**
  - The entry fills: both exits go `pending → open` on that same trade. They are only checked from the
    **next** trade, the same conservative rule as a triggered stop-limit.
  - An exit only ever closes: it fills at most the shares still held, and when the position is gone
    (sold by hand) the exits still working are cancelled, instead of opening the opposite position
    later (2026-12-27).
  - One exit fills: the other goes to `cancelled`. `rejectReason` stays `null`; a client tells it
    apart through its sibling's fill.
  - The entry is cancelled (or rejected) while the exits are pending: both exits are cancelled.
  - One exit is cancelled by the user: the other stays open, no longer linked. Its `ocoGroup` stays
    as it was.
  - Modify works on a `pending` exit, as on an open one. Modifying an exit is checked against the
    bracket rule: a long's take-profit must stay above its stop-loss, and above the entry price while
    the entry is unfilled; otherwise the modify is refused with `error bad_bracket`. Modifying the
    entry's price is checked the same way against its pending exits.
- `paper.reset` and time travel clear brackets like everything else.

## Implemented (server, 2026-10-17)

- `crates/paper-broker`: `src/lib.rs` (`Broker`: `place`, `modify`, `cancel`, `reset`, `on_trade`,
  `state`; matching, signed positions, cash and P&L in exact micro-dollars), `src/wire.rs` (the JSON
  edge: command structs in, `paper.state` / `paper.fill` out), `src/tests.rs` (unit tests per
  matching-table row, validation, modify/cancel, P&L, retention, reset).
- `crates/server/src/market.rs`: the broker lives in `Market`; every OHLC-qualifying trade is fed to
  it right after its tape row is broadcast. `FeedItem::Reset` (a seek, and the initial catch-up)
  resets it and broadcasts the flat state; the rebuild's re-read of the day is **not** fed to it.
  Frames go out on the existing broadcast as `OutKind::Paper`.
- `crates/server/src/ws.rs`: the four commands, `paper.state` right after `welcome` (before the
  first `replay.clock`), and a fresh `paper.state` to a client that lagged the broadcast.
- Tests: `crates/server/tests/market.rs` (fill over the WS, seek reset, rejections and errors).

Decisions the contract left open:

- **Frame order:** `paper.state` is sent first, then one `paper.fill` per fill, so the order is
  already in the client's state when the fill cue fires.
- **Ids and `seq` are never reset**, not even by a reset or a seek, so an id is never reused and a
  client can drop a stale state by `seq`.
- **Order of `orders`:** creation order (by id), working and finished mixed.
- **Validation order** (first failure wins): `bad_qty`, `unknown_symbol`, `missing_price`, then each
  price: `bad_price` (zero, negative or too large; a reason added to the list) and `sub_penny`.
- **Float edge:** prices are rounded to the micro-dollar before the tick check, so float noise
  (`0.1 + 0.2`) is accepted and `3.385` is `sub_penny`. A non-whole `qty` (`1.5`) is a `bad_qty`
  rejection; a missing or non-numeric `qty`, an unknown `side`/`orderType`, or an unknown
  `order.*`/`paper.*` type is `error bad_order`. Prices an order type does not use are dropped.
  `clientOrderId` is optional; the symbol is trimmed and upper-cased.
- **Modify** works on `open` and `triggered` orders (a triggered stop-limit is a working limit that
  a chart drag should still move). Errors, all leaving the order alone: `not_open` (also for an
  unknown or aged-out id), `bad_order` (no fields, a price the type does not have, or a
  `stopPrice` on an already triggered order), or the validation reason itself (`bad_qty`,
  `sub_penny`, ...). `order.cancel` uses `not_open` the same way.
- **`createdAt` / `updatedAt` of commands** use the provider's published clock (virtual in replay);
  fills and triggers use the trade's own time. An idle market with no clock stamps 0.
- **Avg price** is the exact average (it can be off the tick grid); per-position `realizedPnl`
  restarts at 0 when a position goes flat and reopens, while flipping through zero in a single fill
  keeps it.

## Implemented (brackets, 2026-10-17)

- `crates/paper-broker`: `NewOrder.bracket` (`Bracket { take_profit, stop_loss }`), `Role`,
  `Status::Pending` (counted by `Status::is_working`), `RejectReason::BadBracket`, and
  `parent_num` / `role` / `oco_group` on `Order`; `wire.rs` adds `PlaceCommand.bracket` and
  `parentId` / `role` / `ocoGroup` on every order. Unit tests in `src/tests.rs` (`// --- brackets`),
  one WS test in `crates/server/tests/market.rs` (market entry, take-profit fills, stop-loss
  cancelled, then a `bad_bracket` modify). The server needed no code change.

Decisions the bracket section left open:

- **No leg at all** (`"bracket": {}`) is a `missing_price` rejection, like a limit without its limit
  (since 2026-12-27 one leg alone is accepted); a non-numeric leg is `error bad_order`. `"bracket": null` is a plain order.
- **Leg checks** run per leg, take-profit first, each `bad_price` then `sub_penny` (the same order
  as an entry's own prices), then `bad_bracket`. The bracket rule is **strict**: an exit at the
  entry price, or a take-profit equal to the stop-loss, is `bad_bracket`.
- **A stop-limit entry is checked at its limit** (the price it fills at), not its stop.
- **A rejected bracket** still uses one id and one `ocoGroup`: the rejected entry carries
  `role: "entry"` and its `ocoGroup` (so the client can tie the rejection to its position tool),
  with no exits. An entry rejected for its own reasons (`bad_qty`, ...) looks the same.
- **Exits have `clientOrderId: null`**; the ticket's id stays on the entry only, and clients link
  exits through `parentId`.
- **`ocoGroup` numbering** (`b-1`, `b-2`, ...) is its own counter, never reset, like ids.
- **Exit qty does not follow the entry.** Modifying the entry's qty leaves its exits as they are;
  a client resizing a bracket modifies all three.
- **What bounds a modify:** only members still working. Once the entry filled, the exits are
  checked only against each other; once one exit is cancelled, the survivor is checked only
  against the entry while that is unfilled. A qty-only modify is never `bad_bracket`.
- **Cancelling the entry** cancels its pending exits in the same state change, also when the entry
  is a triggered stop-limit. Exits never become `open` without their entry having filled.
- **OCO inside one trade:** an exit filling cancels its sibling on that same trade (`updatedAt` is
  the trade's time) before the sibling could match. A valid bracket cannot have both exits hit by
  one print anyway.
- **Retention:** pending exits are working orders, so `FINISHED_RETAINED` never drops them. An
  exit can outlive its filled entry in `orders`, so a `parentId` may name an order that has aged
  out of the list.
