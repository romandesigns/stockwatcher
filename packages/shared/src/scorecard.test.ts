import { describe, expect, test } from "bun:test";
import { evidenceBar, evidenceText, parseEvidence, parseScorecard, pct, scorecardRows } from "./scorecard.ts";

const kind = (k: string, scored: number, follow: number) => ({ kind: k, fired: scored + 1, scored, follow_through: follow, stopped: scored - follow, rate: scored ? follow / scored : null, phone: { sent: 2, symbol_limit: 1 }, desk: {}, segments: { rth: { fired: 1, scored: 1, follow_through: 1, stopped: 0 } }, batch: {} });

const record = { verdict: "unproven", trades: 200, days: 21, wins: 60, net_pct: -3.45, gross_pct: 0.1, low_pct: -4.2, high_pct: 0.4, no_quote: 3, no_entry: 1, forward_trades: 12, forward_days: 2, need_trades: 100, need_days: 20 };

describe("a record after costs", () => {
  test("is read per kind, an unknown verdict is dropped, an older server has none", () => {
    const e = parseEvidence({ evidence: { "runners.fast": record, "runners.run": { ...record, verdict: "great" }, junk: 3 } });
    expect(Object.keys(e)).toEqual(["runners.fast"]);
    expect(parseEvidence({ days: [] })).toEqual({});
    const days = parseScorecard({ days: [{ date: "2026-12-24", kinds: [kind("runners.fast", 4, 1), kind("runners.run", 4, 1)] }] });
    expect(scorecardRows(days, e).map((r) => r.evidence?.net_pct ?? null)).toEqual([null, -3.45]);
    expect(scorecardRows(days)[0]!.evidence).toBeNull();
  });
  test("says what it rests on and what is still missing", () => {
    const e = parseEvidence({ evidence: { a: record } }).a!;
    expect(evidenceText(e)).toBe("−3.5% per trade after the spread (+0.1% before it), most likely between −4.2% and +0.4%. 200 trades on 21 days, 30% made money. To be proven it must make money on new days: 12 of 100 trades, 2 of 20 days so far.");
    expect(evidenceText({ ...e, verdict: "losing" })).not.toContain("To be proven");
    expect(evidenceText({ ...e, trades: 0 })).toContain("no result");
  });
  test("the bar has zero in the middle and stays inside", () => {
    const e = parseEvidence({ evidence: { a: { ...record, low_pct: -20, net_pct: 0, high_pct: 4 } } }).a!;
    expect(evidenceBar(e)).toEqual({ low: 0, mid: 0.5, high: 0.75 });
    expect(evidenceBar({ ...e, low_pct: null })).toBeNull();
  });
});

describe("scorecard", () => {
  test("parses days newest first and drops malformed ones", () => {
    const days = parseScorecard({
      days: [
        { date: "2026-10-23", computed_at: "x", rule: { target_pct: 10, stop_pct: 5, window_min: 30 }, kinds: [kind("runners.burst", 10, 4)] },
        { date: "2026-10-26", kinds: [kind("runners.fast", 5, 1), { nope: true }] },
        { date: "not a date", kinds: [] },
        "junk",
      ],
    });
    expect(days.map((d) => d.date)).toEqual(["2026-10-26", "2026-10-23"]);
    expect(days[0]!.kinds.length).toBe(1);
    expect(days[0]!.rule).toEqual({ target_pct: 10, stop_pct: 5, window_min: 30 });
    expect(days[1]!.kinds[0]!.phone).toEqual({ sent: 2, symbol_limit: 1 });
    expect(parseScorecard(null)).toEqual([]);
    expect(parseScorecard({ days: "x" })).toEqual([]);
  });

  test("rows follow the kind order, carry the latest day, the trend and the pooled rate", () => {
    const days = parseScorecard({
      days: [
        { date: "2026-10-26", kinds: [kind("runners.fast", 4, 1)] },
        { date: "2026-10-23", kinds: [kind("runners.burst", 10, 4), kind("runners.fast", 6, 2)] },
      ],
    });
    const rows = scorecardRows(days);
    expect(rows.map((r) => r.label)).toEqual(["Buying burst", "Fast move"]);
    const fast = rows[1]!;
    expect(fast.latest?.scored).toBe(4);
    expect(fast.trend).toEqual([2 / 6, 1 / 4]);
    expect(fast.pooled).toEqual({ scored: 10, follow_through: 3, rate: 0.3 });
    // Burst did not fire on the latest day: no latest line, a gap at the end of its trend.
    expect(rows[0]!.latest).toBeNull();
    expect(rows[0]!.trend).toEqual([0.4, null]);
    expect(pct(0.425)).toBe("43%");
    expect(pct(null)).toBe("—");
  });
});
