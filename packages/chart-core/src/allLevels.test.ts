import { expect, test } from "bun:test";
import { computeChartModel, type ChartState } from "./layout.ts";
import { allLevelsOn, DEFAULT_LAYERS, LEVEL_LAYER_IDS, layoutKeyLevels, parseLayers, roundLevels, serverKeyLevels, shownLayers, toggleAllLevels, toggleLayer, type ChartLayers } from "./levels.ts";
import { defaultViewport } from "./scale.ts";
import { fixtureSnapshot } from "./testFixture.ts";
import { DEFAULT_CHART_THEME } from "./theme.ts";
import type { ChartLevels } from "./types.ts";

// Owner, 2026-12-26: "once it's on, it should mark all the levels as well as the rounded numbers".

const prices = (p: number | null) => roundLevels(p).map((l) => l.price);

test("round numbers: the two nearest on each side, spaced for the price", () => {
  expect(prices(3.27)).toEqual([4, 3.5, 3, 2.5]);
  expect(prices(0.57)).toEqual([0.7, 0.6, 0.5, 0.4]);
  // Across a change of spacing each side uses its own.
  expect(prices(0.97)).toEqual([1.5, 1, 0.9, 0.8]);
  expect(prices(1.02)).toEqual([2, 1.5, 1, 0.9]);
  expect(prices(12.4)).toEqual([14, 13, 12, 11]);
  expect(prices(57)).toEqual([65, 60, 55, 50]);
  // On one: it is shown, with the next above.
  expect(prices(3.5)).toEqual([4.5, 4, 3.5, 3]);
  expect(prices(0.06)).toEqual([0.2, 0.1]);
  expect(prices(null)).toEqual([]);
  expect(prices(0)).toEqual([]);
});

test("All levels shows every level, and turning it off brings the person's own choice back", () => {
  const own: ChartLayers = { ...DEFAULT_LAYERS, premarket: false, halts: false };
  const on = toggleAllLevels(own);
  expect(allLevelsOn(on)).toBe(true);
  for (const id of LEVEL_LAYER_IDS) expect(shownLayers(on)[id]).toBe(true);
  // Halts are not a level: left alone.
  expect(shownLayers(on).halts).toBe(false);
  // It survives the settings sync.
  expect(parseLayers(JSON.parse(JSON.stringify(on)))).toEqual(on);
  expect(toggleAllLevels(on)).toEqual(own);
});

test("with All levels on, switching one level off keeps the others; every level on by hand is All levels", () => {
  const one = toggleLayer(toggleAllLevels(DEFAULT_LAYERS), "luld", false);
  expect(one.all).toBeUndefined();
  expect(LEVEL_LAYER_IDS.filter((id) => !shownLayers(one)[id])).toEqual(["luld"]);
  const every = toggleLayer(one, "luld", true);
  expect(allLevelsOn(every)).toBe(true);
  expect(allLevelsOn(toggleAllLevels(every))).toBe(false);
  // Not a level: the switch stays on.
  expect(toggleLayer(toggleAllLevels(DEFAULT_LAYERS), "fills", false).all).toBe(true);
});

const frame = (over: Partial<ChartLevels>): ChartLevels => ({ type: "chart.levels", symbol: "SMPL", timeframe: "5m", day: "2026-10-15", pmHigh: null, pmLow: null, hod: null, lod: null, open: null, prevClose: null, openingRanges: [], ...over });

test("yesterday's high comes from the server; an older server's frame has none", () => {
  expect(serverKeyLevels(frame({ prevHigh: 3.45 }))).toEqual([{ id: "prevHigh", label: "PDH", price: 3.45, layer: "prevHigh" }]);
  expect(serverKeyLevels(frame({}))).toEqual([]);
  expect(serverKeyLevels(frame({ prevHigh: null }))).toEqual([]);
});

test("round numbers never take a real level's place and are never pinned to the edge", () => {
  const snap = fixtureSnapshot("5m", 60);
  const state: ChartState = { timeframe: "5m", candles: snap.candles, gaps: snap.gaps, profile: snap.profile, inspectT: null, pointer: null };
  const model = computeChartModel(state, defaultViewport(snap.candles.length), { width: 768, height: 520 });
  const { lo, hi } = model.price!;
  const mid = (lo + hi) / 2;
  const round = (price: number) => ({ id: "round" as const, label: "RN", price, layer: "round" as const });
  const texts = (levels: Parameters<typeof layoutKeyLevels>[1]) => layoutKeyLevels(model, levels, DEFAULT_CHART_THEME).flatMap((p) => (p.kind === "text" ? [p.text] : []));
  expect(texts([round(mid), round(hi * 2), round(lo / 2)]).map((t) => t.slice(0, 2))).toEqual(["RN"]);
  const both = texts([round(mid), { id: "prevHigh", label: "PDH", price: mid, layer: "prevHigh" }]);
  expect(both).toHaveLength(1);
  expect(both[0]!.startsWith("PDH ")).toBe(true);
});
