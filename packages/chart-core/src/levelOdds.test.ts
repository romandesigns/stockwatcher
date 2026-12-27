import { describe, expect, test } from "bun:test";
import { computeChartModel, type ChartState } from "./layout.ts";
import { levelTagAt, levelTags, layoutContext, type KeyLevel } from "./levels.ts";
import { LEVEL_TAG_ALPHA, oddsCard, scaleAlpha, sideOf } from "./levelOdds.ts";
import { buildSlots, defaultViewport } from "./scale.ts";
import { DEFAULT_CHART_THEME, withAlpha } from "./theme.ts";
import { fixtureSnapshot } from "./testFixture.ts";
import type { LevelOddsTable, LuldPoint, VolumeWall } from "./types.ts";

// The server's table (crates/server/src/level_odds.rs), as a frame carries it.
const ODDS: LevelOddsTable = {
  days: 118,
  from: "2025-10-01",
  to: "2026-03-20",
  levels: {
    luldUp: { grade: "strong", glyph: "bounce", fromBelow: { outcome: "reject", rate: 70.8, random: 39.1, sameKind: 42.1, tests: 3482 }, fromAbove: null },
    luldDown: { grade: "strong", glyph: "bounce", fromBelow: null, fromAbove: { outcome: "reject", rate: 69.7, random: 39.8, sameKind: 43.1, tests: 3117 } },
    hvn: { grade: "strong", glyph: "wall", fromBelow: { outcome: "breakHold", rate: 3.8, random: 32.5, sameKind: 12.8, tests: 125234 }, fromAbove: { outcome: "breakHold", rate: 4.7, random: 31.9, sameKind: 12.9, tests: 101634 } },
    poc: { grade: "strong", glyph: "wall", fromBelow: { outcome: "breakHold", rate: 15.4, random: 32.1, sameKind: 20.8, tests: 190631 }, fromAbove: { outcome: "breakHold", rate: 16.6, random: 31.6, sameKind: 20.2, tests: 171069 } },
    prevClose: { grade: "weak", glyph: null, fromBelow: { outcome: "reject", rate: 33.7, random: 44.3, sameKind: 38.6, tests: 55211 }, fromAbove: { outcome: "reject", rate: 34.9, random: 45.2, sameKind: 42.1, tests: 57963 } },
    open: { grade: "weak", glyph: null, fromBelow: null, fromAbove: null },
  },
};

