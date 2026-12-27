// The renderer-agnostic display list. layout functions produce it; each
// platform only executes it (chart-web: Canvas 2D; React Native later: Skia).
// Coordinates are CSS pixels from the top-left of the drawing surface; the
// renderer applies devicePixelRatio. Colors are whatever string the theme
// gave (any CSS color the platform's renderer accepts). Nothing here may
// reference a DOM or canvas API.

export type Layer = "background" | "grid" | "gaps" | "profile" | "volume" | "candles" | "overlay" | "axes" | "crosshair" | "controls";

/**
 * Paint order, back to front. Primitives within a layer keep list order.
 * `controls` is the hover buttons that ride the crosshair (the "+" place button, the alert bell):
 * above the crosshair lines, which used to cross them because layout emits the lines last
 * (owner, 2026-11-01: the crosshair passes behind the "+" and the bell).
 */
export const LAYER_ORDER: readonly Layer[] = ["background", "grid", "gaps", "profile", "volume", "candles", "overlay", "axes", "crosshair", "controls"];

interface Base {
  layer: Layer;
}

export interface RectPrim extends Base {
  kind: "rect";
  x: number;
  y: number;
  w: number;
  h: number;
  fill?: string;
  stroke?: string;
  lineWidth?: number;
  /** Dash pattern in px, e.g. [3, 2] (the forming candle). */
  dash?: number[];
  /** Corner radius in px. */
  radius?: number;
}

export interface LinePrim extends Base {
  /** Clip to this rect (a line that may cross into another pane). */
  clip?: Rect;
  kind: "line";
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  stroke: string;
  lineWidth: number;
  dash?: number[];
}

export interface TextPrim extends Base {
  kind: "text";
  x: number;
  y: number;
  text: string;
  fill: string;
  fontSize: number;
  fontFamily: string;
  fontWeight: number;
  align: "left" | "center" | "right";
  baseline: "top" | "middle" | "bottom";
}

/** Polyline or polygon: points as [x0, y0, x1, y1, …]. */
export interface PathPrim extends Base {
  kind: "path";
  points: number[];
  closed: boolean;
  /** Clip to this rect (indicator lines, which may leave their pane on a manual price range). */
  clip?: Rect;
  fill?: string;
  /**
   * A vertical linear gradient in place of `fill` (the area chart's soft
   * fill): `from` at y0, `to` at y1, clamped beyond. Both renderers support
   * it natively (Canvas createLinearGradient, Skia MakeLinearGradient), so
   * the phone and the web fade the same way.
   */
  gradient?: { y0: number; y1: number; from: string; to: string };
  stroke?: string;
  lineWidth?: number;
}

export type Primitive = RectPrim | LinePrim | TextPrim | PathPrim;
export type DisplayList = Primitive[];

