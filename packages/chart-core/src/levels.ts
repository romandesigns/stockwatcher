import { layoutAutoZones, type AutoZone } from "./autoZones.ts";
import type { ChartTheme, DisplayList } from "./displayList.ts";
import { tToIndex } from "./drawings.ts";
import { formatPrice } from "./format.ts";
import type { IconDef, IconPath } from "./icons.ts";
import type { ChartModel } from "./layout.ts";
import { priceY, slotX, type Slot } from "./scale.ts";
import { withAlpha } from "./theme.ts";
import { lowerBound } from "./store.ts";
import { formatEtDateKey, formatEtTime, sessionBands, sessionOf, tradingDayOf, type EtDate } from "./time.ts";
import type { FillAudit, OrderRole, OrderSide } from "./trading.ts";
import type { ChartLevels, Halt, LevelOddsTable, LuldPoint, OddsLevelId, SessionRef, VolumeWall } from "./types.ts";
import { LEVEL_TAG_ALPHA, GLYPH_TAG_PX, WEAK_LEVEL_ALPHA, layoutGlyph, layoutVolumeWalls, luldTags, oddsOf, reservedRects, scaleAlpha, sideOf, stepLeft, wallTags, type LevelTag, type LuldTag, type TagRect } from "./levelOdds.ts";
import { LEVEL_LABELS } from "./levelLabels.ts";

// Context layers for small-cap day trading (owner, 2026-10-17): the levels
// traders watch (premarket high/low, high/low of day, the open, yesterday's
// close), LULD bands and trading halts, and your own simulated fills. Each
// one can be switched on and off (ChartLayers); the chart draws only what
// is on. Levels come from the candles the chart already has; halts and LULD
// bands come from the server (docs/architecture/halts-luld-fills.md); fills
// come from paper.state.

//
// The opening range (owner request 2026-10-18: "a dimmed rectangle enclosing
// the first candle stick of the opening session ... span through the trading
// session") is one of these layers rather than an indicator: like the other
// levels it is a session overlay read straight off the candles, a switch with
// no parameters, and it wants the same on/off persistence. The indicators list
// is for computed series with periods, colour slots and caps (MAX_OVERLAYS),
// none of which a box has.
//
// Volume shelves (owner, 2026-10-23: "so I can turn it on and off when desired") are a layer for
// the same reason: bands read off the server's Runners frame, a switch with no parameters. On by
// default, since the bands were always drawn before the switch existed. The switch covers the
// chart only (the bands, their "Volume shelf" label and the shelf caption above a chart); Runners
// rows and shelf notifications have their own switches.

export type LayerId = "profile" | "halts" | "luld" | "premarket" | "dayRange" | "open" | "openingRange" | "shelves" | "walls" | "autoZones" | "prevHigh" | "prevClose" | "round" | "lastPrice" | "fills";

export const LAYER_IDS: readonly LayerId[] = ["profile", "halts", "luld", "premarket", "dayRange", "open", "openingRange", "shelves", "walls", "autoZones", "prevHigh", "prevClose", "round", "lastPrice", "fills"];

/** The layers the "All levels" switch turns on: price levels and zones, not halts, the profile, the last price or your fills. */
export const LEVEL_LAYER_IDS: readonly LayerId[] = ["luld", "premarket", "dayRange", "open", "openingRange", "shelves", "walls", "autoZones", "prevHigh", "prevClose", "round"];

/**
 * The layers a chart can show. "profile" is the session profile drawn inside
 * the chart (a phone, the web's narrow layout); a chart that shows the
 * profile in a side panel instead (options.showProfile off) does not list it.
 */
export function layerIdsFor(inChartProfile: boolean): readonly LayerId[] {
  return inChartProfile ? LAYER_IDS : LAYER_IDS.filter((id) => id !== "profile");
}

export const LAYER_INFO: Readonly<Record<LayerId, { name: string; description: string }>> = {
  profile: { name: "Volume profile", description: "Shares traded at each price today" },
  halts: { name: "Halts", description: "Shaded while trading was halted, with its length" },
  luld: { name: "LULD▲ / LULD▼ · LULD bands", description: "Limit up / limit down price bands (modelled)" },
  premarket: { name: "PMH / PML · Premarket high / low", description: "Extremes of 04:00–09:30" },
  dayRange: { name: "HOD / LOD · High / low of day", description: "Regular-session extremes so far" },
  open: { name: "OPEN · Regular-session open", description: "First regular-session price" },
  openingRange: { name: "Opening range", description: "First candle's high–low, to the close" },
  shelves: { name: "SHELF · Volume shelves", description: "Price bands where heavy volume traded" },
  walls: { name: "HVN / POC · Volume walls", description: "High-volume nodes and the point of control, rarely broken" },
  autoZones: { name: "DZ / SZ · Demand / supply zones", description: "Auto, ·T once tested. Held ~6 in 10 retests, ~5 in 10 at random" },
  prevHigh: { name: "PDH · Previous day high", description: "The prior regular session's high" },
  prevClose: { name: "PDC · Previous day close", description: "The prior trading day's close" },
  round: { name: "RN · Round numbers", description: "The nearest whole and half dollars around the price" },
  lastPrice: { name: "Last price line", description: "A dotted line at the last price, across the chart" },
  fills: { name: "My fills", description: "Your simulated buys and sells" },
};

/** A layer's swatch: a duotone icon (icons.ts) in a 24 × 16 box. */
export type LayerSwatchShape = IconPath;

const swatch = (paths: readonly IconPath[]): IconDef => ({ w: 24, h: 16, strokeWidth: 1.5, paths });
/** Price, drawn soft behind a level so the swatch says what the line is measured against. */
const PRICE = (d: string): IconPath => ({ d, role: "secondary" });

/**
 * How each layer looks on the chart, drawn small: the row icon in the web's
 * Levels menu and the phone's Levels sheet, so the menu is also the key.
 * Shared here (like INDICATOR_GLYPHS) so both platforms show the same marks.
 * Duotone like every icon: the layer's own mark is primary (in its status
 * hue where the hue is the meaning), the price it relates to secondary.
 */
