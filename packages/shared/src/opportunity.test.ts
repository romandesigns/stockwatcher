import { describe, expect, test } from "bun:test";
import { accountBalance, lateNote, noticeAlert, opportunityOrder, opportunityPlan, orderBlocked, planFor, rocketAlert, type OpportunityAccount, type OpportunityAlert } from "./opportunity.ts";
import type { RocketRowWire } from "./rocket.ts";

const row = (over: Partial<RocketRowWire>) => ({ id: "a", s: "ROCK", at: 1000, p: 2, last: 2.1, pc: 2, score: 1, reasons: [], outcome: { state: "pending", gain: null, drawdown: null, partial: false }, ...over }) as RocketRowWire;

describe("the opportunity plan", () => {
  test("$200 risks $4: about $80 of stock, stop -5%, target +10%", () => {
    const p = opportunityPlan(4, 0, 200, 200)!;
    expect(p).toMatchObject({ stop: 3.8, target: 4.4, qty: 20, spend: 80 });
    expect(p.loss).toBeCloseTo(4, 6);
    expect(p.gain).toBeCloseTo(8, 6);
  });
  test("the spread counts inside the risk, so a costly stock gets fewer shares", () => {
    const p = opportunityPlan(4, 200, 200, 200)!;
    expect(p.qty).toBe(14);
    expect(p.loss).toBeLessThanOrEqual(4);
    expect(p.spreadCost).toBeCloseTo(14 * 0.08, 6);
  });
  test("a stopped trade never loses more than 2% and never spends more than there is", () => {
    for (const price of [0.1234, 0.99, 1.003, 3.37, 24.99])
      for (const bp of [0, 35, 480])
        for (const [bal, cash] of [[200, 200], [237.5, 60], [100_000, 100_000]] as const) {
          const p = opportunityPlan(price, bp, bal, cash);
          if (!p) continue;
          expect(p.loss).toBeLessThanOrEqual(bal * 0.02 + 1e-6);
          expect(p.spend).toBeLessThanOrEqual(cash);
          expect(p.stop).toBeLessThan(price);
          expect(p.target).toBeGreaterThan(price);
        }
  });
  test("size grows with the account; nothing when not even one share fits", () => {
    expect(opportunityPlan(4, 0, 400, 400)!.qty).toBe(40);
    expect(opportunityPlan(100, 0, 200, 200)).toBeNull();
    expect(opportunityPlan(4, 0, 200, 3)).toBeNull();
    expect(opportunityPlan(0, 0, 200, 200)).toBeNull();
    expect(accountBalance({ startingCash: 200, realizedPnl: 12.5 })).toBe(212.5);
  });
  test("an unknown spread is unknown, not free", () => {
    expect(opportunityPlan(4, null, 200, 200)!.spreadCost).toBeNull();
  });
});

describe("the order", () => {
  const alert: OpportunityAlert = { symbol: "ROCK", kind: "runners.burst", at: 0, price: 4, spreadBp: 0 };
  const acct = (over: Partial<OpportunityAccount> = {}): OpportunityAccount => ({ account: { startingCash: 200, cash: 200, realizedPnl: 0, buyingPower: 200 }, positions: [], orders: [], ...over });
  test("a market buy with its stop and target; Alpaca gets a limit on the tick grid", () => {
    const plan = planFor(alert, 4, acct())!;
    expect(opportunityOrder("ROCK", plan, false)).toEqual({ symbol: "ROCK", side: "buy", qty: 20, orderType: "market", bracket: { takeProfit: 4.4, stopLoss: 3.8 } });
    expect(opportunityOrder("ROCK", plan, true)).toMatchObject({ orderType: "limit", limitPrice: 4.02 });
  });
  test("blocked only by what would make it another trade", () => {
    expect(orderBlocked(alert, 4, acct())).toBeNull();
    expect(orderBlocked({ ...alert, past: true }, 4, acct())).toContain("finished day");
    expect(orderBlocked(alert, 4, null)).toContain("not connected");
    expect(orderBlocked(alert, null, acct())).toContain("live price");
    expect(orderBlocked(alert, 4, acct({ positions: [{ symbol: "ROCK", qty: 3 }] }))).toContain("already hold");
    expect(orderBlocked(alert, 4, acct({ positions: [{ symbol: "ROCK", qty: 0 }, { symbol: "ELSE", qty: 3 }] }))).toBeNull();
    expect(orderBlocked(alert, 4, acct({ orders: [{ symbol: "ROCK", side: "buy", status: "open" }] }))).toContain("already waiting");
    expect(orderBlocked(alert, 4, acct({ orders: [{ symbol: "ROCK", side: "buy", status: "filled" }] }))).toBeNull();
    // Cash tied up in other trades counts: the plan is sized to what is free.
    expect(planFor(alert, 4, acct({ account: { startingCash: 200, cash: 41, realizedPnl: 0, buyingPower: 41 } }))!.qty).toBe(10);
  });
});

describe("the alert it opens from", () => {
  test("a Runners row uses its newest path and that path's time", () => {
    expect(rocketAlert(row({}))).toMatchObject({ kind: "runners.new", at: 1000, price: 2, spreadBp: null });
    expect(rocketAlert(row({ kind: "burst", spread_bp: 40 }))).toMatchObject({ kind: "runners.burst", spreadBp: 40 });
    // The fire price of a later path is not on the row, so none is claimed.
    expect(rocketAlert(row({ also: [{ kind: "fast", at: 5000 }] }))).toMatchObject({ kind: "runners.fast", at: 5000, price: null });
  });
  test("a notice keys to its scorecard kind; a price alert is not a setup", () => {
    const n = { event_id: "e", symbol: "ROCK", at: 1, price: 2 };
    expect(noticeAlert({ ...n, notice: "ross.trigger", spread_bp: 12 }, true)).toEqual({ symbol: "ROCK", kind: "ross.trigger", at: 1, price: 2, spreadBp: 12, past: true });
    expect(noticeAlert({ ...n, notice: "runners.pullback", title: "Crossing now" }, false)?.kind).toBe("runners.pullback.crossing");
    expect(noticeAlert({ ...n, notice: "runners.pullback", title: "Pullback setting up" }, false)?.kind).toBe("runners.pullback.setup");
    expect(noticeAlert({ ...n, notice: "price.alert" }, false)).toBeNull();
    expect(noticeAlert({ event_id: "e", notice: "ross.trigger" }, false)).toBeNull();
  });
  test("a late alert says so", () => {
    const a: OpportunityAlert = { symbol: "ROCK", kind: "runners.burst", at: 0, price: 2, spreadBp: null };
    expect(lateNote(a, 30_000, 2.2)).toBeNull();
    expect(lateNote(a, 14 * 60_000, 2.2)).toBe("Fired 14 min ago, price +10.0% since. The record is for buying within seconds.");
    expect(lateNote({ ...a, price: null }, 125 * 60_000, 2.2)).toContain("2 h 5 min ago. ");
  });
});
