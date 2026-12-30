import { describe, expect, test } from "bun:test";
import { alertLine, nextToReview, parseReviewRev, parseTradeReview, reportSummary, reviewHeadline, reviewTime, ruleScore, tradeFacts, tradeLadder, tradeReviewApi, typedPrice, winHeadline, type ReviewStats, type ReviewTrade } from "./tradeReview.ts";

const trade = (o: Partial<ReviewTrade> = {}): ReviewTrade => ({ id: "LAES_2026-12-10_0", symbol: "LAES", side: "buy", qty: 23, day: "2026-12-10", time: "09:55:00", endDay: "2026-12-10", endTime: "10:30:00", entry: 3.84, exit: 3.71, result: -2.99, running: -8.91, risk: -0.76, review: { checks: {}, habits: [], done: false }, alert: null, ...o });
const stats = (o: Partial<ReviewStats> = {}): ReviewStats => ({ trades: 7, wins: 2, losses: 5, total: -8.91, average: -1.27, rate: 2 / 7, averageWin: 5, averageLoss: 3.78, need: 0.43, ...o });

describe("trade review", () => {
  test("headlines", () => {
    expect(reviewHeadline(stats())).toBe("Down $8.91 over 7 trades");
    expect(reviewHeadline(stats({ trades: 1, total: 1234.5 }))).toBe("Up $1,234.50 over 1 trade");
    expect(winHeadline(stats())).toBe("You win 29% and need 43% to break even");
    expect(winHeadline(stats({ rate: 0.5 }))).toBe("You win often enough to come out ahead");
    expect(winHeadline(stats({ need: undefined }))).toBe("You won 2 of 7");
  });

  test("a trade's lines", () => {
    expect(tradeFacts(trade())).toBe("23 shares · Dec 10, 2026, 9:55 AM · lost 0.8× the risk");
    expect(tradeFacts(trade({ side: "sell", time: null, risk: null, endDay: "2026-12-11" }))).toBe("23 shares short · Dec 10, 2026 to Dec 11");
    expect(alertLine(trade())).toBeNull();
    expect(alertLine(trade({ alert: { time: "09:40:00", price: 0.6505, kind: "Buying burst", when: "before" } }))).toBe("StockWatcher rang at 9:40 AM at $0.6505, before you bought.");
    expect(reviewTime("13:05:30")).toBe("1:05 PM");
  });

  test("a rule's record and a file's summary", () => {
    expect(ruleScore({ id: "c1", text: "", on: true, yes: { trades: 3, average: 1.5 }, no: { trades: 1, average: -4 } })).toBe("True 3×, average +$1.50 · False 1×, average −$4.00");
    expect(ruleScore({ id: "c1", text: "", on: true, yes: null, no: null })).toBe("Not used in a review yet");
    const read = { kind: "Robinhood", buys: 2, sells: 1, from: "2026-12-11", to: "2026-12-11", times: false, other: 1, options: 0, bad: 0 };
    expect(reportSummary(read)).toBe("Robinhood: 2 buys and 1 sell, Dec 11, 2026. Leaving out 1 row for deposits, dividends and the like. It has no times, so results by time of day stay empty.");
    expect(reportSummary({ ...read, kind: null })).toContain("doesn't look like a trade report");
    expect(reportSummary({ ...read, buys: 0, sells: 0, options: 4 })).toContain("4 options rows");
  });

  test("the ladder never words two marks on one spot", () => {
    const close = tradeLadder(trade({ review: { checks: {}, habits: [], done: false, stop: 3.7, target: 4.18 } }));
    for (const row of ["above", "below"] as const) {
      const xs = close.filter((m) => m.row === row).map((m) => m.at).sort();
      xs.forEach((x, i) => i > 0 && expect(x - xs[i - 1]!).toBeGreaterThan(0.2));
    }
    expect(close.find((m) => m.label === "Target")!.at).toBeCloseTo(0.91, 6);
    expect(tradeLadder(trade({ entry: 2, exit: 2 })).map((m) => m.at)).toEqual([0.5, 0.5]);
    expect(tradeLadder(trade({ side: "sell" })).map((m) => m.label)).toEqual(["Sold", "Bought"]);
  });

  test("typed prices, the next trade, what is no view", () => {
    expect([typedPrice(" $3.67 "), typedPrice(""), typedPrice("abc"), typedPrice("0")]).toEqual([3.67, undefined, null, null]);
    const done = { checks: {}, habits: [], done: true };
    const list = [trade({ id: "c" }), trade({ id: "b" }), trade({ id: "a", review: done })];
    expect([nextToReview(list, "c"), nextToReview(list, "b"), nextToReview([list[2]!], "a")]).toEqual(["b", "c", null]);
    expect([parseTradeReview("<html>"), parseTradeReview({ trades: [{}] })]).toEqual([null, null]);
    expect([parseReviewRev({ rev: 3 }), parseReviewRev(null)]).toEqual([3, 0]);
  });

  test("requests carry the token and failures come in words", async () => {
    const seen: [string, RequestInit][] = [];
    const old = globalThis.fetch;
    const answer = (status: number, body: unknown) => {
      globalThis.fetch = (async (url: string, init: RequestInit) => (seen.push([url, init]), new Response(JSON.stringify(body), { status }))) as unknown as typeof fetch;
    };
    try {
      const api = tradeReviewApi((p) => `https://x${p}`, () => "t");
      answer(200, { ok: true });
      await api.setRule("c1", false);
      expect(seen[0]![0]).toBe("https://x/api/review/rule");
      expect(new Headers(seen[0]![1].headers).get("authorization")).toBe("Bearer t");
      expect(JSON.parse(seen[0]![1].body as string)).toEqual({ id: "c1", on: false });
      answer(400, { message: "No such rule." });
      expect(api.setRule("x", true)).rejects.toThrow("No such rule.");
      await Bun.sleep(0);
      answer(404, null);
      expect(api.view("real")).rejects.toThrow("needs an update");
      await Bun.sleep(0);
      answer(401, null);
      expect(api.view("real")).rejects.toThrow("Sign in");
      await Bun.sleep(0);
    } finally {
      globalThis.fetch = old;
    }
  });
});