export const LAYER_SWATCHES: Readonly<Record<LayerId, IconDef>> = {
  profile: swatch([
    { d: "M13 3.5h9M15 12.5h7", role: "secondary" },
    { d: "M7 8h15", role: "primary" },
  ]),
  halts: swatch([
    { d: "M6 1h12a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V3a2 2 0 0 1 2-2z", paint: "fill", role: "secondary", hue: "warning" },
    { d: "M4 1h2v14H4z", paint: "fill", role: "primary", hue: "warning" },
  ]),
  luld: swatch([PRICE("M3 10.5 7 7.5l4 2 4-4 6 2"), { d: "M2 3h20M2 13h20", role: "primary", hue: "warning", dash: [3, 2] }]),
  premarket: swatch([PRICE("M2 13 6 10.5l3 1.5 4-3"), { d: "M2 6.5h20", role: "primary", dash: [2, 2.5] }]),
  dayRange: swatch([PRICE("M3 11.5 8 5.5l4 3 4-2.5 5 5"), { d: "M2 4h20M2 12.5h20", role: "primary", dash: [5, 2.5] }]),
  open: swatch([{ d: "M2 8h20", role: "primary", dash: [2, 2.5] }, PRICE("M8 8 12 4.5l3 2 6-4")]),
  // The first regular candle (primary) and the dimmed box it spans to the close (secondary).
  openingRange: swatch([
    { d: "M3 4h18a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H3z", paint: "fill", role: "secondary" },
    { d: "M5 2.5v11", role: "primary" },
    { d: "M3.5 4h3v8h-3z", paint: "fill", role: "primary" },
  ]),
  // The faint band (secondary) and the volume stacked in it (primary), at the band's left edge
  // where the chart writes "Volume shelf".
  shelves: swatch([
    { d: "M2 5h20v6H2z", paint: "fill", role: "secondary" },
    { d: "M4 7h8M4 9h5", role: "primary" },
  ]),
  // The wall's wash (secondary) and its brick courses (primary), price stopping under it.
  walls: swatch([
    { d: "M2 2h20v6H2z", paint: "fill", role: "secondary" },
    { d: "M2 5h20M9 2v3M15 5v3", role: "primary" },
    PRICE("M3 14 8 11l4 1.5 4-3"),
  ]),
  // A supply band above and a demand band below (their hues are the meaning), price between them.
  autoZones: swatch([
    { d: "M2 2h20v4H2z", paint: "fill", role: "primary", hue: "critical" },
    { d: "M2 10h20v4H2z", paint: "fill", role: "primary", hue: "good" },
    PRICE("M3 11 8 8l4 1 5-4 4 1"),
  ]),
  prevClose: swatch([PRICE("M2 8 6 7l3-3 4 2 4-2.5 5 1"), { d: "M2 11h20", role: "primary", dash: [2, 2.5] }]),
  // Yesterday's price topping out at the line, on the left; today's side is empty.
  prevHigh: swatch([PRICE("M2 12 6 5.5l3 3.5 3-2"), { d: "M2 4h20", role: "primary", dash: [2, 2.5] }]),
  // Evenly spaced lines, price crossing the middle one.
  round: swatch([PRICE("M3 11 8 9l4-3 4 1.5 5-3"), { d: "M2 2.5h20M2 8h20M2 13.5h20", role: "primary", dash: [1, 3] }]),
  // The price ending on the line (secondary) and the dotted line running on to the axis (primary, in the up hue it is drawn in).
  lastPrice: swatch([PRICE("M2 12 6 9l4 2 4-4"), { d: "M14 7h8", role: "primary", hue: "good", dash: [1, 2] }]),
  fills: swatch([
    PRICE("M2 12 8 9l5 2 9-6"),
    { d: "M7 6 10 11H4z", paint: "fill", role: "primary", hue: "good" },
    { d: "M17 10 20 5h-6z", paint: "fill", role: "primary", hue: "critical" },
  ]),
};

/**
 * `all` is the "All levels" switch (owner, 2026-12-26: "once it's on, it should mark all the
 * levels as well as the rounded numbers"). It overrides the level layers' own switches without
 * changing them, so turning it off brings the person's own choice back. Charts read layers
 * through `shownLayers`; menus change them through `toggleAllLevels` / `toggleLayer`.
 */
export type ChartLayers = Readonly<Record<LayerId, boolean>> & { readonly all?: boolean };

/**
 * Everything on except the open, which most small-cap traders read off the
 * candles anyway, and the opening range, which is opt-in (owner: "when
 * active"): a box over the whole session is too much to impose on everyone.
 * A stored set from before a layer existed falls back to these (parseLayers).
 */
export const DEFAULT_LAYERS: ChartLayers = { profile: true, halts: true, luld: true, premarket: true, dayRange: true, open: false, openingRange: false, shelves: true, walls: true, autoZones: false, prevHigh: true, prevClose: true, round: false, lastPrice: true, fills: true };

export function parseLayers(raw: unknown): ChartLayers {
  const out: Record<LayerId, boolean> & { all?: boolean } = { ...DEFAULT_LAYERS };
  if (typeof raw === "object" && raw !== null) for (const id of LAYER_IDS) if (typeof (raw as Record<string, unknown>)[id] === "boolean") out[id] = (raw as Record<string, boolean>)[id]!;
  if (typeof raw === "object" && raw !== null && (raw as Record<string, unknown>).all === true) out.all = true;
  return out;
}

const withLevels = (layers: ChartLayers, on: boolean): Record<LayerId, boolean> => {
  const { all: _, ...own } = layers;
  const out: Record<LayerId, boolean> = { ...own };
  if (on) for (const id of LEVEL_LAYER_IDS) out[id] = true;
  return out;
};

/** What a chart draws: the layers as switched, or every level with "All levels" on. */
export const shownLayers = (layers: ChartLayers): ChartLayers => (layers.all ? withLevels(layers, true) : layers);

/** "All levels" is on: by its switch, or because every level is on anyway. */
export const allLevelsOn = (layers: ChartLayers): boolean => LEVEL_LAYER_IDS.every((id) => shownLayers(layers)[id]);

/**
 * The "All levels" switch pressed. Off brings back the person's own choice; when that choice is
 * itself every level, there is nothing to bring back, and the levels go off.
 */
export function toggleAllLevels(layers: ChartLayers): ChartLayers {
  if (!allLevelsOn(layers)) return { ...layers, all: true };
  const own = withLevels(layers, false);
  if (LEVEL_LAYER_IDS.every((id) => own[id])) for (const id of LEVEL_LAYER_IDS) own[id] = false;
  return own;
}

