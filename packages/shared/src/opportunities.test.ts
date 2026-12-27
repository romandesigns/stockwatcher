import { describe, expect, test } from "bun:test";
import { createOpportunitiesChannel, opportunityItemCount, opportunityRecord, opportunitySections, opportunityToday, type OpportunitiesSnapshotMessage, type TestTradeWire } from "./opportunities.ts";
import { opportunityOrder, orderBlocked, planFor, planPrice, type OpportunityAccount } from "./opportunity.ts";
import type { SetupEvidence } from "./scorecard.ts";
import { parseTradeCheck, tradeWarnings } from "./tradeCheck.ts";

const trade = (over: Partial<TestTradeWire>): TestTradeWire => ({ symbol: "DONE", at: 1, state: "done", buy: 2, price: 2.2, stop: 1.9, target: 2.2, spreadBp: 40, netPct: 9.6, how: "target", ...over });
const snap = (over: Partial<OpportunitiesSnapshotMessage> = {}): OpportunitiesSnapshotMessage => ({
  type: "opportunities.snapshot",
  now: 5,
  rule: { maxSpreadBp: 100 },
  study: { from: "2026-11-25", to: "2026-12-24", trades: 1420, wins: 501, netPct: -1.02, lowPct: -1.46, highPct: -0.56 },
  waiting: [{ symbol: "WAIT", at: 3, price: 2.2, buy: 2, awayPct: 10, upPct: 22.2, near: 0.4, spreadBp: 50 }],
  trades: [trade({ symbol: "NOW", state: "entry", netPct: -0.4, how: null, price: 2 }), trade({})],
  today: { trades: 1, wins: 1, netPct: 9.6 },
  ...over,
});

describe("the Opportunities list", () => {
  test("what can be taken now comes first, and only it wears the accent", () => {
    const s = opportunitySections(snap());
    expect(s.map((x) => [x.id, x.rows.map((r) => r.symbol)])).toEqual([
      ["entry", ["NOW"]],
      ["wait", ["WAIT"]],
      ["tests", ["DONE"]],
    ]);
    expect(s.flatMap((x) => x.rows).filter((r) => r.tone === "accent").map((r) => r.symbol)).toEqual(["NOW"]);
    expect(s[1]!.rows[0]).toMatchObject({ lead: "Wait for $2.00", detail: "$2.20 now, 10.0% above · spread 0.50%", bar: 0.4 });
    expect(s[2]!.rows[0]).toMatchObject({ lead: "+9.6%", tone: "good", alert: null });
    expect(opportunitySections(snap({ waiting: [], trades: [] }))).toEqual([]);
  });

  test("a dip whose spread has widened past the line is not pointed at, and says why", () => {
    const row = opportunitySections(snap({ waiting: [], trades: [trade({ state: "entry", netPct: -3.6, how: null, spreadBp: 362 })] }))[0]!.rows[0];
    expect(row).toMatchObject({ tone: "muted", detail: "Costly now: spread 3.6%" });
  });

  test("a trade that never got in, or is still open, is no win or loss", () => {
    const rows = opportunitySections(snap({ waiting: [], trades: [trade({ state: "missed", netPct: null, how: null }), trade({ state: "running", netPct: 3, how: null })] }))[0]!.rows;
    expect(rows.map((r) => [r.lead, r.tone])).toEqual([
      ["No trade", "muted"],
      ["+3.0%", "muted"],
    ]);
  });

  test("the record is the study's until enough new trades are in, then the scorecard's", () => {
    const e = (over: Partial<SetupEvidence>) => ({ verdict: "unproven", trades: 12, net_pct: 2, need_trades: 100, ...over }) as SetupEvidence;
    expect(opportunityRecord(snap(), undefined)).toEqual({ verdict: "losing", label: "Loses money", text: "−1.0% a trade after costs in 1,420 tests" });
    expect(opportunityRecord(snap(), e({}))).toMatchObject({ verdict: "losing", text: "−1.0% a trade after costs in 1,420 tests · 12 of 100 new ones in" });
    expect(opportunityRecord(snap(), e({ trades: 150, verdict: "proven" }))).toMatchObject({ verdict: "proven", text: "+2.0% a trade after costs in 150 tests" });
    expect(opportunityToday(snap())).toBe("Today 1 of 1 made money, +9.6% a trade");
    expect(opportunityToday(snap({ today: { trades: 0, wins: 0, netPct: null } }))).toBeNull();
  });

  test("the channel opts in with its first listener and forgets the list with its last", () => {
    const said: string[] = [];
    const c = createOpportunitiesChannel({ subscribe: () => said.push("on"), unsubscribe: () => said.push("off") });
    c.setAvailable(true);
    const off = c.subscribe(() => {});
    c.apply(snap());
    expect(opportunityItemCount(c.get())).toBe(3);
    c.setConnected(false);
    expect(c.get()).toMatchObject({ connected: false, available: true });
    expect(opportunityItemCount(c.get())).toBe(3);
    off();
    expect(said).toEqual(["on", "off"]);
    expect(opportunityItemCount(c.get())).toBe(0);
  });
});

describe("a trade planned from the list", () => {
  const alert = opportunitySections(snap())[1]!.rows[0]!.alert!;
  const account = (over: object = {}): OpportunityAccount => ({ account: { startingCash: 200, cash: 200, realizedPnl: 0, buyingPower: 200, ...over }, positions: [], orders: [] });

  test("above the price to wait for, the order waits at it; at or below, it buys at once", () => {
    const plan = planFor(alert, 2.2, account())!;
    expect(plan).toMatchObject({ entry: 2, stop: 1.9, target: 2.2 });
    expect(opportunityOrder("WAIT", plan, false, planPrice(alert, 2.2) !== 2.2)).toMatchObject({ orderType: "limit", limitPrice: 2 });
    expect(planPrice(alert, 1.98)).toBe(1.98);
    expect(opportunityOrder("WAIT", plan, false, planPrice(alert, 1.98) !== 1.98)).toMatchObject({ orderType: "market" });
  });

  test("a day past its loss limit takes no new trade", () => {
    expect(orderBlocked(alert, 2.2, account({ dayPnl: -12.4, stoppedToday: true }))).toContain("Down $12.40 today");
    expect(orderBlocked(alert, 2.2, account({ dayPnl: -5, stoppedToday: false }))).toBeNull();
  });
});

describe("can I trade this?", () => {
  const check = (over: object) => parseTradeCheck({ symbol: "A", tradable: "yes", spreadBp: 40, shares5m: 10_000, dollars5m: 400_000, maxSpreadBp: 100, ...over });
  test("quiet when it is cheap and the order is small", () => {
    expect(tradeWarnings(check({}), 500)).toEqual([]);
    expect(tradeWarnings(null, 500)).toEqual([]);
  });
  test("each problem in plain words", () => {
    expect(tradeWarnings(check({ tradable: "costly", spreadBp: 214 }), null)[0]).toContain("2.1%");
    expect(tradeWarnings(check({ tradable: "thin", dollars5m: 84_200 }), null)[0]).toContain("$84K");
    expect(tradeWarnings(check({ tradable: "unknown", spreadBp: null }), null)).toHaveLength(1);
    expect(tradeWarnings(check({}), 1_200)[0]).toContain("12% of the shares");
    expect(tradeWarnings(check({}), 50_000)[0]).toContain("More than all");
  });
  test("a body that is not an answer is none", () => {
    for (const b of [null, {}, { symbol: "A" }, "x"]) expect(parseTradeCheck(b)).toBeNull();
    expect(check({ tradable: "new word" })!.tradable).toBe("unknown");
  });
});
