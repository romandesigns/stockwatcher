import { describe, expect, test } from "bun:test";
import { TooltipProvider } from "@stockwatcher/chart-web/ui";
import type { ReviewTrade, TradeReviewView } from "@stockwatcher/shared";
import { renderToStaticMarkup } from "react-dom/server";
import { TradesBody } from "./TradesView.tsx";

const trade = (o: Partial<ReviewTrade>): ReviewTrade => ({ id: "MOBX_2026-12-11_0", symbol: "MOBX", side: "buy", qty: 40, day: "2026-12-11", time: "09:41:10", endDay: "2026-12-11", endTime: "09:50:00", entry: 2.22, exit: 2.13, result: -3.6, running: 1.4, risk: -1, review: { checks: {}, habits: [], done: false }, alert: null, ...o });
const view: TradeReviewView = {
  rev: 3,
  acct: "real",
  trades: [trade({}), trade({ id: "QXL_2026-12-10_0", symbol: "QXL", result: 5, running: 5, review: { setup: "Pullback", checks: {}, habits: ["Chased"], lesson: "Wait for the <b>20</b>", done: true } })],
  open: [{ symbol: "AAL", day: "2026-12-12", qty: 1.5, entry: 14.2 }],
  orphans: 1,
  todo: 1,
  stats: { trades: 2, wins: 1, losses: 1, total: 1.4, average: 0.7, rate: 0.5, averageWin: 5, averageLoss: 3.6, need: 0.42 },
  groups: [{ name: "Setup", rows: [{ name: "Pullback", trades: 1, wins: 1, total: 5, average: 5, few: true }] }],
  rules: [
    { id: "c1", text: "MACD is above zero and rising", on: true, yes: null, no: { trades: 2, average: -1.5 } },
    { id: "c2", text: "Old rule", on: false, yes: null, no: null },
  ],
  enough: 20,
};
const html = (page: "trades" | "results" | "checklist", v = view) => renderToStaticMarkup(<TooltipProvider><TradesBody view={v} page={page} onAdd={() => {}} /></TooltipProvider>);
const accents = (out: string) => out.match(/bg-primary text-primary-foreground/g)?.length ?? 0;

describe("Insights › My trades", () => {
  test("the trades: headline, rows, what is open and what was left out", () => {
    const out = html("trades");
    for (const text of ["Up $1.40 over 2 trades", "to review", "Dec 11 · Pullback", "Still open", "1.5 at 14.20", "1 sell is left out"]) expect(out).toContain(text);
  });
  test("the results: the win rate against break-even, thin rows faded and named", () => {
    const out = html("results");
    for (const text of ["You win often enough to come out ahead", "Break even at 42%", "Only 2 trades so far", "opacity-60", "Faded rows"]) expect(out).toContain(text);
  });
  test("the checklist: each rule's record, rules set aside, lessons as text", () => {
    const out = html("checklist");
    for (const text of ["False 2×, average −$1.50", "Set aside", "Put back", "Make it a rule", "&lt;b&gt;20&lt;/b&gt;"]) expect(out).toContain(text);
    expect(accents(out)).toBe(1);
  });
  test("nothing yet: one way in for the real account, none for practice", () => {
    const none = { ...view, trades: [] };
    expect(html("trades", none)).toContain("Add a report");
    expect(accents(html("results", none))).toBe(1);
    expect(html("trades", { ...none, acct: "practice" })).not.toContain("<button");
  });
  test("house rule: no borders", () => {
    for (const p of ["trades", "results", "checklist"] as const) expect(html(p)).not.toMatch(/class="[^"]*\bborder\b/);
  });
});