/** One layer's switch pressed. With "All levels" on, switching a level off keeps every other one. */
export function toggleLayer(layers: ChartLayers, id: LayerId, on: boolean): ChartLayers {
  if (!layers.all || !LEVEL_LAYER_IDS.includes(id)) return { ...layers, [id]: on };
  return { ...withLevels(layers, true), [id]: on };
}

/** The shelves a chart draws: all of them with the "shelves" layer on, none with it off. */
export function shownShelves(layers: ChartLayers, shelves: readonly VolumeShelf[] | null | undefined): readonly VolumeShelf[] {
  return layers.shelves ? (shelves ?? []) : [];
}

export type KeyLevelId = "pmHigh" | "pmLow" | "hod" | "lod" | "open" | "prevHigh" | "prevClose" | "round";

export interface KeyLevel {
  id: KeyLevelId;
  /** The tag printed on the chart (levelLabels.ts: "PMH", "PDC", ...). */
  label: string;
  price: number;
  layer: LayerId;
}

const level = (id: KeyLevelId, price: number, layer: LayerId): KeyLevel => ({ id, label: LEVEL_LABELS[id].tag, price, layer });

/**
 * No chart calls this any more: the server computes the levels (`serverKeyLevels`), and this is the
 * TS statement of the rule that generates the Rust port's parity fixtures (levelFixtures.ts), as
 * `openingRanges` below and autoZones.ts are.
 *
 * The key levels of the trading day of the latest candle: premarket high
 * and low (04:00–09:30), regular-session high and low so far, the regular
 * open, and the previous close. A level with no candles behind it is left
 * out rather than guessed.
 *
 * The previous close is `knownPrevClose` when given (the server's official
 * close, Series.prevClose), else the last regular candle of an earlier day
 * when the chart still holds one. The official one wins: a single-day replay
 * holds no prior day at all, and even with one the last regular candle's
 * close is the last print before 16:00, not the closing auction.
 */
export function keyLevels(slots: readonly Slot[], knownPrevClose?: number | null): KeyLevel[] {
  let last: Slot | undefined;
  for (let i = slots.length - 1; i >= 0; i--) if (slots[i]!.kind === "candle") { last = slots[i]; break; }
  if (!last) return [];
  const day = formatEtDateKey(tradingDayOf(last.t));
  let pmHi = -Infinity, pmLo = Infinity, hi = -Infinity, lo = Infinity;
  let open: number | null = null;
  let prevClose: number | null = null;
  for (const s of slots) {
    if (s.kind !== "candle") continue;
    const c = s.candle;
    const session = sessionOf(c.t);
    const d = formatEtDateKey(tradingDayOf(c.t));
    if (d !== day) {
      // The latest regular candle before today is yesterday's close (slots are ascending).
      if (d < day && session === "regular") prevClose = c.c;
      continue;
    }
    if (session === "pre") {
      pmHi = Math.max(pmHi, c.h);
      pmLo = Math.min(pmLo, c.l);
    } else if (session === "regular") {
      if (open === null) open = c.o;
      hi = Math.max(hi, c.h);
      lo = Math.min(lo, c.l);
    }
  }
  const out: KeyLevel[] = [];
  if (Number.isFinite(pmHi)) out.push(level("pmHigh", pmHi, "premarket"), level("pmLow", pmLo, "premarket"));
  if (Number.isFinite(hi)) out.push(level("hod", hi, "dayRange"), level("lod", lo, "dayRange"));
  if (open !== null) out.push(level("open", open, "open"));
  if (knownPrevClose != null && knownPrevClose > 0) prevClose = knownPrevClose;
  if (prevClose !== null) out.push(level("prevClose", prevClose, "prevClose"));
  return out;
}

/**
 * The key levels of a server `chart.levels` frame (`levels.v1`, computed by
 * crates/chart-engine/src/levels.rs with the same rules as `keyLevels`, the NYSE calendar's early
 * closes included), in `keyLevels`' order and labels, for `layoutKeyLevels`. The server already
 * chose between the official previous close and the candles' one.
 */
export function serverKeyLevels(f: ChartLevels): KeyLevel[] {
  const out: KeyLevel[] = [];
  if (f.pmHigh !== null) out.push(level("pmHigh", f.pmHigh, "premarket"));
  if (f.pmLow !== null) out.push(level("pmLow", f.pmLow, "premarket"));
  if (f.hod !== null) out.push(level("hod", f.hod, "dayRange"));
  if (f.lod !== null) out.push(level("lod", f.lod, "dayRange"));
  if (f.open !== null) out.push(level("open", f.open, "open"));
  if (f.prevHigh != null && f.prevHigh > 0) out.push(level("prevHigh", f.prevHigh, "prevHigh"));
  if (f.prevClose !== null && f.prevClose > 0) out.push(level("prevClose", f.prevClose, "prevClose"));
  return out;
}

/** The spacing of the round numbers traders watch at a price, in cents. */
const roundStep = (cents: number): number => (cents < 100 ? 10 : cents < 500 ? 50 : cents < 2_000 ? 100 : cents < 10_000 ? 500 : 1_000);

/**
 * The round numbers around `price`, the two nearest on each side, highest first: whole dollars,
 * halves under $5, dimes under $1, and wider steps from $20. No server value is needed: they are
 * a property of the number, not of the market. A price sitting on one shows that one too.
 */
export function roundLevels(price: number | null): KeyLevel[] {
  if (price === null || !(price > 0)) return [];
  const c = price * 100;
  const out: number[] = [];
  // Each side by its own spacing: above $1 the next is $1.50, below it $0.90.
  for (let p = Math.floor(c + 1e-6), n = 0; p > 0 && n < 2; n++) {
    const s = roundStep(p - 1e-6);
    const at = Math.floor((p + 1e-6) / s) * s;
    if (at <= 0) break;
    out.push(at);
    p = at - 1;
  }
  for (let p = c, n = 0; n < 2; n++) {
    const s = roundStep(p + 1e-6);
    p = (Math.floor((p + 1e-6) / s) + 1) * s;
    out.push(p);
  }
  return out.sort((a, b) => b - a).map((v) => level("round", v / 100, "round"));
}

/**
 * The chart's one-line note when this server lacks what it was asked to draw, or null. `missing`
 * is what the server is known not to compute; a layer that is off needs nothing, and an answer
 * still on its way is not missing (the caller passes null for that, and the chart stays quiet).
 */