describe("level odds on the chart", () => {
  const snap = fixtureSnapshot("1m", 40);
  const state: ChartState = { timeframe: "1m", candles: snap.candles, gaps: snap.gaps, profile: snap.profile, inspectT: null, pointer: null };
  const model = computeChartModel(state, defaultViewport(8), { width: 520, height: 320 });
  const t = (i: number) => model.slots[i]!.t;
  const { lo, hi } = model.price!;
  const mid = (lo + hi) / 2;
  const span = hi - lo;
  const levels: KeyLevel[] = [
    { id: "prevClose", label: "PDC", price: lo + span * 0.2, layer: "prevClose" },
    { id: "hod", label: "HOD", price: lo + span * 0.9, layer: "dayRange" },
  ];
  const luld: LuldPoint[] = [{ t: t(5), ref: mid, up: lo + span * 0.75, down: lo + span * 0.1 }];
  const walls: VolumeWall[] = [
    { kind: "hvn", lo: lo + span * 0.4, hi: lo + span * 0.5 },
    { kind: "poc", lo: lo + span * 0.44, hi: lo + span * 0.46 },
  ];
  const ctx = { levels, luld, walls, halts: [], fills: [], now: null };

  test("tags: one hue per family, see-through so the forming candles show (owner, 2026-12-27)", () => {
    const list = layoutContext(model, { ...ctx, odds: ODDS }, DEFAULT_CHART_THEME);
    const hue = (tag: string) => list.find((p) => p.kind === "text" && p.text.includes(tag)) as { fill?: string } | undefined;
    expect(hue("HOD")?.fill).toBe(DEFAULT_CHART_THEME.text);
    expect(hue("PDC")?.fill).toBe(scaleAlpha(DEFAULT_CHART_THEME.levelPrev, 0.7));
    const solid = list.filter((p) => p.kind === "rect" && p.layer === "axes" && p.fill === DEFAULT_CHART_THEME.crosshairLabelBg);
    expect(solid).toEqual([]);
    expect(list.some((p) => p.kind === "rect" && p.layer === "axes" && p.fill === withAlpha(DEFAULT_CHART_THEME.crosshairLabelBg, LEVEL_TAG_ALPHA))).toBe(true);
  });

  test("without odds every line draws exactly as before", () => {
    const plain = layoutContext(model, { ...ctx, walls: [] }, DEFAULT_CHART_THEME);
    const withNull = layoutContext(model, { ...ctx, walls: [], odds: null }, DEFAULT_CHART_THEME);
    expect(withNull).toEqual(plain);
    expect(levelTags(model, { ...ctx, odds: null })).toEqual([]);
  });

  test("weak lines fainter, the LULD pair heavier with the bounce glyph, walls with their tags", () => {
    const plain = layoutContext(model, { ...ctx, walls: [] }, DEFAULT_CHART_THEME);
    const list = layoutContext(model, { ...ctx, odds: ODDS }, DEFAULT_CHART_THEME);
    const lineAt = (l: typeof list, stroke: string) => l.filter((p) => p.kind === "line" && p.stroke === stroke);
    // The previous close is weak: its line moves to a fainter stroke; the high of day (never
    // measured) keeps its own.
    const prev = withAlpha(DEFAULT_CHART_THEME.levelPrev, 0.45);
    expect(lineAt(plain, prev).length).toBe(1);
    expect(lineAt(list, prev).length).toBe(0);
    expect(lineAt(list, scaleAlpha(prev, 0.5)).length).toBe(1);
    expect(lineAt(list, DEFAULT_CHART_THEME.levelStrong).length).toBe(1);
    // LULD: the band in force is heavier, and each tag carries a glyph (paths on the axes layer).
    expect(list.some((p) => p.kind === "line" && p.stroke === DEFAULT_CHART_THEME.luld && p.lineWidth === 2)).toBe(true);
    expect(list.filter((p) => p.kind === "path" && p.layer === "axes").length).toBeGreaterThanOrEqual(4);
    // Walls: two washes under the candles and a tag each.
    expect(list.filter((p) => p.kind === "rect" && p.fill === DEFAULT_CHART_THEME.volumeWall).length).toBe(2);
    expect(list.filter((p) => p.kind === "text" && (p.text === "HVN" || p.text === "POC")).length).toBe(2);
  });

  test("every measured tag is a target, on the side price is on", () => {
    const tags = levelTags(model, { ...ctx, odds: ODDS });
    const ids = tags.map((x) => x.id).sort();
    expect(ids).toEqual(["hvn", "luldDown", "luldUp", "poc", "prevClose"]);
    for (const tag of tags) {
      const hit = levelTagAt(model, { ...ctx, odds: ODDS }, tag.x + tag.w / 2, tag.y + tag.h / 2);
      expect(hit?.id).toBe(tag.id);
    }
    // Tags do not overlap.
    for (const a of tags) for (const b of tags) if (a !== b) expect(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y).toBe(true);
    expect(levelTagAt(model, { ...ctx, odds: ODDS }, model.geometry.plot.x + 5, model.geometry.plot.y + 5)).toBeNull();
  });

  test("the card: two bars, the figures in one sentence, and the caveat", () => {
    const card = oddsCard(ODDS, { id: "luldUp", lo: 3.3, hi: 3.3, side: "fromBelow" })!;
    expect(card.title).toBe("LULD▲ · LULD upper band");
    expect(oddsCard(ODDS, { id: "prevClose", lo: 3, hi: 3, side: "fromAbove" })!.title).toBe("PDC · Previous day close");
    expect(card.bars).toEqual([
      { label: "Turned back", pct: 70.8 },
      { label: "Random line", pct: 39.1 },
    ]);
    expect(card.line).toBe("Turned back 71% of the time · random line 39% · same-kind random 42% · 3,482 tests on 118 sealed days");
    expect(card.note).toContain("not a forecast");
    expect(card.glyph).not.toBeNull();
    const wall = oddsCard(ODDS, { id: "hvn", lo: 3.1, hi: 3.2, side: "fromAbove" })!;
    expect(wall.bars[0]).toEqual({ label: "Broke and held", pct: 4.7 });
    // Measured and found no edge: no figures, said plainly. Never measured: no card.
    const open = oddsCard(ODDS, { id: "open", lo: 3, hi: 3, side: "fromAbove" })!;
    expect(open.bars).toEqual([]);
    expect(open.line).toBe("From this side it behaved like a random line.");
    expect(oddsCard(ODDS, { id: "orHigh", lo: 3, hi: 3, side: "fromAbove" })).toBeNull();
    expect(oddsCard(null, { id: "luldUp", lo: 3, hi: 3, side: "fromBelow" })).toBeNull();
  });

  test("side and alpha helpers", () => {
    expect(sideOf(3, 3, 2.9)).toBe("fromBelow");
    expect(sideOf(3, 3, 3.1)).toBe("fromAbove");
    expect(sideOf(3, 3.2, 3.15)).toBe("fromAbove");
    expect(scaleAlpha("rgba(152, 162, 174, 0.45)", 0.5)).toBe("rgba(152, 162, 174, 0.225)");
    expect(scaleAlpha("#e0a63a", 0.4)).toBe("rgba(224, 166, 58, 0.4)");
    expect(buildSlots([], []).length).toBe(0);
  });
});
