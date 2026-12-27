import { snapPrice, tickSize, type OrderPlace, type OrderSide, type PaperState } from "@stockwatcher/chart-core";
import { accountBalance } from "@stockwatcher/shared";

// The practice page's Trades options (owner, 2026-12-27; synced namespace `practiceTrading`): what
// every new practice trade starts from. Only a starting point: a size picked in the menu or typed
// in the ticket wins, and the stop and target are ordinary orders that can be dragged or cancelled.
// The server reads `feeUsd` and nothing else (crates/server/src/trading.rs); the rest shapes the
// orders the page sends. The live market never uses any of it.

export const PRACTICE_TRADING_NS = "practiceTrading";

export interface PracticeTrading {
  /** Shares from the loss at the stop (`riskPct` of the account), or always `shares`. */
  sizeBy: "risk" | "shares";
  riskPct: number;
  shares: number;
  /** Percent from the entry price; 0 = off. */
  stopPct: number;
  targetPct: number;
  /** What each trade costs, once, when it opens. */
  feeUsd: number;
  /** Ask before each order. */
  confirm: boolean;
}

export const DEFAULT_PRACTICE_TRADING: PracticeTrading = { sizeBy: "risk", riskPct: 2, shares: 100, stopPct: 5, targetPct: 10, feeUsd: 0, confirm: true };

/** The values each stepper moves through: fine where it matters, and never a hundred presses away. */
export const PRACTICE_STEPS = {
  riskPct: [0.5, 1, 1.5, 2, 2.5, 3, 4, 5, 7.5, 10, 15, 20, 25],
  shares: [1, 2, 3, 5, 10, 15, 20, 25, 50, 75, 100, 150, 200, 250, 500, 750, 1000, 1500, 2000, 3000, 5000, 10_000],
  stopPct: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15, 20, 25, 30, 40, 50],
  targetPct: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15, 20, 25, 30, 40, 50, 75, 100],
  feeUsd: [0, 0.25, 0.5, 1, 1.5, 2, 2.5, 3, 4, 5, 7, 10, 15, 20],
} as const satisfies Partial<Record<keyof PracticeTrading, readonly number[]>>;

export type PracticeStep = keyof typeof PRACTICE_STEPS;

/** The next value up or down; the same one at the end. */
export function stepped(key: PracticeStep, value: number, by: 1 | -1): number {
  const steps: readonly number[] = PRACTICE_STEPS[key];
  const next = by > 0 ? steps.find((s) => s > value) : steps.findLast((s) => s < value);
  return next ?? value;
}

export function parsePracticeTrading(raw: unknown): PracticeTrading {
  const d = DEFAULT_PRACTICE_TRADING;
  if (typeof raw !== "object" || raw === null) return d;
  const r = raw as Record<string, unknown>;
  const num = (key: PracticeStep) => {
    const v = r[key];
    const steps: readonly number[] = PRACTICE_STEPS[key];
    return typeof v === "number" && v >= steps[0]! && v <= steps.at(-1)! ? v : d[key];
  };
  return {
    sizeBy: r.sizeBy === "shares" ? "shares" : "risk",
    riskPct: num("riskPct"),
    shares: Math.round(num("shares")),
    stopPct: num("stopPct"),
    targetPct: num("targetPct"),
    feeUsd: num("feeUsd"),
    confirm: r.confirm !== false,
  };
}

/** The account a trade is sized from, dollars. */
export interface PracticeMoney {
  balance: number;
  buyingPower: number;
}

/** Dollars put into one trade sized by risk. With the stop off everything put in is at risk. */
function position(t: PracticeTrading, m: PracticeMoney): number {
  const risk = (m.balance * t.riskPct) / 100;
  return Math.max(0, Math.min(t.stopPct > 0 ? (risk * 100) / t.stopPct : risk, m.buyingPower - t.feeUsd));
}