export function serverUpdateNote(missing: { indicators: boolean; levels: boolean; zones: boolean }, layers: ChartLayers): string | null {
  const levels = missing.levels && (layers.premarket || layers.dayRange || layers.open || layers.openingRange || layers.prevHigh || layers.prevClose);
  const context = levels || (missing.zones && layers.autoZones);
  if (missing.indicators) return context ? "Indicators and levels need a server update" : "Indicators need a server update";
  return context ? "Levels need a server update" : null;
}

/**
 * The opening range of one trading day: the first regular-session candle of
 * the chart's CURRENT timeframe (so 09:30–09:31 on 1m, 09:30–09:35 on 5m),
 * its low to its high, held from that candle's start to the regular close.
 */
export interface OpeningRange {
  /** Trading day, "YYYY-MM-DD" (ET). */
  day: string;
  /** Start of the first regular candle (epoch ms): the box's left edge. */
  t: number;
  /** The regular session's end (epoch ms): the box's right edge. 13:00 ET on an early close the server told us about. */
  end: number;
  high: number;
  low: number;
  /** The first candle is still forming (live, or replay at 09:30:xx): high/low will still move. */
  forming: boolean;
}

/**
 * The regular session's end for a trading day. The server's session ref is
 * authoritative (its NYSE calendar knows the 13:00 early closes, which the
 * client's standard schedule does not): "<day>/regular" carries the end, and
 * "<day>/after" starts exactly where regular ended. Any other day falls back
 * to the standard 16:00 ET, so an early-close day that is not the server's
 * current session shows a box to 16:00 (the candles between 13:00 and 16:00
 * are after-hours ones, which is the only visible cost).
 */
export function regularSessionEnd(day: EtDate, session?: SessionRef | null): number {
  const key = formatEtDateKey(day);
  if (session?.id === `${key}/regular`) return session.end;
  if (session?.id === `${key}/after`) return session.start;
  return sessionBands(day).find((b) => b.kind === "regular")!.end;
}

/**
 * One opening range per trading day the slots hold a regular candle for,
 * oldest first: a multi-day chart gets a box per session, because the rule is
 * per day and nothing else would be right on the older days. The FIRST
 * regular CANDLE defines it: on a thin stock whose 09:30 interval had no
 * trades (a gap slot) the range starts at the first interval that did trade,
 * since a gap has no high or low to enclose. A day with no regular candle
 * (premarket only, or before 09:30 on the current day) has no range: nothing
 * is drawn rather than guessed. Pure; the timeframe is implied by the slots.
 */
export function openingRanges(slots: readonly Slot[], session?: SessionRef | null): OpeningRange[] {
  const out: OpeningRange[] = [];
  let lastDay = "";
  for (const s of slots) {
    if (s.kind !== "candle") continue;
    const c = s.candle;
    // sessionOf is the display schedule (09:30–16:00); the first regular candle is all that matters here.
    if (sessionOf(c.t) !== "regular") continue;
    const d = tradingDayOf(c.t);
    const key = formatEtDateKey(d);
    if (key === lastDay) continue;
    lastDay = key;
    out.push({ day: key, t: c.t, end: regularSessionEnd(d, session), high: c.h, low: c.l, forming: !c.final });
  }
  return out;
}

/** A simulated fill for the chart's markers and trade list (paper.state fills). */
export interface FillMark {
  orderId: string;
  symbol: string;
  side: OrderSide;
  qty: number;
  price: number;
  t: number;
  role?: OrderRole | null;
  /** Immutable simulator snapshot; absent on older servers and Alpaca paper. */
  audit?: FillAudit | null;
}

/** What the chart draws for the context layers; each list is already filtered by the layers that are on. */
export interface ContextLayer {
  levels: readonly KeyLevel[];
  /** Opening-range boxes (openingRanges); absent or empty when the layer is off. */
  openingRanges?: readonly OpeningRange[];
  halts: readonly Halt[];
  luld: readonly LuldPoint[];
  fills: readonly FillMark[];
  /** Volume shelves from the server's latest Runners frame (layoutVolumeShelves); absent or empty when none. */
  shelves?: readonly VolumeShelf[];
  /** Automatic supply/demand zones (autoZones.ts); absent or empty when the layer is off. */
  autoZones?: readonly AutoZone[];
  /** Today's volume walls from the server (`levels.odds.v1`); absent or empty when the layer is off. */
  walls?: readonly VolumeWall[];
  /**
   * The research's odds per line (`levels.odds.v1`, levelOdds.ts): strong lines heavier with a
   * glyph, weak ones fainter, every measured tag tappable. Absent: everything draws as before.
   */
  odds?: LevelOddsTable | null;
  /** The clock, for an ongoing halt's length and the right end of open spans. */
  now: number | null;
  /** Rectangles the tags step around: the orders' pills (trading.ts besideOrders). */
  avoid?: readonly TagRect[];
}

/**
 * A volume shelf (server crates/server/src/rocket/, client packages/shared/src/zones.ts): a
 * high-volume price band of today's profile that the server says qualifies as a launch base.
 * Prices in dollars; `formed` is when it qualified (epoch ms). Read-only context: the chart draws
 * exactly the bands of the latest frame and nothing it worked out itself.
 */
export interface VolumeShelf {
  lo: number;
  hi: number;
  formed: number;
}

/**
 * Volume shelves as faint borderless bands (the opening range's language: layer "background",
 * under candles, grid and levels, clipped to the plot so the axis is never covered), from the
 * shelf's `formed` time to the plot's right edge, since a shelf holds until the server drops it.
 * A band formed before the visible range starts at the left edge. Tagged "SHELF" (levelLabels.ts)
 * in the dim text at its top-left when there is room, so it is never mistaken for the opening range.
 */
