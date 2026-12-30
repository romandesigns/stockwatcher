// The trade review (owner, 2026-12-30): his real trades from Robinhood's report and his practice
// trades, reviewed one by one, compared, and turned into rules. The server works all of it out
// (crates/server/src/trade_review); this is its wire, its requests and the words both clients use.

import { authenticatedFetch } from "./http.ts";

export type ReviewAcct = "real" | "practice";

export interface TradeNotes {
  setup?: string;
  stop?: number;
  target?: number;
  /** Rule id → true before buying? */
  checks: Record<string, boolean>;
  habits: string[];
  lesson?: string;
  done: boolean;
}

export interface ReviewTrade {
  id: string;
  symbol: string;
  side: "buy" | "sell";
  qty: number;
  /** `YYYY-MM-DD`, and `HH:MM:SS` ET when known. */
  day: string;
  time: string | null;
  endDay: string;
  endTime: string | null;
  entry: number;
  exit: number;
  result: number;
  /** The account's result after this trade. */
  running: number;
  /** How many times the planned risk it made (negative: lost). */
  risk: number | null;
  review: TradeNotes;
  alert: { time: string; price: number | null; kind: string; when: "before" | "after" | "day" } | null;
}

export interface ReviewStats {
  trades: number;
  wins: number;
  losses: number;
  total: number;
  average: number;
  rate: number;
  averageWin: number;
  averageLoss: number;
  /** The share that must win to break even. */
  need?: number;
}

export interface ReviewRow {
  name: string;
  trades: number;
  wins: number;
  total: number;
  average: number;
  /** Too few to judge. */
  few: boolean;
}

export interface ReviewRule {
  id: string;
  text: string;
  on: boolean;
  yes: { trades: number; average: number } | null;
  no: { trades: number; average: number } | null;
}

export interface TradeReviewView {
  rev: number;
  acct: ReviewAcct;
  /** Newest first. */
  trades: ReviewTrade[];
  open: { symbol: string; day: string; qty: number; entry: number }[];
  orphans: number;
  todo: number;
  stats: ReviewStats;
  groups: { name: string; rows: ReviewRow[] }[];
  rules: ReviewRule[];
  enough: number;
}

export interface ReportRead {
  kind: string | null;
  buys: number;
  sells: number;
  from: string | null;
  to: string | null;
  times: boolean;
  other: number;
  options: number;
  bad: number;
  added?: number;
  undo?: number;
}

export const REVIEW_SETUPS = ["Pullback", "Defended dip", "Breakout", "Opening-candle retest", "News jump", "No setup"] as const;
export const REVIEW_HABITS = ["Followed the plan", "Chased", "No stop", "Moved the stop down", "Too big", "Sold too early", "Held too long"] as const;

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** The view, or null when the answer is not one (an older server's page, a proxy's error). */
export function parseTradeReview(body: unknown): TradeReviewView | null {
  if (!isObj(body) || !Array.isArray(body.trades) || !Array.isArray(body.groups) || !Array.isArray(body.rules) || !Array.isArray(body.open) || !isObj(body.stats)) return null;
  const whole = body.trades.every((t) => isObj(t) && typeof t.id === "string" && typeof t.result === "number" && isObj(t.review));
  return whole ? (body as unknown as TradeReviewView) : null;
}

/** The `tradeReview` settings document: which version of the review the server has. */
export const TRADE_REVIEW_NS = "tradeReview";
export const parseReviewRev = (raw: unknown): number => (isObj(raw) && typeof raw.rev === "number" ? raw.rev : 0);

/** A report bigger than the server takes in one request (its 2 MB, less the JSON around it). */
export const MAX_REPORT_CHARS = 1_500_000;

