// The opportunity card (owner, 2026-12-26): one alert as one sized practice trade, judged by that
// alert's own record after costs. It never says "buy": the record's verdict stands where another
// app would put the recommendation, because no alert has earned one yet
// (crates/market-providers/src/backtest.rs decides that, not this file).
//
// The plan is exactly the trade the record was measured on (+10% / −5% / 30 minutes, bought at the
// market), so the record describes the trade the button places. Its size follows the account: 2% of
// the balance is what a stopped trade may lose, spread included, so it grows only as the account does.

import type { NoticeItemWire } from "./noticeLog.ts";
import type { RocketRowWire } from "./rocket.ts";
import { SCORECARD_KINDS } from "./scorecard.ts";

/** The tested trade (backtest.rs `Plan::default`; the scorecard's rule). */
export const TESTED_PLAN = { targetPct: 10, stopPct: 5, windowMin: 30 } as const;
/** Percent of the balance one stopped trade may lose. */
export const RISK_PCT = 2;
/** Older than this, the record no longer describes the trade: it bought 5 s after the alert. */
export const LATE_MS = 60_000;

/** The alert a card is opened from. */
export interface OpportunityAlert {
  symbol: string;
  /** The scorecard kind, the key into `parseEvidence`. */
  kind: string;
  /** Fire time (the market's own clock), epoch ms; null when unknown. */
  at: number | null;
  /** The alert's price, dollars. */
  price: number | null;
  /** The spread when it fired, basis points; null when there was no quote. */
  spreadBp: number | null;
  /** The Opportunities list's price to wait for: the plan is a limit order there while the stock is above it. */
  waitFor?: number;
  /** From a finished day: the record still reads, but there is nothing to trade. */
  past?: boolean;
}

const finite = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** A Runners row's scorecard kind: its newest path, which is what the stock last alerted on. */
export function rocketAlert(r: RocketRowWire): OpportunityAlert {
  const later = r.also?.at(-1);
  const kind = later?.kind ?? r.kind ?? "runner";
  return { symbol: r.s, kind: kind === "runner" ? "runners.new" : `runners.${kind}`, at: later?.at ?? r.at, price: later ? null : r.p, spreadBp: finite(r.spread_bp) };
}

/** A logged notice as an alert to plan; null for what is not a setup (a price alert, no ticker). */
export function noticeAlert(i: NoticeItemWire, past: boolean): OpportunityAlert | null {
  if (!i.symbol || !i.notice || i.notice === "price.alert") return null;
  // The two pullback stages share a data kind; only the title tells them apart (scorecard.rs `ledger_kind`).
  const kind = i.notice === "runners.pullback" ? `runners.pullback.${i.title?.includes("Crossing") ? "crossing" : "setup"}` : i.notice;
  return { symbol: i.symbol, kind, at: i.at ?? null, price: i.price ?? null, spreadBp: i.spread_bp ?? null, past };
}

export const opportunityLabel = (kind: string): string => SCORECARD_KINDS.find((k) => k.kind === kind)?.label ?? kind;

/** The record's heading. The Opportunities rule never rings, so its record is of trades, not alerts. */
export const recordTitle = (kind: string): string => (kind === "dip-1" ? "First dip trades so far" : `${opportunityLabel(kind)} alerts so far`);

/** The broker's tick grid ($0.01 from $1, $0.0001 below), rounded away from a tighter stop or a nearer target. */
function tick(p: number, dir: "down" | "up"): number {
  const n = p >= 1 ? 100 : 10_000;
  return (dir === "down" ? Math.floor(p * n + 1e-6) : Math.ceil(p * n - 1e-6)) / n;
}

export interface OpportunityPlan {
  entry: number;
  stop: number;
  target: number;
  qty: number;
  /** Dollars the shares cost at `entry`. */
  spend: number;
  /** Dollars lost at the stop / made at the target, the spread paid in both. */
  loss: number;
  gain: number;
  /** Dollars the spread costs, or null when it is unknown. */
  spreadCost: number | null;
}

/** What the account is worth for sizing: open trades at cost, so an open gain never sizes a new trade. */
export function accountBalance(a: { startingCash: number; realizedPnl: number; equity?: number | null }): number {
  return finite(a.equity) ?? a.startingCash + a.realizedPnl;
}

/**
 * The trade at `price`: 2% of `balance` at risk, never more than `buyingPower` buys. Null when the
 * account cannot take even one share within that risk.
 */