export function layoutVolumeShelves(model: ChartModel, shelves: readonly VolumeShelf[], theme: ChartTheme): DisplayList {
  const out: DisplayList = [];
  const price = model.price;
  if (!price || !shelves.length || !model.slots.length) return out;
  const plot = model.geometry.plot;
  const right = plot.x + plot.w;
  const fs = model.options.fontSize;
  for (const s of shelves) {
    if (!(s.hi >= s.lo) || !Number.isFinite(s.lo) || !Number.isFinite(s.hi)) continue;
    const x0 = Math.max(plot.x, xOfT(model, s.formed));
    if (x0 >= right) continue;
    const yTop = Math.max(plot.y, priceY(price, s.hi));
    const yBottom = Math.min(plot.y + plot.h, priceY(price, s.lo));
    if (yBottom < plot.y || yTop > plot.y + plot.h) continue;
    const h = Math.max(1, yBottom - yTop);
    out.push({ kind: "rect", x: x0, y: yTop, w: right - x0, h, fill: theme.volumeShelf, layer: "background" });
    if (right - x0 > 90 && h >= fs + 2) {
      out.push({ kind: "text", x: x0 + 4, y: yTop + 2, text: LEVEL_LABELS.shelf.tag, fill: theme.textDim, fontSize: fs, fontFamily: theme.fontSans, fontWeight: 500, align: "left", baseline: "top", layer: "background" });
    } else if (right - x0 > 90) {
      // A thin band: the label sits just above it.
      out.push({ kind: "text", x: x0 + 4, y: yTop - 2, text: LEVEL_LABELS.shelf.tag, fill: theme.textDim, fontSize: fs, fontFamily: theme.fontSans, fontWeight: 500, align: "left", baseline: "bottom", layer: "background" });
    }
  }
  return out;
}

const xOfT = (model: ChartModel, t: number) => slotX(model.index, tToIndex(model.slots, t, model.timeframeMs)) - model.index.barSpacing / 2;

function duration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  const r = s % 60;
  return r ? `${m}m ${String(r).padStart(2, "0")}s` : `${m}m`;
}

/**
 * Opening-range boxes: a dimmed, borderless fill behind everything but the
 * session shading (layer "background", emitted after it), so candles, grid
 * and levels read on top and the price axis is never covered (clipped to the
 * plot). Left edge: the first candle's slot. Right edge: the regular close,
 * which is the left edge of the first slot at or after it once the session
 * is over (after-hours candles exist), or, while the session is still
 * running, the close's extrapolated position on the index axis (tToIndex
 * paces empty future slots at the timeframe), so the box already reaches as
 * far as the session will. No label: the Levels menu swatch is its key, and
 * a word inside the box would sit under the candles it frames.
 */
export function layoutOpeningRanges(model: ChartModel, ranges: readonly OpeningRange[], theme: ChartTheme, odds?: LevelOddsTable | null): DisplayList {
  // Both edges tested weak in the research (levelOdds.ts): the box is drawn fainter.
  const fill = oddsOf(odds, "orHigh")?.grade === "weak" ? scaleAlpha(theme.openingRange, WEAK_LEVEL_ALPHA + 0.25) : theme.openingRange;
  const out: DisplayList = [];
  const price = model.price;
  if (!price || !ranges.length) return out;
  const plot = model.geometry.plot;
  const slots = model.slots;
  const half = model.index.barSpacing / 2;
  for (const r of ranges) {
    const i0 = lowerBound(slots, r.t);
    if (slots[i0]?.t !== r.t) continue;
    const iEnd = lowerBound(slots, r.end);
    const xEnd = iEnd < slots.length ? slotX(model.index, iEnd) - half : xOfT(model, r.end);
    const x0 = Math.max(plot.x, slotX(model.index, i0) - half);
    const x1 = Math.min(plot.x + plot.w, xEnd);
    if (x1 <= x0) continue;
    const yTop = Math.max(plot.y, priceY(price, r.high));
    const yBottom = Math.min(plot.y + plot.h, priceY(price, r.low));
    if (yBottom < plot.y || yTop > plot.y + plot.h) continue;
    // A doji-flat first candle (high = low) still gets a visible 1 px band.
    out.push({ kind: "rect", x: x0, y: yTop, w: x1 - x0, h: Math.max(1, yBottom - yTop), fill, layer: "background" });
  }
  return out;
}

const HALT_BADGE_H = 22;

/**
 * Where the HALTED badge goes (its top): under everything the top of the plot holds, whether or
 * not it is showing, so the badge never jumps when one appears: the host's price readout and the
 * indicator legend's rows, the halts' own labels, and the row of off-screen level tags. Then
 * further down past any tag in its way. (YSXT, 2026-12-17: the badge sat on the open / high / low
 * / close row and neither could be read.)
 */
function haltBadgeTop(model: ChartModel, x: number, w: number, avoid: readonly TagRect[]): number {
  const { plot } = model.geometry;
  const { legendTop, topRightInset, fontSize } = model.options;
  let y = plot.y + Math.max(legendTop, model.legendHeight, topRightInset + HALT_LABEL_Y + fontSize + 2, topRightInset + EDGE_ROW_Y + TAG_H / 2) + 4;
  // Top to bottom, so stepping past one tag meets the next.
  for (const t of [...avoid].sort((a, b) => a.y - b.y)) {
    if (t.x < x + w && x < t.x + t.w && t.y < y + HALT_BADGE_H && y < t.y + t.h) y = t.y + t.h + 2;
  }
  return Math.max(plot.y, Math.min(y, plot.y + plot.h - HALT_BADGE_H));
}