/** Stable sort into paint order (layout already emits in order; renderers call this defensively). */
export function sortByLayer(list: DisplayList): DisplayList {
  const rank = new Map(LAYER_ORDER.map((l, i) => [l, i]));
  return list
    .map((p, i) => ({ p, i }))
    .sort((a, b) => rank.get(a.p.layer)! - rank.get(b.p.layer)! || a.i - b.i)
    .map((x) => x.p);
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * Diagonal hatch lines (45°, rising left to right) clipped to `r`, as plain
 * line primitives, so no renderer needs clip or pattern support.
 */
export function hatch(r: Rect, spacing: number, stroke: string, lineWidth: number, layer: Layer): LinePrim[] {
  const out: LinePrim[] = [];
  if (r.w <= 0 || r.h <= 0 || spacing <= 0) return out;
  const x0 = r.x;
  const x1 = r.x + r.w;
  const bottom = r.y + r.h;
  // Each line is the set of points (c + s, bottom - s), s in [0, h]. c sits on
  // a global grid of `spacing` so the pattern does not crawl while panning.
  for (let c = Math.ceil((x0 - r.h) / spacing) * spacing; c < x1; c += spacing) {
    const sMin = Math.max(0, x0 - c);
    const sMax = Math.min(r.h, x1 - c);
    if (sMax <= sMin) continue;
    out.push({ kind: "line", x1: c + sMin, y1: bottom - sMin, x2: c + sMax, y2: bottom - sMax, stroke, lineWidth, layer });
  }
  return out;
}

/** Theme tokens the layouts need. Passed in by the app: chart-core hardcodes no colors. */
export interface ChartTheme {
  grid: string;
  axisText: string;
  text: string;
  textDim: string;
  up: string;
  down: string;
  upVolume: string;
  downVolume: string;
  gapHatch: string;
  crosshair: string;
  crosshairLabelBg: string;
  crosshairLabelText: string;
  /** Text on the last-price tag (sits on up/down color). */
  onTag: string;
  profileBar: string;
  profileValueArea: string;
  profilePoc: string;
  /** The profile drawn inside the price pane, behind the candles (a phone): thin bars, one quiet tone, the POC lightly accented. */
  /** Oscillator panes: RSI's shaded 30–70 zone and its 50 line; MACD's histogram in four shades
   * (above/below zero × growing/shrinking, as TradingView and so Robinhood Legend draw it); the
   * translucent backing behind a pane's legend so lines never run through its text. */
  oscZone: string;
  oscMid: string;
  histUp: string;
  histUpFade: string;
  histDown: string;
  histDownFade: string;
  /** The 4-color MACD histogram's fading bars: the up / down hue at 38 % (its building bars are `up` / `down`). */
  histUpSoft: string;
  histDownSoft: string;
  /** The signal-area MACD's signal bars: the down hue at 85 %. */
  signalArea: string;
  /** Dotted reference levels in an oscillator pane (MACD-V +/-150) and their labels: the warning hue. */
  oscLevel: string;
  oscLevelText: string;
  paneLegendBg: string;
  profileOverlayBar: string;
  profileOverlayPoc: string;
  /**
   * Categorical slots for indicator lines, in this FIXED order (never cycled).
   * Validated all-pairs on the dark surface; see indicators.ts.
   */
  series1: string;
  series2: string;
  series3: string;
  /** Indicator pane guides (RSI 30/70, MACD zero). */
  guide: string;
  /** A drawing (trend line, ray, level, range), unselected and selected. */
  drawing: string;
  drawingSelected: string;
  /** Fill of a range (rectangle) drawing. */
  drawingFill: string;
  /** Inside of a drawing handle (its ring is drawingSelected). */
  handleFill: string;
  /** Simulated order lines and their pills; text on a pill. */
  orderBuy: string;
  orderSell: string;
  onOrder: string;
  /** The position line (average price). */
  position: string;
  /**
   * Price alerts (alerts.ts): the dashed line and the price tag on the axis in the accent (an
   * alert is a thing you set to draw your eye later), the tag's text on it; the line's label
   * on a raised neutral tag; muted (snoozed, cooling) at half strength.
   */
  alert: string;
  alertMuted: string;
  onAlert: string;
  alertLabelBg: string;
  alertLabelText: string;
  /** An event marker the person clicked in the page's notification history. */
  markerSelected: string;
  /** A trading halt's shading, and its label and badge. */
  halt: string;
  haltText: string;
  /** LULD band lines and their tags' text. */
  luld: string;
  luldText: string;
  /** Key level lines (premarket, open, previous close), and the stronger high/low of day. */
  level: string;
  levelStrong: string;
  /**
   * The key levels' tags (and, fainter, their lines), one hue per family so several on one chart
   * tell themselves apart (owner, 2026-12-27): premarket high / low, the regular open, and the
   * previous day's high / close. The day's high / low are the plain text colour, the strongest;
   * LULD keeps its amber and round numbers stay neutral. #rrggbb.
   */
  levelPre: string;
  levelOpen: string;
  levelPrev: string;
  /**
   * The opening-range box: a dimmed neutral wash, never the accent and never
   * a stroke (no borders), quiet enough that the candles it frames stay the
   * brightest thing in it.
   */
  openingRange: string;
  /**
   * A volume shelf (levels.ts layoutVolumeShelves): a faint structural wash like the opening
   * range, never the accent, never a stroke; its "Volume shelf" label is textDim.
   */
  volumeShelf: string;
  /**
   * A volume wall (levelOdds.ts layoutVolumeWalls): today's heaviest-traded price bands, a
   * structural wash a step stronger than a shelf (the research found price rarely breaks them),
   * never the accent, never a stroke.
   */
  volumeWall: string;
  /**
   * Faint backgrounds behind the candles, one colour per session, so the
   * session a candle belongs to is visible in the chart itself.
   */
  shadePre: string;
  shadeRegular: string;
  shadeAfter: string;
  shadeOvernight: string;
  fontSans: string;
  fontMono: string;
}
