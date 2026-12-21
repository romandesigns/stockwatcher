import { describe, expect, test } from "bun:test";
import { computeChartModel, layoutChart, lastCandle, formatCountdown, type ChartState } from "./layout.ts";
import { priceY, yPrice } from "./scale.ts";
import { defaultViewport } from "./scale.ts";
import { DEFAULT_CHART_THEME } from "./theme.ts";
import { fixtureSnapshot } from "./testFixture.ts";
import type { RectPrim, TextPrim } from "./displayList.ts";

// The countdown under the last-price tag never sits under another price-column tag (owner's
// chart, 2026-12-21: an alert's 0.15 tag covered it under the 0.18 tag).

const snap = fixtureSnapshot("5m", 60);
const base: ChartState = { timeframe: "5m", candles: snap.candles, gaps: snap.gaps, profile: snap.profile, inspectT: null, pointer: null };
const size = { width: 390, height: 460 };
const last = lastCandle(defaultModel().slots)!;
const now = last.t + 60_000;
const label = formatCountdown(5 * 60_000 - 60_000);

function defaultModel(state: ChartState = base) {
  return computeChartModel(state, defaultViewport(snap.candles.length), size);
}

function countdownBox(state: ChartState) {
  const model = defaultModel(state);
  const list = layoutChart(model, state, DEFAULT_CHART_THEME);
  const text = list.find((p): p is TextPrim => p.kind === "text" && p.text === label);
  if (!text) return { model, list, box: null };
  const box = list.find((p): p is RectPrim => p.kind === "rect" && p.layer === "axes" && p.h === 14 && Math.abs(p.y + 7 - text.y) < 0.5)!;
  return { model, list, box };
}

describe("candle countdown", () => {
  test("sits under the last-price tag when nothing else is there", () => {
    const { model, box } = countdownBox({ ...base, now });
    expect(box).not.toBeNull();
    expect(box!.y).toBeGreaterThan(priceY(model.price!, last.c));
  });

  test("moves above the tag when an alert's tag is just below it", () => {
    const m = defaultModel();
    const alertPrice = yPrice(m.price!, priceY(m.price!, last.c) + 20);
    const state: ChartState = { ...base, now, alerts: { alerts: [{ id: "a", price: alertPrice, dir: "below", label: "below" }], last: last.c } };
    const { model, list, box } = countdownBox(state);
    expect(box).not.toBeNull();
    expect(box!.y).toBeLessThan(priceY(model.price!, last.c));
    const others = list.filter((p): p is RectPrim => p.kind === "rect" && p !== box && p.x + p.w > model.geometry.priceAxis.x && p.layer !== "background");
    for (const r of others) expect(r.y < box!.y + box!.h && box!.y < r.y + r.h).toBe(false);
  });
});