export interface TradeReviewApi {
  view(acct: ReviewAcct): Promise<TradeReviewView>;
  importReport(text: string, save: boolean): Promise<ReportRead>;
  undo(ticket: number): Promise<unknown>;
  review(acct: ReviewAcct, id: string, review: TradeNotes): Promise<unknown>;
  addRule(text: string): Promise<unknown>;
  setRule(id: string, on: boolean): Promise<unknown>;
}

/** `url` puts a path on the server; `token` reads this device's sign-in. Failures throw with words for the owner. */
export function tradeReviewApi(url: (path: string) => string, token: () => string | null | Promise<string | null>): TradeReviewApi {
  const call = async (path: string, body?: unknown): Promise<unknown> => {
    let res: Response;
    try {
      res = await authenticatedFetch(url(`/api/review${path}`), await token(), body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
    } catch (e) {
      throw new Error(e instanceof Error && e.name === "UnauthorizedError" ? "Sign in to see your trades." : "The server can't be reached.", { cause: e });
    }
    const got: unknown = await res.json().catch(() => null);
    if (res.ok) return got;
    if (res.status === 413) throw new Error("That file is too big. Make a report for a shorter period.");
    throw new Error(isObj(got) && typeof got.message === "string" ? got.message : res.status === 404 ? "This server needs an update first." : `The server answered ${res.status}.`);
  };
  return {
    async view(acct) {
      const v = parseTradeReview(await call(`?acct=${acct}`));
      if (!v) throw new Error("The server's answer was not a trade review.");
      return v;
    },
    importReport: (text, save) => call("/import", { text, save }) as Promise<ReportRead>,
    undo: (ticket) => call("/undo", { ticket }),
    review: (acct, id, review) => call("/trade", { acct, id, review }),
    addRule: (text) => call("/rule", { text }),
    setRule: (id, on) => call("/rule", { id, on }),
  };
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
const usd = (v: number) => `$${Math.abs(v).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
const percent = (x: number) => `${Math.round(x * 100)}%`;

export function reviewDay(day: string, year = false): string {
  return new Date(`${day}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", timeZone: "UTC", ...(year ? { year: "numeric" } : {}) });
}
/** "9:41 AM". */
export function reviewTime(time: string): string {
  const h = Number(time.slice(0, 2));
  return `${h % 12 || 12}:${time.slice(3, 5)} ${h < 12 ? "AM" : "PM"}`;
}

/** "Down $8.91 over 7 trades". */
export function reviewHeadline(s: ReviewStats): string {
  const word = Math.abs(s.total) < 0.005 ? "Even" : s.total > 0 ? `Up ${usd(s.total)}` : `Down ${usd(s.total)}`;
  return `${word} over ${plural(s.trades, "trade")}`;
}
/** What the win rate means at the size of the wins and losses. */
export function winHeadline(s: ReviewStats): string {
  if (s.need === undefined) return `You won ${s.wins} of ${s.trades}`;
  return s.rate >= s.need ? "You win often enough to come out ahead" : `You win ${percent(s.rate)} and need ${percent(s.need)} to break even`;
}

/** What a trade's second line says: shares, when, and the result against the plan. */
export function tradeFacts(t: ReviewTrade): string {
  const shares = `${+t.qty.toFixed(4)} ${t.side === "sell" ? "shares short" : t.qty === 1 ? "share" : "shares"}`;
  const when = `${reviewDay(t.day, true)}${t.time ? `, ${reviewTime(t.time)}` : ""}${t.endDay !== t.day ? ` to ${reviewDay(t.endDay)}` : ""}`;
  return [shares, when, ...(t.risk === null ? [] : [`${t.risk < 0 ? "lost" : "made"} ${Math.abs(t.risk).toFixed(1)}× the risk`])].join(" · ");
}

export function alertLine(t: ReviewTrade): string | null {
  if (!t.alert) return null;
  const order = t.alert.when === "before" ? ", before you bought" : t.alert.when === "after" ? ", after you bought" : "";
  const price = t.alert.price === null ? "" : ` at $${t.alert.price < 1 ? t.alert.price.toFixed(4) : t.alert.price.toFixed(2)}`;
  return `StockWatcher rang at ${reviewTime(t.alert.time)}${price}${order}.`;
}

/** How a rule has done, or that no review has asked it yet. */
export function ruleScore(r: ReviewRule): string {
  const signed = (v: number) => `${v < -0.004 ? "−" : v > 0.004 ? "+" : ""}${usd(v)}`;
  const part = (word: string, s: ReviewRule["yes"]) => (s ? [`${word} ${s.trades}×, average ${signed(s.average)}`] : []);
  return [...part("True", r.yes), ...part("False", r.no)].join(" · ") || "Not used in a review yet";
}

/** What a chosen file holds, before anything is added. */
export function reportSummary(r: ReportRead): string {
  if (!r.kind) return "This doesn't look like a trade report. It needs a heading row with a date and a stock.";
  const left = [r.other && `${plural(r.other, "row")} for deposits, dividends and the like`, r.options && plural(r.options, "options row"), r.bad && `${plural(r.bad, "row")} that can't be read`].filter(Boolean);
  const out = left.length ? ` Leaving out ${left.join(", ")}.` : "";
  if (r.buys + r.sells === 0) return `No stock buys or sells in this file.${out}`;
  const span = r.from && r.to ? `, ${reviewDay(r.from, true)}${r.from === r.to ? "" : ` to ${reviewDay(r.to, true)}`}` : "";
  return `${r.kind}: ${plural(r.buys, "buy")} and ${plural(r.sells, "sell")}${span}.${out}${r.times ? "" : " It has no times, so results by time of day stay empty."}`;
}

export interface LadderMark {
  label: "Bought" | "Sold" | "Stop" | "Target";
  price: number;
  /** 0–1 along the rail. */
  at: number;
  /** Its words are drawn above or below; null when they would sit on another's. */
  row: "above" | "below" | null;
}

/** The four prices of a trade on one rail, lowest left. The buy is worded above it and the sell below, so those two never collide. */
export function tradeLadder(t: ReviewTrade): LadderMark[] {
  const [first, last] = t.side === "buy" ? (["Bought", "Sold"] as const) : (["Sold", "Bought"] as const);
  const own = [t.entry, t.exit, t.review.stop, t.review.target].filter((p): p is number => p !== undefined && p > 0);
  const [low, high] = [Math.min(...own), Math.max(...own)];
  const at = (p: number) => 0.09 + 0.82 * (high === low ? 0.5 : (p - low) / (high - low));
  const marks: LadderMark[] = [
    { label: first, price: t.entry, at: at(t.entry), row: "above" },
    { label: last, price: t.exit, at: at(t.exit), row: "below" },
  ];
  const place = (label: "Stop" | "Target", price: number | undefined) => {
    if (price === undefined || !(price > 0)) return;
    const x = at(price);
    const free = (row: "above" | "below") => marks.every((m) => m.row !== row || Math.abs(m.at - x) > 0.21);
    marks.push({ label, price, at: x, row: free("above") ? "above" : free("below") ? "below" : null });
  };
  place("Stop", t.review.stop);
  place("Target", t.review.target);
  return marks;
}

/** A typed price: undefined when empty, null when it is not one. */
export function typedPrice(raw: string): number | undefined | null {
  const s = raw.replace(/[$,\s]/g, "");
  if (!s) return undefined;
  const n = Number(s);
  return Number.isFinite(n) && n > 0 ? n : null;
}

/** The trade to review after `id`: the next older one still to do, else the newest one still to do. */
export function nextToReview(trades: readonly ReviewTrade[], id: string): string | null {
  const todo = (t: ReviewTrade) => !t.review.done && t.id !== id;
  const from = trades.findIndex((t) => t.id === id);
  return (trades.slice(from + 1).find(todo) ?? trades.find(todo))?.id ?? null;
}
