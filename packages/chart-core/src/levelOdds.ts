import type { ChartTheme, DisplayList } from "./displayList.ts";
import { formatPrice } from "./format.ts";
import type { IconDef } from "./icons.ts";
import { ICON_SECONDARY_OPACITY } from "./icons.ts";
import { lastCandle, type ChartModel } from "./layout.ts";
import { fullLevelLabel, LEVEL_LABELS } from "./levelLabels.ts";
import { priceY } from "./scale.ts";
import type { LevelOdds, LevelOddsTable, LuldPoint, OddsLevelId, OddsStat, VolumeWall } from "./types.ts";

// Measured odds at key levels (owner, 2026-12-16: put the key-levels research's proven levels on
// the chart with their odds). Everything here only DRAWS what the server sends in `chart.levels`
// (`levels.odds.v1`, crates/server/src/level_odds.rs): today's volume walls and a fixed table of
// the research's holdout figures per line. Nothing is computed or estimated on the client.
//
// Visual, not numeric (owner rule): a strong level is drawn heavier with a small two-tone glyph
// (a wall the price rarely breaks, a bounce for a band that turns price back); a weak one (no
// better, or worse, than a random line) is drawn fainter. The figures are one tap (phone) or
// hover (web) away, on a card that says they are historical odds, not a forecast.

/** A line the chart can show odds for, as its tag was placed (hit-testing and the card). */
export interface LevelTag {
  id: OddsLevelId;
  /** The tag's rectangle in chart px. */
  x: number;
  y: number;
  w: number;
  h: number;
  /** The line's price, or the wall's edges. */
  lo: number;
  hi: number;
  /** The side price is on now, so the card shows the matching figures. */
  side: OddsSide;
}

export type OddsSide = "fromBelow" | "fromAbove";