/** Halts (under the candles) and the HALTED badge, which keeps off `avoid` (the level tags). */
export function layoutHalts(model: ChartModel, halts: readonly Halt[], now: number | null, theme: ChartTheme, avoid: readonly TagRect[] = []): DisplayList {
  const out: DisplayList = [];
  const g = model.geometry;
  const plot = g.plot;
  const bottom = (g.volume ?? plot).y + (g.volume ?? plot).h;
  const fs = model.options.fontSize;
  for (const h of halts) {
    const x0 = Math.max(plot.x, xOfT(model, h.start));
    const x1 = h.end === null ? plot.x + plot.w : Math.min(plot.x + plot.w, xOfT(model, h.end) + model.index.barSpacing);
    if (x1 <= plot.x || x0 >= plot.x + plot.w) continue;
    const w = Math.max(2, x1 - x0);
    out.push({ kind: "rect", x: x0, y: plot.y, w, h: bottom - plot.y, fill: theme.halt, layer: "gaps" });
    out.push({ kind: "rect", x: x0, y: plot.y, w: Math.min(2, w), h: bottom - plot.y, fill: withAlpha(theme.haltText, 0.6), layer: "gaps" });
    const len = h.end === null ? (now !== null ? now - h.start : null) : h.end - h.start;
    const text = `HALT${h.reason ? ` ${h.reason}` : ""}${len !== null ? ` · ${duration(len)}` : ""}`;
    // A row down from the top edge, where an off-screen LULD band's tag is pinned.
    out.push({ kind: "text", x: x0 + 5, y: plot.y + HALT_LABEL_Y + model.options.topRightInset, text, fill: theme.haltText, fontSize: fs, fontFamily: theme.fontMono, fontWeight: 600, align: "left", baseline: "top", layer: "overlay" });
  }
  const ongoing = halts.find((h) => h.end === null);
  if (ongoing) {
    // A LULD pause says when it should reopen, or that it was extended (no new time is known). The
    // server decides both (halts.reopen.v1); from an older one the badge is as it was.
    const next = ongoing.extended ? " · extended" : ongoing.reopenEst !== undefined ? ` · reopens ~${formatEtTime(ongoing.reopenEst, false)}` : "";
    const badgeW = (text: string) => Math.ceil(text.length * (fs + 1) * 0.62) + 20;
    let text = `HALTED${now !== null ? ` · ${duration(now - ongoing.start)}` : ""}${next}`;
    // On a narrow chart the time so far is left to the halt's own label, not stretched across the candles.
    if (next && badgeW(text) > plot.w * 0.75) text = `HALTED${next}`;
    const w = badgeW(text);
    const cx = plot.x + plot.w / 2;
    const y = haltBadgeTop(model, cx - w / 2, w, avoid);
    out.push({ kind: "rect", x: cx - w / 2, y, w, h: HALT_BADGE_H, radius: 11, fill: theme.haltText, layer: "crosshair" });
    out.push({ kind: "text", x: cx, y: y + HALT_BADGE_H / 2, text, fill: theme.onTag, fontSize: fs + 1, fontFamily: theme.fontMono, fontWeight: 700, align: "center", baseline: "middle", layer: "crosshair" });
  }
  return out;
}

/**
 * LULD bands as stepped dashed lines, with the current pair tagged at the right edge. With odds
 * (`levels.odds.v1`) the current pair is drawn heavier and its tags carry the bounce glyph: the
 * research found price turned back at the bands far more often than at random lines.
 */
export function layoutLuld(model: ChartModel, luld: readonly LuldPoint[], theme: ChartTheme, odds?: LevelOddsTable | null, avoid: readonly TagRect[] = []): DisplayList {
  const out: DisplayList = [];
  const price = model.price;
  if (!price || !luld.length) return out;
  const plot = model.geometry.plot;
  const right = plot.x + plot.w;
  const strong = (id: OddsLevelId) => oddsOf(odds, id)?.grade === "strong";
  for (const key of ["up", "down"] as const) {
    const heavy = strong(key === "up" ? "luldUp" : "luldDown");
    for (let i = 0; i < luld.length; i++) {
      const p = luld[i]!;
      const v = p[key];
      if (v === null) continue;
      const x0 = Math.max(plot.x, xOfT(model, p.t));
      const next = luld[i + 1];
      const x1 = next ? Math.min(right, xOfT(model, next.t)) : right;
      if (x1 <= plot.x || x0 >= right) continue;
      const y = priceY(price, v);
      // The band in force now is the one the odds are about.
      const lw = heavy && !next ? 2 : 1.25;
      out.push({ kind: "line", x1: x0, y1: y, x2: x1, y2: y, stroke: theme.luld, lineWidth: lw, dash: [4, 3], clip: plot, layer: "overlay" });
      const nv = next?.[key];
      if (next && nv !== null && nv !== undefined && x1 < right) out.push({ kind: "line", x1, y1: y, x2: x1, y2: priceY(price, nv), stroke: theme.luld, lineWidth: 1.25, dash: [4, 3], clip: plot, layer: "overlay" });
    }
  }
  const fs = model.options.fontSize;
  for (const t of luldTags(model, luld, !!odds, avoid)) {
    const glyph = oddsOf(odds, t.id)?.glyph;
    out.push({ kind: "rect", x: t.x, y: t.y, w: t.w, h: t.h, radius: 3, fill: withAlpha(theme.crosshairLabelBg, LEVEL_TAG_ALPHA), layer: "axes" });
    if (glyph) out.push(...layoutGlyph(glyph, t.id === "luldDown", t.x + 5, t.y + t.h / 2, theme.luldText));
    const tx = glyph ? t.x + GLYPH_TAG_PX + (t.w - GLYPH_TAG_PX) / 2 : t.x + t.w / 2;
    out.push({ kind: "text", x: tx, y: t.y + t.h / 2, text: t.text, fill: theme.luldText, fontSize: fs, fontFamily: theme.fontMono, fontWeight: 600, align: "center", baseline: "middle", layer: "axes" });
  }
  return out;
}

/** A key level as placed: its line's y, and its tag (null when no room was left for one). */
interface PlacedLevel {
  level: KeyLevel;
  /** The line's y. */
  y: number;
  tag: (TagRect & { text: string }) | null;
}

/** An off-screen level's tag, pinned in a row along the top or bottom edge. */
interface EdgeTag extends TagRect {
  level: KeyLevel;
  text: string;
}

interface KeyLevelPlacement {
  placed: PlacedLevel[];
  edges: EdgeTag[];
  /** Every rectangle taken once the key levels are placed (controls, LULD, edge rows, tags): walls go after. */
  taken: TagRect[];
}

// No odds for the previous high or a round number: the card's figures come from the server's table,
// which has neither (the research found both about as good as a random line).
const KEY_LEVEL_ODDS: Partial<Record<KeyLevelId, OddsLevelId>> = { pmHigh: "pmHigh", pmLow: "pmLow", open: "open", prevClose: "prevClose" };

const TAG_H = 16;
/** The middle of the row of off-screen level tags, from the plot's top. */
const EDGE_ROW_Y = 30;
/** The top of a halt's own label, from the plot's top. */
const HALT_LABEL_Y = 24;
const tagW = (text: string, fs: number) => Math.ceil(text.length * fs * 0.62) + 10;

