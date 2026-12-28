import { expect, test } from "bun:test";
import type { PressureCard } from "@stockwatcher/shared";
import { NO_TAB_VIEW, sameTabView, tabChange, tabLinePath, tabMark, tickerTabView } from "./tickerTabModel";

const MIN = 60_000;
const candles = Array.from({ length: 90 }, (_, i) => ({ t: i * MIN, o: 1 + i / 100, c: 1 + i / 100 }));

test("the change is the header's, the line the last hour", () => {
  const v = tickerTabView({ prevClose: 1, session: null, candles });
  expect(v.change).toBeCloseTo(89, 6);
  expect(v.line).toHaveLength(60);
  expect(v.line.at(-1)).toBeCloseTo(1.89, 6);
  // No close to compare with: a line, no made-up percent.
  expect(tickerTabView({ prevClose: null, session: null, candles }).change).toBeNull();
  expect(tickerTabView({ prevClose: 1, session: null, candles: [] })).toBe(NO_TAB_VIEW);
  expect(tickerTabView(undefined)).toBe(NO_TAB_VIEW);
});

test("the percent stays short", () => {
  expect([47.52, -3.04, 0.02, -0.02, 99.97, 999.4, 1234.5, null].map(tabChange)).toEqual(["+47.5%", "-3.0%", "+0.0%", "+0.0%", "+100%", "+999%", "+1.2k%", ""]);
});

test("one mark: a halt building before a run", () => {
  const board = [{ symbol: "ICCM" }] as PressureCard[];
  expect(tabMark("ICCM", board, { state: "running" })).toBe("halt");
  expect(tabMark("LAES", board, { state: "running" })).toBe("running");
  expect(tabMark("LAES", board, { state: "pullback" })).toBeNull();
  expect(tabMark("LAES", [], undefined)).toBeNull();
});

test("an unchanged tab is not drawn again; the line fits its box, flat in the middle", () => {
  const v = tickerTabView({ prevClose: 1, session: null, candles });
  expect(sameTabView(v, { ...v, line: [...v.line] })).toBe(true);
  expect(sameTabView(v, { ...v, change: 3 })).toBe(false);
  expect(sameTabView(undefined, v)).toBe(false);
  expect(tabLinePath([1, 2], 50, 14)).toBe("M0.0 13.0L50.0 1.0");
  expect(tabLinePath([2, 2], 50, 14)).toBe("M0.0 7.0L50.0 7.0");
  expect(tabLinePath([2], 50, 14)).toBe("");
});
