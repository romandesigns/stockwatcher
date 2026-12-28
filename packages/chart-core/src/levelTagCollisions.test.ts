import { describe, expect, test } from "bun:test";
import { computeChartModel, type ChartOptions, type ChartState } from "./layout.ts";
import { LEVEL_LABELS } from "./levelLabels.ts";
import { layoutContext, layoutHalts, type KeyLevel } from "./levels.ts";
import { defaultViewport } from "./scale.ts";
import { DEFAULT_CHART_THEME } from "./theme.ts";
import { fixtureSnapshot } from "./testFixture.ts";
import { besideOrders, layoutTrading, type PaperOrder, type TradingLayer } from "./trading.ts";
import type { DisplayList, RectPrim } from "./displayList.ts";
import type { Halt, LuldPoint, VolumeWall } from "./types.ts";

// Tags on the chart's right edge never overlap each other or the host's controls (owner's phone,
// BZAI 5m, 2026-12-17: a pinned LULD tag covered the HOD tag beside it, and the PM L tag sat under
// the back-to-latest button).

const snap = fixtureSnapshot("5m", 60);
const state: ChartState = { timeframe: "5m", candles: snap.candles, gaps: snap.gaps, profile: snap.profile, inspectT: null, pointer: null };

/** The tag backgrounds a layout drew on the axes layer. */
const tagRects = (list: DisplayList) => list.filter((p): p is RectPrim => p.kind === "rect" && p.layer === "axes");
const overlap = (a: { x: number; y: number; w: number; h: number }, b: typeof a) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function scene(width: number, height: number, options: Partial<ChartOptions>, halts: Halt[] = [], now: number | null = null) {
  const model = computeChartModel({ ...state, options }, defaultViewport(snap.candles.length), { width, height });
  const { lo, hi } = model.price!;
  const span = hi - lo;
  const t = model.slots[3]!.t;
  // The phone's case: the LULD upper band and the premarket high above the view (pinned to the
  // top edge), the day's high right at the top of the view, the premarket low below the view
  // (the bottom row, where the back-to-latest button is), the previous close near the bottom.
  const levels: KeyLevel[] = [
    { id: "pmHigh", label: LEVEL_LABELS.pmHigh.tag, price: hi + span * 0.3, layer: "premarket" },
    { id: "hod", label: LEVEL_LABELS.hod.tag, price: hi - span * 0.01, layer: "dayRange" },
    { id: "open", label: LEVEL_LABELS.open.tag, price: hi - span * 0.04, layer: "open" },
    { id: "lod", label: LEVEL_LABELS.lod.tag, price: lo + span * 0.03, layer: "dayRange" },
    { id: "prevClose", label: LEVEL_LABELS.prevClose.tag, price: lo + span * 0.06, layer: "prevClose" },
    { id: "pmLow", label: LEVEL_LABELS.pmLow.tag, price: lo - span * 0.3, layer: "premarket" },
  ];
  const luld: LuldPoint[] = [{ t, ref: (lo + hi) / 2, up: hi + span, down: lo + span * 0.02 }];
  const walls: VolumeWall[] = [
    { kind: "hvn", lo: lo + span * 0.4, hi: lo + span * 0.5 },
    { kind: "poc", lo: lo + span * 0.44, hi: lo + span * 0.46 },
  ];
  return { model, list: layoutContext(model, { levels, luld, walls, halts, fills: [], now }, DEFAULT_CHART_THEME) };
}

describe("level tags keep off the order pills", () => {
  for (const width of [320, 390, 768, 1280]) {
    test(`${width} px wide: a target at the day's high keeps its price readable`, () => {
      const { model } = scene(width, 460, { bottomRightInset: 50, topRightInset: 34 });
      const { lo, hi } = model.price!;
      const near = hi - (hi - lo) * 0.2;
      const order = (id: string, role: PaperOrder["role"], price: number): PaperOrder => ({ id, clientOrderId: "c", symbol: "X", side: "sell", orderType: role === "take_profit" ? "limit" : "stop", qty: 23, limitPrice: role === "take_profit" ? price : null, stopPrice: role === "stop_loss" ? price : null, status: "open", createdAt: 1, updatedAt: 1, filledQty: 0, avgFillPrice: null, rejectReason: null, role });
      const trading: TradingLayer = { orders: [order("tp", "take_profit", near), order("sl", "stop_loss", lo + (hi - lo) * 0.2)], position: null, last: null };
      const levels: KeyLevel[] = [{ id: "hod", label: LEVEL_LABELS.hod.tag, price: near, layer: "dayRange" }];
      const ctx = besideOrders(model, { levels, luld: [], halts: [], fills: [], now: null }, trading);
      const tags = tagRects(layoutContext(model, ctx, DEFAULT_CHART_THEME));
      const pills = layoutTrading(model, trading, DEFAULT_CHART_THEME).filter((p): p is RectPrim => p.kind === "rect" && p.h === 18);
      expect(tags.length).toBe(1);
      for (const t of tags) for (const p of pills) expect(overlap(t, p)).toBe(false);
    });
  }
});