export function opportunityPlan(price: number, spreadBp: number | null, balance: number, buyingPower: number): OpportunityPlan | null {
  if (!(price > 0) || !(balance > 0)) return null;
  const stop = tick(price * (1 - TESTED_PLAN.stopPct / 100), "down");
  const target = tick(price * (1 + TESTED_PLAN.targetPct / 100), "up");
  const spread = spreadBp === null ? 0 : (price * spreadBp) / 10_000;
  const perShare = price - stop + spread;
  // Half the spread is paid on the way in, so the cash must cover a little more than `price`.
  const qty = Math.floor(Math.min((balance * RISK_PCT) / 100 / perShare, buyingPower / (price + spread / 2)) + 1e-9);
  if (qty < 1 || stop <= 0) return null;
  return { entry: price, stop, target, qty, spend: qty * price, loss: qty * perShare, gain: qty * (target - price - spread), spreadCost: spreadBp === null ? null : qty * spread };
}

/** The price the plan buys at: the one being waited for while the stock is above it, else the last trade. */
export function planPrice(a: OpportunityAlert, price: number | null): number | null {
  return price !== null && a.waitFor !== undefined && price > a.waitFor ? a.waitFor : price;
}

/** Why the record may not describe a trade placed now, in plain words; null when it does. */
export function lateNote(a: OpportunityAlert, now: number | null, price: number | null): string | null {
  if (a.waitFor !== undefined && price !== null && price > a.waitFor) {
    return `${((price / a.waitFor - 1) * 100).toFixed(1)}% above the price to wait for. The order waits at $${a.waitFor < 1 ? a.waitFor.toFixed(4) : a.waitFor.toFixed(2)}.`;
  }
  const ms = a.at !== null && now !== null ? now - a.at : 0;
  if (ms <= LATE_MS) return null;
  const min = Math.floor(ms / 60_000);
  const age = min < 60 ? `${min} min ago` : `${Math.floor(min / 60)} h ${min % 60} min ago`;
  const move = a.price && price ? (price / a.price - 1) * 100 : null;
  return `Fired ${age}${move === null ? "" : `, price ${move >= 0 ? "+" : "−"}${Math.abs(move).toFixed(1)}% since`}. The record is for buying within seconds.`;
}

/** The parts of `paper.state` the card reads (chart-core `PaperState`, which this package does not depend on). */
export interface OpportunityAccount {
  account: { startingCash: number; cash: number; realizedPnl: number; buyingPower?: number | null; equity?: number | null; dayPnl?: number; stoppedToday?: boolean };
  positions: readonly { symbol: string; qty: number }[];
  orders: readonly { symbol: string; side: string; status: string }[];
}

/** The plan for `alert` in this account at `price`, or null when there is none to show. */
export function planFor(a: OpportunityAlert, price: number | null, state: OpportunityAccount | null): OpportunityPlan | null {
  const at = planPrice(a, price);
  if (at === null || !state) return null;
  const balance = accountBalance(state.account);
  return opportunityPlan(at, a.spreadBp, balance, finite(state.account.buyingPower) ?? balance);
}

/**
 * Why no order can go out, in plain words; null when one can. Only what would make it a different
 * trade blocks it. A losing record does not: this is practice money, and the verdict says it.
 */
export function orderBlocked(a: OpportunityAlert, price: number | null, state: OpportunityAccount | null): string | null {
  if (a.past) return "From a finished day. Replay that day to practice it.";
  if (!state) return "Trading is not connected here.";
  if (state.account.stoppedToday) return `Down $${Math.abs(state.account.dayPnl ?? 0).toFixed(2)} today, your daily limit. New trades start again tomorrow.`;
  if (state.positions.some((p) => p.symbol === a.symbol && p.qty !== 0)) return `You already hold ${a.symbol}.`;
  if (state.orders.some((o) => o.symbol === a.symbol && o.side === "buy" && (o.status === "pending" || o.status === "open" || o.status === "triggered"))) return `An order for ${a.symbol} is already waiting.`;
  if (price === null) return "Waiting for a live price.";
  if (!planFor(a, price, state)) return `Not even one share fits ${RISK_PCT}% risk and the cash you have free.`;
  return null;
}

/** The plan as an order: a market buy with its stop and target. Alpaca takes only limits outside 9:30–16:00, so there it is a limit just above the price. `wait`: the price is not there yet, so the order waits at it. */
export function opportunityOrder(symbol: string, plan: OpportunityPlan, alpaca: boolean, wait = false) {
  const common = { symbol, side: "buy" as const, qty: plan.qty, bracket: { takeProfit: plan.target, stopLoss: plan.stop } };
  if (wait) return { ...common, orderType: "limit" as const, limitPrice: plan.entry };
  return alpaca ? { ...common, orderType: "limit" as const, limitPrice: tick(plan.entry * 1.005, "up") } : { ...common, orderType: "market" as const };
}
