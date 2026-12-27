import { formatEtDate, formatEtDateKey, formatEtTime, tradingDayOf, type PaperTrade } from "@stockwatcher/chart-core";

// What the Performance window shows (web and phone), worked out from the past trades it already has (at most 500,
// crates/server/src/trade_log.rs), so changing the period asks the server nothing.

export const PERIODS = [
  ["week", "This week"],
  ["10", "Last 10"],
  ["20", "Last 20"],
  ["all", "All"],
] as const;
export type Period = (typeof PERIODS)[number][0];
export type Outcome = "all" | "won" | "lost";

/** Monday 00:00 of the week `now` is in, on this device's clock. */
export function weekStart(now: number): number {
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d.getTime();
}

/**
 * The period's trades, newest first like `trades`. "This week" is the week they were MADE in
 * (`madeAt`): a replay plays recorded days in any order, so the market's own dates say nothing about it.
 */
export function inPeriod(trades: readonly PaperTrade[], period: Period, now: number): readonly PaperTrade[] {
  if (period === "all") return trades;
  if (period !== "week") return trades.slice(0, Number(period));
  const from = weekStart(now);
  return trades.filter((t) => t.madeAt !== undefined && t.madeAt >= from);
}

export const totalOf = (trades: readonly PaperTrade[]) => trades.reduce((sum, t) => sum + t.result, 0);

export function ofOutcome(trades: readonly PaperTrade[], outcome: Outcome, symbol: string | null): readonly PaperTrade[] {
  return trades.filter((t) => (outcome === "all" || (outcome === "won" ? t.result > 0 : t.result < 0)) && (symbol === null || t.symbol === symbol));
}

export interface Bar {
  label: string;
  value: number;
}

export interface Performance {
  total: number;
  won: number;
  lost: number;
  /** Whole percent of the trades that were won or lost, or null when none was. */
  rate: number | null;
  averageWin: number;
  averageLoss: number;
  best: number;
  worst: number;
  /** The result after each trade, in the order they were made, from 0. */
  curve: Bar[];
  /** By the market's day, oldest first. */
  days: Bar[];
  /** Trades opened in each hour (ET), from the first such hour to the last. */
  hours: Bar[];
  /** Best stock first. */
  stocks: { symbol: string; result: number; trades: number }[];
}

const hourLabel = (h: number) => `${h % 12 || 12}${h < 12 ? "a" : "p"}`;

/** `trades` newest first. */
export function performanceOf(trades: readonly PaperTrade[]): Performance {
  const wins = trades.filter((t) => t.result > 0);
  const losses = trades.filter((t) => t.result < 0);
  const results = trades.map((t) => t.result);
  let run = 0;
  const curve: Bar[] = [{ label: "Start", value: 0 }];
  const days = new Map<string, Bar>();
  const stocks = new Map<string, { symbol: string; result: number; trades: number }>();
  const hours: number[] = Array.from({ length: 24 }, () => 0);
  for (const t of trades.toReversed()) {
    run += t.result;
    curve.push({ label: `${formatEtDate(t.closedAt)} · ${t.symbol}`, value: run });
    const key = formatEtDateKey(tradingDayOf(t.closedAt));
    const day = days.get(key) ?? { label: formatEtDate(t.closedAt), value: 0 };
    day.value += t.result;
    days.set(key, day);
    const stock = stocks.get(t.symbol) ?? { symbol: t.symbol, result: 0, trades: 0 };
    stock.result += t.result;
    stock.trades += 1;
    stocks.set(t.symbol, stock);
    hours[Number(formatEtTime(t.openedAt).slice(0, 2))]! += 1;
  }
  const first = hours.findIndex((n) => n > 0);
  const last = hours.findLastIndex((n) => n > 0);
  const decided = wins.length + losses.length;
  return {
    total: run,
    won: wins.length,
    lost: losses.length,
    rate: decided > 0 ? Math.round((wins.length / decided) * 100) : null,
    averageWin: wins.length ? totalOf(wins) / wins.length : 0,
    averageLoss: losses.length ? totalOf(losses) / losses.length : 0,
    best: Math.max(0, ...results),
    worst: Math.min(0, ...results),
    curve,
    days: [...days].sort(([a], [b]) => (a < b ? -1 : 1)).map(([, d]) => d),
    hours: first < 0 ? [] : hours.slice(first, last + 1).map((value, i) => ({ label: hourLabel(first + i), value })),
    stocks: [...stocks.values()].sort((a, b) => b.result - a.result),
  };
}

const HEADS = ["Date", "Opened (ET)", "Closed (ET)", "Stock", "Side", "Shares", "Entry", "Exit", "Fee", "Result"];

/** The past trades as a spreadsheet, oldest first. Plain numbers, so the sheet can add them up. */
export function tradesCsv(trades: readonly PaperTrade[]): string {
  const rows = trades.toReversed().map((t) => [formatEtDateKey(tradingDayOf(t.closedAt)), formatEtTime(t.openedAt), formatEtTime(t.closedAt), t.symbol, t.side === "buy" ? "Long" : "Short", t.qty, +t.entry.toFixed(4), +t.exit.toFixed(4), (t.fee ?? 0).toFixed(2), t.result.toFixed(2)]);
  return [HEADS, ...rows].map((r) => r.join(",")).join("\r\n") + "\r\n";
}