describe("level tags never collide", () => {
  for (const [width, height, inset] of [
    [320, 420, 50],
    [390, 460, 50],
    [430, 520, 50],
    [768, 520, 44],
    [1280, 640, 44],
  ] as const) {
    test(`${width} px wide: no two tags overlap, none under the back-to-latest corner, none cut off`, () => {
      const { model, list } = scene(width, height, { bottomRightInset: inset, topRightInset: 34 });
      const plot = model.geometry.plot;
      const rects = tagRects(list);
      expect(rects.length).toBeGreaterThanOrEqual(6);
      for (const a of rects) for (const b of rects) if (a !== b) expect(overlap(a, b)).toBe(false);
      const corner = { x: plot.x + plot.w - inset, y: plot.y + plot.h - inset, w: inset, h: inset };
      for (const r of rects) {
        expect(overlap(r, corner)).toBe(false);
        expect(r.y).toBeGreaterThanOrEqual(plot.y);
        expect(r.y + r.h).toBeLessThanOrEqual(plot.y + plot.h);
        expect(r.x).toBeGreaterThanOrEqual(plot.x);
      }
      // The day's high keeps its tag (it stepped left of the pinned LULD tag, not under it).
      expect(list.some((p) => p.kind === "text" && p.text.startsWith("HOD "))).toBe(true);
      expect(list.some((p) => p.kind === "text" && p.text.startsWith("↓ PML "))).toBe(true);
    });
  }
});

// The badge of an ongoing halt sat on the open / high / low / close row (YSXT, 2026-12-17).
describe("the HALTED badge hides nothing", () => {
  const start = snap.candles.at(-2)!.t;
  const halt: Halt = { start, end: null, reason: "LUDP", code: "H", reopenEst: start + 300_000, extended: false };
  for (const [width, height, options] of [
    [240, 388, { legendTop: 26 }],
    [320, 420, { legendTop: 18 }],
    [390, 620, { legendTop: 18, bottomRightInset: 50 }],
    [768, 520, { legendTop: 38, topRightInset: 34 }],
    [1280, 640, { legendTop: 48 }],
  ] as const) {
    test(`${width} px wide: clear of the price readout, the halt's label and every level tag`, () => {
      const { model, list } = scene(width, height, options, [halt], start + 272_000);
      const plot = model.geometry.plot;
      const badge = list.find((p): p is RectPrim => p.kind === "rect" && p.layer === "crosshair" && p.radius === 11)!;
      expect(badge.y).toBeGreaterThanOrEqual(plot.y + options.legendTop);
      expect(badge.x).toBeGreaterThanOrEqual(plot.x);
      expect(badge.x + badge.w).toBeLessThanOrEqual(plot.x + plot.w);
      expect(badge.y + badge.h).toBeLessThanOrEqual(plot.y + plot.h);
      for (const r of tagRects(list)) expect(overlap(r, badge)).toBe(false);
      const label = list.find((p) => p.kind === "text" && p.text.startsWith("HALT LUDP"))!;
      expect(label.kind === "text" && label.y + model.options.fontSize <= badge.y).toBe(true);
      const text = list.find((p) => p.kind === "text" && p.text.startsWith("HALTED"))!;
      expect(text.kind === "text" && text.text).toContain("reopens ~");
    });
  }

  test("a legend that wraps pushes the badge below its last row", () => {
    const { model } = scene(390, 620, {});
    const at = (legendHeight: number) => layoutHalts({ ...model, legendHeight }, [halt], null, DEFAULT_CHART_THEME).find((p): p is RectPrim => p.kind === "rect" && p.radius === 11)!.y;
    expect(at(90)).toBeGreaterThanOrEqual(90);
    expect(at(0)).toBeLessThan(90);
  });
});
