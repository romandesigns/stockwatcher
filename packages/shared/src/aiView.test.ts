import { describe, expect, test } from "bun:test";
import { aiBlock, aiCalibCols, aiCheck, aiChgTone, aiEarlier, aiFill, aiFindPick, aiMarkTone, aiModelTag, type AiPanelMessage, type AiPickWire } from "./ai.ts";

const pick = (symbol: string, at_ns: number, prob = 0.5): AiPickWire => ({
  symbol,
  at_ns,
  price: 1,
  last: 1,
  chg: 0.1,
  prob,
  margin: null,
  nth: 1,
  version: "v1",
  reasons: [],
  facts: [],
  spark: { pre: [], post: [] },
  entry: null,
  state: "open",
  ret: null,
  mfe: null,
  mae: null,
  ends_ns: 0,
  calib_note: "",
});

const panel = (over: Partial<AiPanelMessage> = {}): AiPanelMessage => ({
  type: "ai.panel",
  v: 1,
  live: true,
  beta: true,
  model: { id: "b-good-2", version: "v1", source: "frozen", since: "2026-11-22", why: "", theta: 0.3, line: "b-good-2 · live since 22 Nov · next check tonight 8:40 PM ET" },
  ...over,
});

describe("aiBlock", () => {
  test("hidden without the feature or before the first frame", () => {
    expect(aiBlock({ panel: panel(), connected: true, available: false }).kind).toBe("hidden");
    expect(aiBlock({ panel: null, connected: false, available: true }).kind).toBe("hidden");
  });
  test("empty note from the server, or the not-live reason", () => {
    const e = aiBlock({ panel: panel({ top: [], empty: { kind: "none", text: "No edge right now", why: "Nothing moving" } }), connected: true, available: true });
    expect(e).toEqual({ kind: "empty", text: "No edge right now", why: "Nothing moving" });
    const off = aiBlock({ panel: panel({ live: false, why: "b-good is off" }), connected: true, available: true });
    expect(off).toEqual({ kind: "empty", text: "No edge right now", why: "b-good is off" });
  });
  test("picks capped at five", () => {
    const b = aiBlock({ panel: panel({ top: [1, 2, 3, 4, 5, 6].map((i) => pick(`S${i}`, i)) }), connected: true, available: true });
    expect(b.kind === "picks" && b.top.length).toBe(5);
  });
});

test("aiFill clamps and treats unknown as empty", () => {
  expect(aiFill(0.62)).toBe(0.62);
  expect(aiFill(1.4)).toBe(1);
  expect(aiFill(-1)).toBe(0);
  expect(aiFill(null)).toBe(0);
  expect(aiFill(Number.NaN)).toBe(0);
});

test("tones", () => {
  expect(aiMarkTone("hit")).toBe("good");
  expect(aiMarkTone("miss")).toBe("critical");
  expect(aiMarkTone("flat")).toBe("neutral");
  expect(aiMarkTone("open")).toBe("neutral");
  expect(aiChgTone(0.2)).toBe("good");
  expect(aiChgTone(-0.1)).toBe("critical");
  expect(aiChgTone(null)).toBe("neutral");
});

test("aiModelTag reads the server's label and tooltip", () => {
  expect(aiModelTag(panel())).toBeNull();
  expect(aiModelTag(null)).toBeNull();
  const p = panel();
  expect(aiModelTag({ ...p, model: { ...p.model, label: "v2", tooltip: "AI model version" } })).toEqual({ label: "v2", tooltip: "AI model version" });
});

test("aiEarlier drops the picks already shown on top", () => {
  const a = pick("AAA", 1);
  const b = pick("BBB", 2);
  expect(aiEarlier(panel({ top: [a], picks: [b, a] })).map((p) => p.symbol)).toEqual(["BBB"]);
});

test("aiFindPick follows the newest frame", () => {
  const old = pick("AAA", 1, 0.4);
  const fresh = { ...old, prob: 0.6 };
  expect(aiFindPick(panel({ top: [fresh] }), old)?.prob).toBe(0.6);
  expect(aiFindPick(panel({ top: [] }), old)?.prob).toBe(0.4);
  expect(aiFindPick(panel(), null)).toBeNull();
});

test("aiCheck hides until a pick has finished", () => {
  expect(aiCheck(null)).toBeNull();
  expect(aiCheck(panel())).toBeNull();
  expect(aiCheck(panel({ check: null }))).toBeNull();
  expect(aiCheck(panel({ check: { said: 0.43, happened: 0.2, n: 30, hits: 6, sessions: 1 } }))).toEqual({ said: 0.43, happened: 0.2, caption: "30 finished picks · 1 day" });
  expect(aiCheck(panel({ check: { said: 0.4, happened: 0, n: 1, hits: 0, sessions: 1 } }))?.caption).toBe("1 finished pick · 1 day");
});

test("aiCalibCols marks empty buckets unknown", () => {
  const cols = aiCalibCols([
    { lo: 0.2, hi: 0.3, n: 0, hits: 0, said: null, happened: null },
    { lo: 0.6, hi: 1, n: 10, hits: 6, said: 0.64, happened: 0.6 },
  ]);
  expect(cols.map((c) => c.known)).toEqual([false, true]);
  expect(cols[1]!.happened).toBe(0.6);
});
