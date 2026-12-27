import { describe, expect, test } from "bun:test";
import { parsePaperTrades, type PaperTrades } from "@stockwatcher/chart-core";
import { renderToStaticMarkup } from "react-dom/server";
import { money } from "@stockwatcher/app-state";
import { TradesPanelView } from "./TradesPanel.tsx";

const T = Date.UTC(2026, 11, 7, 14, 41);
const body = {
  lastId: 2,
  totals: { trades: 2, wins: 1, losses: 1, result: 1158.5 },
  trades: [
    { id: 2, symbol: "MSAI", side: "buy", qty: 1500, openedAt: T, closedAt: T + 60_000, entry: 2.1, exit: 2.927, result: 1240.5 },
    { id: 1, symbol: "AKAN", side: "sell", qty: 100, openedAt: T, closedAt: T, entry: 0.9012, exit: 1.7212, result: -82 },
  ],
} satisfies PaperTrades;

describe("the past trades panel", () => {
  test("lists every trade with its side, prices and result, and the server's totals", () => {
    const html = renderToStaticMarkup(<TradesPanelView data={parsePaperTrades(body)} onPick={() => {}} />);
    expect([...html.matchAll(/data-trade="(\d+)"/g)].map((m) => m[1])).toEqual(["2", "1"]);
    expect(html).toContain("Dec 7 09:42, MSAI, long 1,500 shares, in at 2.10, out at 2.93, +$1,240.50");
    expect(html).toContain("AKAN, short 100 shares, in at 0.9012, out at 1.72, −$82.00");
    expect(html).toContain("2 · 50% won");
    expect(html).toContain("Total +$1,158.50");
  });

  test("its options sit in the header, after the total", () => {
    const html = renderToStaticMarkup(<TradesPanelView data={parsePaperTrades(body)} onPick={() => {}} options={<b>options</b>} />);
    expect(html.indexOf("<b>options</b>")).toBeGreaterThan(html.indexOf("Total +$1,158.50"));
    expect(html.indexOf("<b>options</b>")).toBeLessThan(html.indexOf("data-trade"));
  });

  test("a body that is not one is refused, and a broken row is dropped", () => {
    for (const bad of [null, {}, { lastId: 1, trades: [] }, { ...body, totals: { ...body.totals, wins: "1" } }]) expect(parsePaperTrades(bad)).toBeNull();
    expect(parsePaperTrades({ ...body, trades: [{ id: 3 }, ...body.trades] })?.trades).toHaveLength(2);
  });

  test("money is signed, grouped and never minus zero", () => {
    expect([money(1234567.891), money(-0.004), money(-82), money(0.999)]).toEqual(["+$1,234,567.89", "$0.00", "−$82.00", "+$1.00"]);
  });
});