/** Multiplies a colour's alpha by k (hex → rgba; rgb()/rgba() keep their channels). */
export function scaleAlpha(color: string, k: number): string {
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(color);
  if (hex) {
    const h = hex[1]!.length === 3 ? [...hex[1]!].map((c) => c + c).join("") : hex[1]!;
    const n = Number.parseInt(h, 16);
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${round3(k)})`;
  }
  const m = /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*(?:,\s*([\d.]+)\s*)?\)$/i.exec(color);
  if (!m) return color;
  const a = m[4] === undefined ? 1 : Number(m[4]);
  return `rgba(${m[1]}, ${m[2]}, ${m[3]}, ${round3(a * k)})`;
}

const round3 = (v: number) => Math.round(v * 1000) / 1000;

/** How much fainter a weak level's line and label are drawn. */
export const WEAK_LEVEL_ALPHA = 0.5;

export function oddsOf(table: LevelOddsTable | null | undefined, id: OddsLevelId): LevelOdds | null {
  return table?.levels[id] ?? null;
}

/** The side of a line or zone the price is on: under it, price would come to it from below. */
export function sideOf(lo: number, hi: number, last: number | null): OddsSide {
  if (last === null) return "fromBelow";
  if (last < lo) return "fromBelow";
  if (last > hi) return "fromAbove";
  return last >= (lo + hi) / 2 ? "fromAbove" : "fromBelow";
}

// ---------------------------------------------------------------------------------------------
// Glyphs: one geometry (a 10 × 10 box), drawn on the canvas and as an icon on the card.

type Poly = { points: number[]; role: "primary" | "secondary"; fill?: boolean };

/**
 * "bounce": the band (secondary) and price rising to it and turning back (primary); `down`
 * mirrors it for a floor. "wall": a brick wall, the wash (secondary) and its courses (primary).
 */
function glyphPolys(kind: "bounce" | "wall", down: boolean): Poly[] {
  if (kind === "wall") {
    return [
      { points: [0, 1, 10, 1, 10, 9, 0, 9], role: "secondary", fill: true },
      { points: [0, 1, 10, 1], role: "primary" },
      { points: [0, 5, 10, 5], role: "primary" },
      { points: [0, 9, 10, 9], role: "primary" },
      { points: [5, 1, 5, 5], role: "primary" },
      { points: [2.5, 5, 2.5, 9], role: "primary" },
      { points: [7.5, 5, 7.5, 9], role: "primary" },
    ];
  }
  const polys: Poly[] = [
    { points: [0, 1, 10, 1], role: "secondary" },
    { points: [0.5, 9.5, 5, 2.5, 9.5, 9.5], role: "primary" },
  ];
  return down ? polys.map((p) => ({ ...p, points: p.points.map((v, i) => (i % 2 ? 10 - v : v)) })) : polys;
}

/** The glyph as a duotone icon (chart-web / chart-native `Icon`), for the card. */
export function levelGlyphIcon(kind: "bounce" | "wall", down = false): IconDef {
  const paths = glyphPolys(kind, down).map((p) => {
    const pts: string[] = [];
    for (let i = 0; i < p.points.length; i += 2) pts.push(`${i ? "L" : "M"}${p.points[i]! + 3} ${p.points[i + 1]! + 3}`);
    return { d: pts.join("") + (p.fill ? "z" : ""), role: p.role, paint: p.fill ? ("fill" as const) : ("stroke" as const) };
  });
  return { w: 16, h: 16, strokeWidth: 1.5, paths };
}

const GLYPH = 10;

function glyphPrims(kind: "bounce" | "wall", down: boolean, x: number, y: number, color: string): DisplayList {
  const out: DisplayList = [];
  const k = GLYPH / 10;
  for (const p of glyphPolys(kind, down)) {
    const pts = p.points.map((v, i) => (i % 2 ? y - GLYPH / 2 + v * k : x + v * k));
    const c = p.role === "secondary" ? scaleAlpha(color, ICON_SECONDARY_OPACITY) : color;
    out.push(p.fill ? { kind: "path", points: pts, closed: true, fill: c, layer: "axes" } : { kind: "path", points: pts, closed: false, stroke: c, lineWidth: 1.25, layer: "axes" });
  }
  return out;
}

/** The px a glyph adds to a tag (glyph + gap). */
export const GLYPH_TAG_PX = GLYPH + 4;

/** Draws a glyph with its left edge at x, centred on y. */
export function layoutGlyph(kind: "bounce" | "wall", down: boolean, x: number, y: number, color: string): DisplayList {
  return glyphPrims(kind, down, x, y, color);
}

// ---------------------------------------------------------------------------------------------
// Volume walls.

/** A wall's tag text: "POC" for the point of control, "HVN" for a high-volume node. */
const wallLabel = (w: VolumeWall) => LEVEL_LABELS[w.kind].tag;

// ---------------------------------------------------------------------------------------------
// Tag collisions. Every tag on the chart's right side (key levels, the off-screen rows, LULD,
// walls) is placed against one list of rectangles already taken, in priority order, and a tag
// that would touch one steps left past it. The host's controls over the plot (the back-to-latest
// button, ChartOptions.bottomRightInset) are in the list first, so no tag sits under one.

export interface TagRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Px kept clear between two tags side by side, and between rows. */
const TAG_GAP_X = 4;
const TAG_GAP_Y = 2;

/**
 * The x a tag of width w at rows [y, y+h] can take: `x` if it touches nothing in `taken`, else
 * stepped left past whatever it touches until it is clear (a few passes: stepping past one tag
 * can land on another).
 */
export function stepLeft(x: number, y: number, w: number, h: number, taken: readonly TagRect[]): number {
  for (let moved = true, n = 0; moved && n < 12; n++) {
    moved = false;
    for (const p of taken) {
      if (y < p.y + p.h + TAG_GAP_Y && y + h > p.y - TAG_GAP_Y && x < p.x + p.w + TAG_GAP_X && x + w > p.x - TAG_GAP_X) {
        x = p.x - TAG_GAP_X - w;
        moved = true;
      }
    }
  }
  return x;
}

/** The plot's corners the host covers with controls, as rectangles tags must stay out of. */
export function reservedRects(model: ChartModel): TagRect[] {
  const plot = model.geometry.plot;
  const inset = model.options.bottomRightInset;
  return inset > 0 ? [{ x: plot.x + plot.w - inset, y: plot.y + plot.h - inset, w: inset, h: inset }] : [];
}

const tagWidth = (text: string, fs: number, glyph: boolean) => Math.ceil(text.length * fs * 0.62) + 10 + (glyph ? GLYPH_TAG_PX : 0);

/**
 * Volume walls' tags: right-aligned at each wall's middle, stepping left past `taken` (the host's
 * controls, the LULD and key levels' tags, placed first) and each other. Walls off the visible
 * range, or with no room left, get none.
 */
export function wallTags(model: ChartModel, walls: readonly VolumeWall[], taken: readonly TagRect[]): (LevelTag & { text: string; wall: VolumeWall })[] {
  const price = model.price;
  if (!price) return [];
  const plot = model.geometry.plot;
  const fs = model.options.fontSize;
  const last = lastCandle(model.slots)?.c ?? null;
  const placed = [...taken];
  const out: (LevelTag & { text: string; wall: VolumeWall })[] = [];
  // The point of control last, so its tag sits nearest the price axis when it shares a row.
  for (const w of [...walls].sort((a, b) => (a.kind === b.kind ? b.hi - a.hi : a.kind === "poc" ? 1 : -1))) {
    const yTop = priceY(price, w.hi);
    const yBottom = priceY(price, w.lo);
    if (yBottom < plot.y || yTop > plot.y + plot.h) continue;
    const y = Math.min(plot.y + plot.h - 9, Math.max(plot.y + 9, (Math.max(plot.y, yTop) + Math.min(plot.y + plot.h, yBottom)) / 2));
    const text = wallLabel(w);
    const tw = tagWidth(text, fs, true);
    const x = stepLeft(plot.x + plot.w - tw - 4, y - 8, tw, 16, placed);
    if (x < plot.x + plot.w * 0.3) continue;
    const tag = { id: w.kind, x, y: y - 8, w: tw, h: 16, lo: w.lo, hi: w.hi, side: sideOf(w.lo, w.hi, last), text, wall: w } as const;
    placed.push(tag);
    out.push(tag);
  }
  return out;
}

/**
 * Today's volume walls: full-width washes under the candles (layer "background", the opening
 * range's and shelves' language, no stroke), the point of control over its node, each with a
 * right-edge tag carrying the wall glyph. Drawn only when the server sent walls.
 */
export function layoutVolumeWalls(model: ChartModel, walls: readonly VolumeWall[], tags: readonly (LevelTag & { text: string })[], theme: ChartTheme): DisplayList {
  const out: DisplayList = [];
  const price = model.price;
  if (!price || !walls.length) return out;
  const plot = model.geometry.plot;
  const fs = model.options.fontSize;
  for (const w of walls) {
    if (!(w.hi >= w.lo) || !Number.isFinite(w.lo) || !Number.isFinite(w.hi)) continue;
    const yTop = Math.max(plot.y, priceY(price, w.hi));
    const yBottom = Math.min(plot.y + plot.h, priceY(price, w.lo));
    if (yBottom < plot.y || yTop > plot.y + plot.h) continue;
    out.push({ kind: "rect", x: plot.x, y: yTop, w: plot.w, h: Math.max(2, yBottom - yTop), fill: theme.volumeWall, layer: "background" });
  }
  for (const t of tags) {
    out.push({ kind: "rect", x: t.x, y: t.y, w: t.w, h: t.h, radius: 3, fill: scaleAlpha(theme.crosshairLabelBg, LEVEL_TAG_ALPHA), layer: "axes" });
    out.push(...layoutGlyph("wall", false, t.x + 5, t.y + t.h / 2, theme.text));
    out.push({ kind: "text", x: t.x + 5 + GLYPH_TAG_PX, y: t.y + t.h / 2, text: t.text, fill: theme.textDim, fontSize: fs, fontFamily: theme.fontSans, fontWeight: 500, align: "left", baseline: "middle", layer: "axes" });
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// LULD tags (levels.ts layoutLuld draws them; placed here so hit-testing uses the same rects).

/**
 * How solid a level tag's background is. The tags sit at the right edge, on top of the candles
 * that are forming (owner, 2026-12-27: "I don't want them to clutter my vision of the forming
 * candles"), so the candles show through; the text alone carries the label.
 */
export const LEVEL_TAG_ALPHA = 0.35;

export interface LuldTag extends LevelTag {
  text: string;
  arrow: "▲" | "▼";
}

/**
 * The current LULD pair's tags at the right edge, pinned to the nearest edge when off-screen.
 * Placed first of all the tags (only the host's controls before them): they step left past those.
 */
export function luldTags(model: ChartModel, luld: readonly LuldPoint[], glyph: boolean, avoid: readonly TagRect[] = []): LuldTag[] {
  const price = model.price;
  const cur = luld[luld.length - 1];
  if (!price || !cur || cur.up === null || cur.down === null) return [];
  const plot = model.geometry.plot;
  const right = plot.x + plot.w;
  const fs = model.options.fontSize;
  const out: LuldTag[] = [];
  const taken: TagRect[] = [...reservedRects(model), ...avoid];
  for (const [v, arrow, id] of [[cur.up, "▲", "luldUp"], [cur.down, "▼", "luldDown"]] as const) {
    const raw = priceY(price, v);
    // A band outside the visible range (±10% usually is, zoomed in) is pinned to the
    // nearest edge with an arrow, so the limit is always readable.
    const off = raw < plot.y + 8 ? "↑ " : raw > plot.y + plot.h - 8 ? "↓ " : "";
    const y = Math.min(plot.y + plot.h - 10, Math.max(plot.y + 10 + model.options.topRightInset, raw));
    const text = `${off}${LEVEL_LABELS[id].tag} ${formatPrice(v)}`;
    const w = Math.ceil(text.length * fs * 0.62) + 10 + (glyph ? GLYPH_TAG_PX : 0);
    const x = stepLeft(right - w - 4, y - 8, w, 16, taken);
    const tag: LuldTag = { id, x, y: y - 8, w, h: 16, lo: v, hi: v, side: id === "luldUp" ? "fromBelow" : "fromAbove", text, arrow };
    taken.push(tag);
    out.push(tag);
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// The card: what a tap or hover on a tag shows, the same on both platforms.

/** The card's title: the tag as printed on the chart and what it stands for ("PDC · Previous day close"). */
const titleOf = (id: OddsLevelId) => fullLevelLabel(id);

export interface OddsCard {
  title: string;
  /** The tag's price text ("3.45", or "3.40–3.52" for a wall). */
  price: string;
  grade: "strong" | "weak";
  glyph: IconDef | null;
  /** The two bars, when the research measured this side: this level and a random line. */
  bars: { label: string; pct: number }[];
  /** One plain sentence with the exact figures (or why there are none). */
  line: string;
  /** The honest caveat, always. */
  note: string;
}

const pct = (v: number) => `${Math.round(v)}%`;
const count = (n: number) => n.toLocaleString("en-US");

function sentence(s: OddsStat, days: number): string {
  const what = s.outcome === "reject" ? "Turned back" : "Broke through and held";
  return `${what} ${pct(s.rate)} of the time · random line ${pct(s.random)} · same-kind random ${pct(s.sameKind)} · ${count(s.tests)} tests on ${days} sealed days`;
}

/** The card for a tag, or null when the server sent no odds for it. */
export function oddsCard(table: LevelOddsTable | null | undefined, tag: Pick<LevelTag, "id" | "lo" | "hi" | "side">): OddsCard | null {
  const odds = oddsOf(table, tag.id);
  if (!table || !odds) return null;
  const s = odds[tag.side];
  const price = tag.lo === tag.hi ? formatPrice(tag.lo) : `${formatPrice(tag.lo)}–${formatPrice(tag.hi)}`;
  const glyph = odds.glyph ? levelGlyphIcon(odds.glyph, tag.id === "luldDown") : null;
  const note = "Historical odds on past movers, not a forecast.";
  if (!s) {
    return { title: titleOf(tag.id), price, grade: odds.grade, glyph, bars: [], line: odds.grade === "weak" ? "From this side it behaved like a random line." : "Not measured from this side.", note };
  }
  const label = s.outcome === "reject" ? "Turned back" : "Broke and held";
  return {
    title: titleOf(tag.id),
    price,
    grade: odds.grade,
    glyph,
    bars: [
      { label, pct: s.rate },
      { label: "Random line", pct: s.random },
    ],
    line: sentence(s, table.days),
    note,
  };
}
