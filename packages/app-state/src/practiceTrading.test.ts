import { describe, expect, test } from "bun:test";
import { closingShares, DEFAULT_PRACTICE_TRADING as D, parsePracticeTrading, practiceExits, practiceOutcome, practiceShares, stepped } from "./practiceTrading.ts";

const m = { balance: 200, buyingPower: 200 };

describe("practice trading options", () => {
  test("anything out of range or unknown reads as the default", () => {
    expect(parsePracticeTrading(null)).toEqual(D);
    expect(parsePracticeTrading({ riskPct: 90, shares: "5", stopPct: -1, feeUsd: 500, sizeBy: "x" })).toEqual(D);
    expect(parsePracticeTrading({ sizeBy: "shares", shares: 25, stopPct: 0, targetPct: 0, feeUsd: 1, confirm: false })).toEqual({ ...D, sizeBy: "shares", shares: 25, stopPct: 0, targetPct: 0, feeUsd: 1, confirm: false });
  });

  test("steps end at the first and last value, and find their way from a value between them", () => {
    expect([stepped("stopPct", 0, -1), stepped("stopPct", 0, 1), stepped("shares", 10_000, 1), stepped("shares", 60, 1), stepped("shares", 60, -1)]).toEqual([0, 1, 10_000, 75, 50]);
  });

  test("the mock-up's trade: $200, 2% risk, 5% stop, 10% target", () => {
    expect(practiceOutcome(D, m)).toEqual({ gain: 8, loss: 4 });
    // $80 of a $10 stock; the stop then loses the $4.
    expect(practiceShares(D, 10, m)).toBe(8);
    expect(practiceExits(D, "buy", 10)).toEqual({ takeProfit: 11, stopLoss: 9.5 });
    expect(practiceExits(D, "sell", 10)).toEqual({ takeProfit: 9, stopLoss: 10.5 });
    expect(practiceOutcome({ ...D, sizeBy: "shares" }, m)).toBeNull();
  });

  test("never more than the cash covers, the spread and the fee included", () => {
    const wide = { ...D, riskPct: 25, stopPct: 1, feeUsd: 5 };
    expect(practiceShares(wide, 1, m)).toBe(191);
    expect(practiceShares(wide, 500, m)).toBe(1);
    // No stop: what is put in is what is at risk.
    expect(practiceShares({ ...D, stopPct: 0 }, 1, m)).toBe(4);
  });

  test("exits are on the price grid, never at the entry, and may be off", () => {
    expect(practiceExits({ ...D, stopPct: 1, targetPct: 0 }, "buy", 0.0051)).toEqual({ stopLoss: 0.005 });
    expect(practiceExits({ ...D, stopPct: 0, targetPct: 0 }, "buy", 10)).toBeUndefined();
    expect(practiceExits({ ...D, targetPct: 100 }, "sell", 2)!.takeProfit).toBeGreaterThan(0);
  });

  test("closing is the opposite side of what is held", () => {
    expect([closingShares("sell", 8), closingShares("buy", 8), closingShares("buy", -3), closingShares("sell", 0)]).toEqual([8, 0, 3, 0]);
  });
});