/** What one trade makes at the target and loses at the stop, for the picture; null: it depends on the share price. */
export function practiceOutcome(t: PracticeTrading, m: PracticeMoney): { gain: number; loss: number } | null {
  if (t.sizeBy === "shares") return null;
  const p = position(t, m);
  return { gain: (p * t.targetPct) / 100, loss: (p * t.stopPct) / 100 };
}

/**
 * Shares for a new trade at `price`. Never more than the cash covers, with 2% kept back for the
 * spread a market order pays, and at least one: an account too small for it is told so by the order.
 */
export function practiceShares(t: PracticeTrading, price: number, m: PracticeMoney): number {
  if (t.sizeBy === "shares") return t.shares;
  if (!(price > 0)) return 1;
  const cash = Math.max(0, m.buyingPower - t.feeUsd) / (price * 1.02);
  return Math.max(1, Math.floor(Math.min(position(t, m) / price, cash) + 1e-9));
}

/** The stop and target of a trade opened at `entry`, on the broker's price grid and off the entry. */
export function practiceExits(t: PracticeTrading, side: OrderSide, entry: number): OrderPlace["bracket"] {
  if (!(entry > 0)) return undefined;
  const at = (pct: number, up: boolean) => {
    const p = snapPrice(entry * (1 + ((up ? 1 : -1) * pct) / 100));
    const off = up ? p > entry : p < entry;
    return Math.max(tickSize(0), off ? p : snapPrice(entry + (up ? 1 : -1) * tickSize(entry)));
  };
  const long = side === "buy";
  const bracket: NonNullable<OrderPlace["bracket"]> = {};
  if (t.targetPct > 0) bracket.takeProfit = at(t.targetPct, long);
  if (t.stopPct > 0) bracket.stopLoss = at(t.stopPct, !long);
  return bracket.takeProfit === undefined && bracket.stopLoss === undefined ? undefined : bracket;
}

/** Shares held (signed) that an order on `side` would sell or buy back; 0 when it opens or adds. */
export function closingShares(side: OrderSide, held: number): number {
  return side === "buy" ? Math.max(0, -held) : Math.max(0, held);
}

/** The practice account as a trade is sized from it; its starting cash until the server has said. */
export function practiceMoney(state: PaperState | null, cash: number): PracticeMoney {
  const balance = state ? accountBalance(state.account) : cash;
  return { balance, buyingPower: state?.account.buyingPower ?? balance };
}

const held = (state: PaperState | null, symbol: string) => state?.positions.find((p) => p.symbol === symbol)?.qty ?? 0;

/** The size a new order starts from: what it would close, else the Trades options' own. */
export const practiceSize = (t: PracticeTrading, state: PaperState | null, cash: number, symbol: string, side: OrderSide, price: number | null): number =>
  closingShares(side, held(state, symbol)) || practiceShares(t, price ?? 0, practiceMoney(state, cash));

export type PracticeOrder = Omit<OrderPlace, "type">;

/**
 * The order as it goes out, with the options' stop and target. Worked out when it is sent: the price
 * moves while the question is open. One that brings its own exits (the position tool) keeps them,
 * and one that closes a position gets none.
 */
export function practiceOrder(t: PracticeTrading, order: PracticeOrder, last: number | null, state: PaperState | null): PracticeOrder {
  const entry = order.limitPrice ?? order.stopPrice ?? last;
  if (order.bracket || entry === null || closingShares(order.side, held(state, order.symbol)) > 0) return order;
  const bracket = practiceExits(t, order.side, entry);
  return bracket ? { ...order, bracket } : order;
}

/** What the question before an order says: its price, what it costs, and what its target and stop would make or lose. */
export function practiceQuestion(o: PracticeOrder, last: number | null): { entry: number | null; cost: number | null; target: number | null; stop: number | null } {
  const entry = o.limitPrice ?? o.stopPrice ?? last;
  const at = (price: number | undefined) => (price === undefined || entry === null ? null : (price - entry) * o.qty * (o.side === "buy" ? 1 : -1));
  return { entry, cost: entry === null ? null : entry * o.qty, target: at(o.bracket?.takeProfit), stop: at(o.bracket?.stopLoss) };
}
