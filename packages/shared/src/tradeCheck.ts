// Can this stock be traded now at a reasonable cost? One answer, the server's
// (GET /api/trade-check, market-providers dip.rs `tradable`), for the trade card on both apps.

export interface TradeCheck {
  symbol: string;
  tradable: "yes" | "costly" | "thin" | "unknown";
  spreadBp: number | null;
  shares5m: number;
  dollars5m: number;
  maxSpreadBp: number;
}

/** An order above this share of the last five minutes' trading moves the price it hoped to get. */
export const MAX_ORDER_SHARE = 0.05;

const n = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

export function parseTradeCheck(body: unknown): TradeCheck | null {
  const o = typeof body === "object" && body !== null ? (body as Record<string, unknown>) : {};
  const [shares5m, dollars5m, maxSpreadBp] = [n(o.shares5m), n(o.dollars5m), n(o.maxSpreadBp)];
  if (typeof o.symbol !== "string" || shares5m === null || dollars5m === null || maxSpreadBp === null) return null;
  const t = o.tradable;
  return { symbol: o.symbol, tradable: t === "yes" || t === "costly" || t === "thin" ? t : "unknown", spreadBp: n(o.spreadBp), shares5m, dollars5m, maxSpreadBp };
}

const money = (d: number) => (d >= 1e6 ? `$${(d / 1e6).toFixed(1)}M` : d >= 1e3 ? `$${Math.round(d / 1e3)}K` : `$${Math.round(d)}`);

/** What is wrong with trading `qty` shares now, in plain words, worst first; empty when nothing is. */
export function tradeWarnings(c: TradeCheck | null, qty: number | null): string[] {
  if (!c) return [];
  const out: string[] = [];
  if (c.tradable === "costly" && c.spreadBp !== null) out.push(`Too costly: the spread is ${(c.spreadBp / 100).toFixed(1)}%, over the ${(c.maxSpreadBp / 100).toFixed(0)}% line.`);
  if (c.tradable === "unknown") out.push("No quote right now, so its cost is unknown.");
  if (c.tradable === "thin") out.push(`Thin: only ${money(c.dollars5m)} traded in 5 minutes, so selling may be hard.`);
  const share = qty === null || c.shares5m <= 0 ? null : qty / c.shares5m;
  if (share !== null && share > MAX_ORDER_SHARE) out.push(`${share >= 1 ? "More than all" : `${Math.round(share * 100)}% of`} the shares traded in the last 5 minutes: this order would move the price.`);
  return out;
}