/**
 * Where every key level's tag goes, right-aligned at the plot's right edge, against the
 * rectangles already taken (levelOdds.ts stepLeft): first the host's controls (the
 * back-to-latest button's corner) and the current LULD pair's tags, then the rows of off-screen
 * levels pinned to the top and bottom edges, then the on-screen levels' tags at their lines.
 * Anything that would touch an earlier tag steps left past it, so no two tags overlap and none
 * sits under a control. An on-screen tag is kept inside the plot (a line at the very top edge
 * has its tag just under it, not cut off); a tag with no room left anywhere is dropped, its line
 * still drawn. (BZAI 5m on a phone, 2026-12-17: a pinned LULD tag covered the HOD tag beside it,
 * and the bottom row sat under the back-to-latest button.)
 */
function placeKeyLevels(model: ChartModel, levels: readonly KeyLevel[], luld: readonly LuldTag[], avoid: readonly TagRect[] = []): KeyLevelPlacement {
  const price = model.price!;
  const plot = model.geometry.plot;
  const right = plot.x + plot.w;
  const fs = model.options.fontSize;
  const taken: TagRect[] = [...reservedRects(model), ...avoid, ...luld];
  // Levels off the visible range are pinned to the nearest edge as tags (no line), with an
  // arrow, so the day's high is never out of mind just because the view is zoomed in.
  const onScreen: { level: KeyLevel; y: number }[] = [];
  const rounds: { level: KeyLevel; y: number }[] = [];
  const above: KeyLevel[] = [];
  const below: KeyLevel[] = [];
  for (const l of [...levels].sort((a, b) => b.price - a.price)) {
    const y = Math.round(priceY(price, l.price)) + 0.5;
    // Round numbers are only context around the price: never pinned to an edge.
    if (l.id === "round") {
      if (y >= plot.y && y <= plot.y + plot.h) rounds.push({ level: l, y });
    } else if (y < plot.y) above.push(l);
    else if (y > plot.y + plot.h) below.push(l);
    else onScreen.push({ level: l, y });
  }
  // The edge rows: nearest level first, reading away from the price, one row in from the edge
  // (a pinned LULD tag holds the edge itself). A row stops before it reaches the left third.
  const edges: EdgeTag[] = [];
  const row = (list: readonly KeyLevel[], y: number, arrow: string) => {
    for (const l of list) {
      const text = `${arrow} ${l.label} ${formatPrice(l.price)}`;
      const w = tagW(text, fs);
      const x = stepLeft(right - w - 4, y - TAG_H / 2, w, TAG_H, taken);
      if (x < plot.x + plot.w * 0.35) break;
      const tag = { level: l, text, x, y: y - TAG_H / 2, w, h: TAG_H };
      taken.push(tag);
      edges.push(tag);
    }
  };
  row([...above].reverse(), plot.y + EDGE_ROW_Y + model.options.topRightInset, "↑");
  row(below, plot.y + plot.h - 30, "↓");
  // Labels sit at the right end of their line (the left edge is where the drawing tools usually float).
  const placed: PlacedLevel[] = [];
  // A real level keeps its place; round numbers take what is left, and none is drawn where a real
  // level already is.
  const free = rounds.filter((r) => !onScreen.some((o) => Math.abs(o.level.price - r.level.price) < 0.005));
  for (const { level: l, y } of [...onScreen, ...free]) {
    const text = `${l.label} ${formatPrice(l.price)}`;
    const w = tagW(text, fs);
    const ty = Math.min(plot.y + plot.h - TAG_H / 2, Math.max(plot.y + TAG_H / 2, y)) - TAG_H / 2;
    const x = stepLeft(right - w - 4, ty, w, TAG_H, taken);
    if (x < plot.x + 2) {
      placed.push({ level: l, y, tag: null });
      continue;
    }
    const tag = { x, y: ty, w, h: TAG_H, text };
    taken.push(tag);
    placed.push({ level: l, y, tag });
  }
  return { placed, edges, taken };
}

/** The tags of the on-screen key levels the research measured (hit-testing and the card). */
export function keyLevelTags(model: ChartModel, levels: readonly KeyLevel[], odds: LevelOddsTable | null | undefined, luld: readonly LuldPoint[] = [], avoid: readonly TagRect[] = []): LevelTag[] {
  if (!model.price || !odds) return [];
  const last = lastCandleClose(model);
  const out: LevelTag[] = [];
  for (const p of placeKeyLevels(model, levels, luldTags(model, luld, true, avoid), avoid).placed) {
    const id = KEY_LEVEL_ODDS[p.level.id];
    if (!id || !p.tag || !oddsOf(odds, id)) continue;
    out.push({ id, x: p.tag.x, y: p.tag.y, w: p.tag.w, h: p.tag.h, lo: p.level.price, hi: p.level.price, side: sideOf(p.level.price, p.level.price, last) });
  }
  return out;
}

const lastCandleClose = (model: ChartModel): number | null => {
  for (let i = model.slots.length - 1; i >= 0; i--) {
    const s = model.slots[i]!;
    if (s.kind === "candle") return s.candle.c;
  }
  return null;
};

/** A key level's own colour: one hue per family (displayList.ts levelPre). */
function levelHue(id: KeyLevelId, theme: ChartTheme): string {
  switch (id) {
    case "pmHigh":
    case "pmLow":
      return theme.levelPre;
    case "open":
      return theme.levelOpen;
    case "prevHigh":
    case "prevClose":
      return theme.levelPrev;
    case "hod":
    case "lod":
      return theme.text;
    case "round":
      return theme.textDim;
  }
}

/**
 * Key levels as quiet dashed lines with a tag at the right end (placeKeyLevels: tags never
 * overlap each other, the LULD tags or the host's controls). `luld` is the LULD series drawn
 * with them, so the key levels' tags make room for its tags. With odds (`levels.odds.v1`) a line
 * the research found no better than random (or worse) is drawn at half strength, line and label:
 * it is still there, it just does not shout.
 */
