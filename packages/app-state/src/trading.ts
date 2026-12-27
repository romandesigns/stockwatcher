// Which account the LIVE market's chart orders go to (owner, 2026-10-29; contract:
// docs/architecture/alpaca-paper.md, server: crates/server/src/trading.rs).
//
// - `tradingAccount` (synced, written by clients): `{ live: "simulator" | "alpaca_paper" }`.
//   Anything else reads as the simulator, as on the server. Replay is always the simulator.
// - `simulatorAccount` (synced, written by clients): `{ startingCash: 200 }`, what the simulator
//   starts with on both markets, whole dollars; the server applies it (an account with a trade in
//   it takes it at its next reset). `dailyLossPct` beside it: the day's loss, in percent of its
//   opening balance, after which nothing new is opened; 0 = never.
// - `broker.status` (written by the server only): the Alpaca paper route's health, so Settings
//   can say "not configured" and why.

export const TRADING_NS = {
  account: "tradingAccount",
  status: "broker.status",
  simulator: "simulatorAccount",
} as const;

export type LiveAccount = "simulator" | "alpaca_paper";

export interface TradingAccount {
  live: LiveAccount;
}

export const DEFAULT_TRADING_ACCOUNT: TradingAccount = { live: "simulator" };

export function parseTradingAccount(raw: unknown): TradingAccount {
  const live = typeof raw === "object" && raw !== null ? (raw as { live?: unknown }).live : undefined;
  return { live: live === "alpaca_paper" ? "alpaca_paper" : "simulator" };
}

/** The server's bounds and default (crates/server/src/trading.rs `starting_cash_micros`). */
export const SIM_CASH = { min: 50, max: 10_000_000, default: 100_000 } as const;

/** The simulator's starting cash; the default for anything the server would not accept either. */
export function parseStartingCash(raw: unknown): number {
  const v = typeof raw === "object" && raw !== null ? (raw as { startingCash?: unknown }).startingCash : undefined;
  return typeof v === "number" && v >= SIM_CASH.min && v <= SIM_CASH.max ? Math.round(v) : SIM_CASH.default;
}

/** The server's default (crates/server/src/trading.rs `DAILY_LOSS_PCT`): three full losses at 2%. */
export const DAILY_LOSS_PCT = 6;

export function parseDailyLoss(raw: unknown): number {
  const v = typeof raw === "object" && raw !== null ? (raw as { dailyLossPct?: unknown }).dailyLossPct : undefined;
  return typeof v === "number" && v >= 0 && v <= 100 ? v : DAILY_LOSS_PCT;
}

/** A typed percentage ("6%"), or null when it is not one. */
export function readDailyLoss(text: string): number | null {
  const v = Number(text.replace(/[%\s]/g, ""));
  return text.trim() !== "" && Number.isFinite(v) && v >= 0 && v <= 100 ? Math.round(v * 10) / 10 : null;
}

/** A typed amount ("$1,500") as whole dollars, or null when it is not an account size. */
export function readStartingCash(text: string): number | null {
  const v = Number(text.replace(/[$,\s]/g, ""));
  return text.trim() !== "" && Number.isFinite(v) && v >= SIM_CASH.min && v <= SIM_CASH.max ? Math.round(v) : null;
}

/** The Alpaca paper route as the server reports it. */
export interface BrokerStatus {
  /** True once Alpaca paper accepted the server's keys. */
  configured: boolean;
  /** `connecting`, `live`, `down`, `unauthorized`, `not_configured`, or `unknown` before the server said. */
  state: string;
  message: string;
}

export const UNKNOWN_BROKER_STATUS: BrokerStatus = { configured: false, state: "unknown", message: "" };

export function parseBrokerStatus(raw: unknown): BrokerStatus {
  const a = typeof raw === "object" && raw !== null ? (raw as { alpacaPaper?: unknown }).alpacaPaper : undefined;
  if (typeof a !== "object" || a === null) return UNKNOWN_BROKER_STATUS;
  const v = a as Record<string, unknown>;
  return {
    configured: v.configured === true,
    state: typeof v.state === "string" ? v.state : "unknown",
    message: typeof v.message === "string" ? v.message : "",
  };
}

/** True when choosing Alpaca paper cannot work right now (the server has no working keys). */
export function alpacaUnavailable(s: BrokerStatus): boolean {
  return s.state === "not_configured" || s.state === "unauthorized";
}
