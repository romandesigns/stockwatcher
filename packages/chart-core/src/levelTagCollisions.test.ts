import { describe, expect, test } from "bun:test";
import { computeChartModel, type ChartOptions, type ChartState } from "./layout.ts";
import { LEVEL_LABELS } from "./levelLabels.ts";
import { layoutContext, type KeyLevel } from "./levels.ts";
import { defaultViewport } from "./scale.ts";
import { DEFAULT_CHART_THEME } from "./theme.ts";
import { fixtureSnapshot } from "./testFixture.ts";
import type { DisplayList, RectPrim } from "./displayList.ts";
import type { LuldPoint, VolumeWall } from "./types.ts";

// Tags on the chart's right edge never overlap each other or the host's controls (owner's phone,
// BZAI 5m, 2026-12-17: a pinned LULD tag covered the HOD tag beside it, and the PM L tag sat under
// the back-to-latest button).

const snap = fixtureSnapshot("5m", 60);
const state: ChartState = { timeframe: "5m", candles: snap.candles, gaps: snap.gaps, profile: snap.profile, inspectT: null, pointer: null };

/** The tag backgrounds a layout drew on the axes layer. */
const tagRects = (list: DisplayList) => list.filter((p): p is RectPrim => p.kind === "rect" && p.layer === "axes");
const overlap = (a: { x: number; y: number; w: number; h: number }, b: typeof a) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function scene(width: number, height: number, options: Partial<ChartOptions>) {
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
  return { model, list: layoutContext(model, { levels, luld, walls, halts: [], fills: [], now: null }, DEFAULT_CHART_THEME) };
}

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
