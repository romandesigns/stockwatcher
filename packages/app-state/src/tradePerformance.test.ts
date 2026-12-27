import { expect, test } from "bun:test";
import type { PaperTrade } from "@stockwatcher/chart-core";
import { inPeriod, ofOutcome, performanceOf, totalOf, weekStart } from "./tradePerformance.ts";

const at = (day: number, h: number) => Date.UTC(2026, 11, day, h + 5, 30);
const trade = (id: number, symbol: string, result: number, day: number, hour: number, madeAt?: number): PaperTrade => ({ id, symbol, side: "buy", qty: 10, openedAt: at(day, hour), closedAt: at(day, hour) + 60_000, entry: 1, exit: 1, result, ...(madeAt ? { madeAt } : {}) });
// Made 1, 2, 3, 4: the replay went back from Dec 9 to Dec 7.
const LIST = [trade(4, "AAA", 0, 7, 12), trade(3, "BBB", -4, 7, 10), trade(2, "AAA", -2, 9, 9), trade(1, "AAA", 10, 9, 9)];

test("the figures, with a break-even trade neither won nor lost", () => {
  const p = performanceOf(LIST);
  expect([p.total, p.won, p.lost, p.rate, p.averageWin, p.averageLoss, p.best, p.worst]).toEqual([4, 1, 2, 33, 10, -3, 10, -4]);
  expect(p.curve.map((x) => x.value)).toEqual([0, 10, 8, 4, 4]);
  expect(p.days).toEqual([{ label: "Dec 7", value: -4 }, { label: "Dec 9", value: 8 }]);
  expect(p.hours).toEqual([{ label: "9a", value: 2 }, { label: "10a", value: 1 }, { label: "11a", value: 0 }, { label: "12p", value: 1 }]);
  expect(p.stocks).toEqual([{ symbol: "AAA", result: 8, trades: 3 }, { symbol: "BBB", result: -4, trades: 1 }]);
});

test("no trades is a quiet zero", () => {
  const p = performanceOf([]);
  expect([p.total, p.rate, p.best, p.worst, p.days.length, p.hours.length, p.curve.length]).toEqual([0, null, 0, 0, 0, 0, 1]);
});

test("this week is when a trade was made, not the day it replays", () => {
  const now = new Date(2026, 11, 27, 13).getTime(); // a Sunday: the week began on Monday the 21st
  expect(new Date(weekStart(now)).toString()).toContain("Mon Dec 21 2026 00:00:00");
  const before = weekStart(now) - 1;
  const list = [trade(3, "AAA", 1, 7, 9, now), trade(2, "AAA", 1, 7, 9, before), trade(1, "AAA", 1, 23, 9)];
  expect(inPeriod(list, "week", now).map((t) => t.id)).toEqual([3]);
  expect(inPeriod(list, "all", now)).toHaveLength(3);
  expect(inPeriod(Array.from({ length: 30 }, (_, i) => trade(30 - i, "A", 1, 7, 9)), "10", now).map((t) => t.id)).toEqual([30, 29, 28, 27, 26, 25, 24, 23, 22, 21]);
});

test("the history's filters", () => {
  expect(ofOutcome(LIST, "won", null).map((t) => t.id)).toEqual([1]);
  expect(ofOutcome(LIST, "lost", "AAA").map((t) => t.id)).toEqual([2]);
  expect(totalOf(ofOutcome(LIST, "all", "BBB"))).toBe(-4);
});