export function layoutKeyLevels(model: ChartModel, levels: readonly KeyLevel[], theme: ChartTheme, odds?: LevelOddsTable | null, luld: readonly LuldPoint[] = [], avoid: readonly TagRect[] = []): DisplayList {
  const out: DisplayList = [];
  const price = model.price;
  if (!price) return out;
  const plot = model.geometry.plot;
  const fs = model.options.fontSize;
  const { placed, edges } = placeKeyLevels(model, levels, luldTags(model, luld, !!odds, avoid), avoid);
  const weak = (l: KeyLevel) => {
    const id = KEY_LEVEL_ODDS[l.id];
    return !!id && oddsOf(odds, id)?.grade === "weak";
  };
  for (const { level: l, y, tag } of placed) {
    const strong = l.id === "hod" || l.id === "lod";
    const k = weak(l) || l.id === "round" ? WEAK_LEVEL_ALPHA : 1;
    const hue = levelHue(l.id, theme);
    const stroke = strong ? theme.levelStrong : l.id === "round" ? theme.level : withAlpha(hue, 0.45);
    out.push({ kind: "line", x1: plot.x, y1: y, x2: plot.x + plot.w, y2: y, stroke: k === 1 ? stroke : scaleAlpha(stroke, k), lineWidth: 1, dash: strong ? [6, 3] : [2, 3], layer: "grid" });
    if (!tag) continue;
    const fill = hue;
    out.push({ kind: "rect", x: tag.x, y: tag.y, w: tag.w, h: tag.h, radius: 3, fill: withAlpha(theme.crosshairLabelBg, LEVEL_TAG_ALPHA), layer: "axes" });
    out.push({ kind: "text", x: tag.x + 5, y: tag.y + tag.h / 2, text: tag.text, fill: k === 1 ? fill : scaleAlpha(fill, 0.7), fontSize: fs, fontFamily: theme.fontMono, fontWeight: 500, align: "left", baseline: "middle", layer: "axes" });
  }
  for (const e of edges) {
    out.push({ kind: "rect", x: e.x, y: e.y, w: e.w, h: e.h, radius: 3, fill: withAlpha(theme.crosshairLabelBg, LEVEL_TAG_ALPHA), layer: "axes" });
    out.push({ kind: "text", x: e.x + 5, y: e.y + e.h / 2, text: e.text, fill: levelHue(e.level.id, theme), fontSize: fs, fontFamily: theme.fontMono, fontWeight: 500, align: "left", baseline: "middle", layer: "axes" });
  }
  return out;
}

/** The walls' tags, placed after (and clear of) every other tag on the right edge. */
function placedWallTags(model: ChartModel, ctx: Pick<ContextLayer, "levels" | "luld" | "walls" | "odds" | "avoid">) {
  const walls = ctx.walls?.length && model.price ? ctx.walls : [];
  if (!walls.length) return [];
  return wallTags(model, walls, placeKeyLevels(model, ctx.levels, luldTags(model, ctx.luld, !!ctx.odds, ctx.avoid), ctx.avoid).taken);
}

/**
 * Every tag the odds card can open, as drawn: the key levels', the current LULD pair's and the
 * volume walls'. Empty without odds.
 */
export function levelTags(model: ChartModel, ctx: Pick<ContextLayer, "levels" | "luld" | "walls" | "odds" | "avoid">): LevelTag[] {
  if (!ctx.odds || !model.price) return [];
  const keys = keyLevelTags(model, ctx.levels, ctx.odds, ctx.luld, ctx.avoid);
  const luld = luldTags(model, ctx.luld, true, ctx.avoid).filter((t) => oddsOf(ctx.odds, t.id));
  const walls = placedWallTags(model, ctx).filter((t) => oddsOf(ctx.odds, t.id));
  return [...keys, ...luld, ...walls];
}

/** The tag under a point (tol px of slack for a finger), or null. */
export function levelTagAt(model: ChartModel, ctx: Pick<ContextLayer, "levels" | "luld" | "walls" | "odds" | "avoid">, x: number, y: number, tol = 0): LevelTag | null {
  const tags = levelTags(model, ctx);
  for (let i = tags.length - 1; i >= 0; i--) {
    const t = tags[i]!;
    if (x >= t.x - tol && x <= t.x + t.w + tol && y >= t.y - tol / 2 && y <= t.y + t.h + tol / 2) return t;
  }
  return null;
}

/** Fill markers: a buy is an up-arrow whose tip touches the fill price from below, a sell a down-arrow from above. */
export function layoutFills(model: ChartModel, fills: readonly FillMark[], theme: ChartTheme): DisplayList {
  const out: DisplayList = [];
  const price = model.price;
  if (!price) return out;
  const plot = model.geometry.plot;
  const s = Math.max(5, Math.min(8, model.index.barSpacing * 0.6));
  for (const f of fills) {
    const x = xOfT(model, f.t) + model.index.barSpacing / 2;
    const y = priceY(price, f.price);
    if (x < plot.x || x > plot.x + plot.w || y < plot.y || y > plot.y + plot.h) continue;
    const buy = f.side === "buy";
    const tip = y + (buy ? 2 : -2);
    const base = tip + (buy ? 1 : -1) * s * 1.4;
    out.push({ kind: "path", points: [x, tip, x + s, base, x - s, base], closed: true, fill: buy ? theme.orderBuy : theme.orderSell, layer: "crosshair" });
    out.push({ kind: "path", points: [x, tip, x + s, base, x - s, base], closed: true, stroke: theme.handleFill, lineWidth: 1, layer: "crosshair" });
  }
  return out;
}

export function layoutContext(model: ChartModel, ctx: ContextLayer, theme: ChartTheme): DisplayList {
  const odds = ctx.odds ?? null;
  // Walls' tags step left past the key levels' and LULD tags, which keep their places.
  const walls = ctx.walls?.length && model.price ? ctx.walls : [];
  const wallTagList = placedWallTags(model, ctx);
  const halted = model.price && ctx.halts.some((h) => h.end === null);
  const tags = halted ? [...placeKeyLevels(model, ctx.levels, luldTags(model, ctx.luld, !!odds, ctx.avoid), ctx.avoid).taken, ...wallTagList] : [];
  return [
    ...layoutOpeningRanges(model, ctx.openingRanges ?? [], theme, odds),
    ...layoutVolumeShelves(model, ctx.shelves ?? [], theme),
    ...layoutVolumeWalls(model, walls, wallTagList, theme),
    ...layoutAutoZones(model, ctx.autoZones ?? [], theme),
    ...layoutHalts(model, ctx.halts, ctx.now, theme, tags),
    ...layoutKeyLevels(model, ctx.levels, theme, odds, ctx.luld, ctx.avoid),
    ...layoutLuld(model, ctx.luld, theme, odds, ctx.avoid),
    ...layoutFills(model, ctx.fills, theme),
  ];
}

/** Today's trading-day key of a time, for grouping fills in a trade list. */
export const dayKey = (t: number) => formatEtDateKey(tradingDayOf(t));
