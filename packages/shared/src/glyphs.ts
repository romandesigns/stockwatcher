// "Visual, not numeric" (owner, 2026-12-06, approved design canvas
// outputs/stockwatcher-visual/canvas): the numbers and words a panel row used to spell out become
// small glyphs, each carrying its exact value. This module is the ONE definition of every glyph:
// it turns a value into drawing primitives (rects, circles, paths in a fixed viewBox, each inked by
// a palette ROLE, never a colour) plus the glyph's value and label. The web (apps/web
// src/glyphs/Glyph.tsx) and the phone (apps/mobile src/glyphs/Glyph.tsx, react-native-svg) only
// map roles to their tokens and draw the parts, so the same signal looks the same in every panel
// and on both clients, and the value → glyph rules (cut points, the log scale) are tested here once.
//
// Rules the shapes keep (the canvas's "What stays, what goes"):
// - Direction is carried by SIDE or ORIENTATION, never by colour alone: the dataviz validator put
//   good vs critical at ΔE 4.4 (dark) under deuteranopia, flame vs warning at 0.8. So the Δ bar
//   grows right for up and left for down, the LULD wall sits on top for limit-up and at the bottom
//   for limit-down, pressure chevrons point the side's way, Bull/Bear heads are up/down triangles.
// - Two-tone: a glyph's soft part is the same ink at 40 % (SOFT), never a second hue.
// - Exact values are never removed: every spec has `value` (strong, first) and `label` (what it
//   is), shown on hover/focus (web), in the row's values card/sheet, and as the accessible name.

/** A palette role. `current` inherits the host's text colour (CSS currentColor / a `color` prop). */
export type GlyphInk = "current" | "text" | "dim" | "faint" | "raised" | "row" | "bg" | "accent" | "good" | "critical" | "warning" | "flame";

export type GlyphPart =
  | { k: "rect"; x: number; y: number; w: number; h: number; rx?: number; fill: GlyphInk; op?: number; pulse?: boolean }
  | {
      k: "circle";
      cx: number;
      cy: number;
      r: number;
      fill?: GlyphInk;
      stroke?: GlyphInk;
      sw?: number;
      op?: number;
      /** Stroke dash: [drawn length, gap]. */
      dash?: [number, number];
      /** Rotation in degrees about the centre (a ring's arc starts at 12 o'clock with -90). */
      rot?: number;
      cap?: "round" | "butt";
      pulse?: boolean;
    }
  | { k: "path"; d: string; fill?: GlyphInk; stroke?: GlyphInk; sw?: number; op?: number; cap?: "round" | "butt"; join?: "round" | "miter"; pulse?: boolean };

export interface GlyphSpec {
  /** Which glyph (tests, data-testid, the legend). */
  kind: string;
  /** Rendered size in px. */
  w: number;
  h: number;
  /** The viewBox the parts are drawn in (defaults to w × h). */
  vw: number;
  vh: number;
  parts: GlyphPart[];
  /** The exact value, read first: "+186.4%", "$48.2M", "3m ago". */
  value: string;
  /** What the value is: "Day change vs previous close". */
  label: string;
  /** The ink `current` resolves to when the host sets none (e.g. a momentum state's tone). */
  ink?: GlyphInk;
  /** The whole glyph pulses (a live state); hosts honour reduced motion. */
  pulse?: boolean;
}

/** The soft half of a two-tone glyph (the icons' ICON_SECONDARY_OPACITY). */
export const SOFT = 0.4;

/** The accessible name of a glyph: label, then the exact value. */
export const glyphAria = (g: Pick<GlyphSpec, "label" | "value">): string => `${g.label}: ${g.value}`;

const spec = (kind: string, w: number, h: number, parts: GlyphPart[], value: string, label: string, extra: Partial<GlyphSpec> = {}): GlyphSpec => ({ kind, w, h, vw: w, vh: h, parts, value, label, ...extra });

const r2 = (n: number) => Math.round(n * 100) / 100;

// ---------------------------------------------------------------------------------------- formats

/** "+186.4%", "−18.4%", "0.0%" (a true minus sign). */
export function glyphPct(p: number, digits = 1): string {
  const s = Math.abs(p).toFixed(digits);
  const zero = Number(s) === 0;
  return `${zero ? "" : p > 0 ? "+" : "−"}${s}%`;
}

/** "$48.2M", "$640K", "$1.2B". */
export function compactDollars(v: number): string {
  if (!Number.isFinite(v) || v < 0) return "—";
  if (v >= 1e9) return `$${(v / 1e9).toFixed(1)}B`;
  if (v >= 1e6) return `$${(v / 1e6).toFixed(1)}M`;
  return `$${Math.round(v / 1e3)}K`;
}

/** "just now" under a minute, else "3m ago", "1h 05m ago". */
export function agoText(ms: number): string {
  const m = Math.floor(Math.max(0, ms) / 60_000);
  if (m < 1) return "just now";
  if (m < 60) return `${m}m ago`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m ago`;
}

/** A price in the rows' style: four places under $1, two above. */
export const glyphPrice = (p: number): string => (p < 1 ? p.toFixed(4) : p.toFixed(2));

// ---------------------------------------------------------------------------------------- Δ day change

/** The Δ bar's half width in viewBox units: the longest an arm can grow. */
export const CHANGE_BAR_ARM = 26;
/** Past this the bar is full and a caret says "more" (owner decision 5: log scale). */
export const CHANGE_BAR_CAP_PCT = 300;

/**
 * The Δ bar's arm length for a day change of `pct` %: logarithmic (owner, 2026-12-06), so +5 % and
 * +300 % both read and +20 % vs +180 % still rank by eye down a list. ln(1 + |p|/2) / ln(151) of
 * the arm, at least 1.5 (a sliver still shows a side), the whole arm at ±300 %.
 */
export function changeBarLength(pct: number): number {
  if (!Number.isFinite(pct)) return 0;
  const a = Math.abs(pct);
  const raw = (CHANGE_BAR_ARM * Math.log(1 + a / 2)) / Math.log(1 + CHANGE_BAR_CAP_PCT / 2);
  return r2(Math.min(CHANGE_BAR_ARM, Math.max(1.5, raw)));
}

/**
 * Δ day change: a diverging bar from a centre tick, right of centre = up, left = down (the side
 * carries the direction for colour-blind readers), green/red as a second cue only.
 */
export function changeBarGlyph(pct: number, label = "Day change vs previous close"): GlyphSpec {
  const p = Number.isFinite(pct) ? pct : 0;
  const len = changeBarLength(p);
  const ink: GlyphInk = p > 0 ? "good" : p < 0 ? "critical" : "faint";
  const y = 2;
  const h = 6;
  const r = Math.min(2, len / 2);
  const c = 28;
  const parts: GlyphPart[] = [
    { k: "rect", x: 2, y: 4.5, w: 52, h: 1, fill: "raised" },
    { k: "rect", x: 27.5, y: 0.5, w: 1, h: 9, rx: 0.5, fill: "faint" },
  ];
  if (p >= 0) parts.push({ k: "path", d: `M${c} ${y}h${r2(len - r)}a${r} ${r} 0 0 1 ${r} ${r}v${r2(h - 2 * r)}a${r} ${r} 0 0 1 -${r} ${r}h-${r2(len - r)}z`, fill: ink });
  else parts.push({ k: "path", d: `M${c} ${y}h-${r2(len - r)}a${r} ${r} 0 0 0 -${r} ${r}v${r2(h - 2 * r)}a${r} ${r} 0 0 0 ${r} ${r}h${r2(len - r)}z`, fill: ink });
  if (Math.abs(p) > CHANGE_BAR_CAP_PCT) parts.push({ k: "path", d: p > 0 ? "M55 5l2.5-3v6z" : "M1 5l-2.5-3v6z", fill: ink });
  return spec("change", 56, 10, parts, glyphPct(p), label);
}

// ---------------------------------------------------------------------------------------- $ volume

/** The $-traded pills' cut points (owner decision 6): $250K, $1M, $10M, $50M+. */
export const DOLLAR_VOLUME_STEPS = [250e3, 1e6, 10e6, 50e6] as const;

/** How many of the four pills are filled for `dollars` traded today (0–4). */
export function dollarVolumeLevel(dollars: number): number {
  if (!Number.isFinite(dollars)) return 0;
  return DOLLAR_VOLUME_STEPS.filter((s) => dollars >= s).length;
}

/** $ traded today: four stacked pills, filled from the bottom. */
export function dollarVolumeGlyph(dollars: number): GlyphSpec {
  const n = dollarVolumeLevel(dollars);
  const parts: GlyphPart[] = DOLLAR_VOLUME_STEPS.map((_, i) => ({ k: "rect", x: 0, y: r2(9.6 - i * 3.2), w: 11, h: 2.2, rx: 1.1, fill: i < n ? "dim" : "raised" }));
  return spec("dollarVolume", 11, 12, parts, compactDollars(dollars), "Dollar volume today");
}

// ---------------------------------------------------------------------------------------- time ring

const RING_R = 4.6;
const RING_C = 2 * Math.PI * RING_R;

/**
 * The time ring: the filled arc is the time LEFT in a window (freshness over an hour, NEW over 5
 * minutes, a LULD pause, an alert's expiry). `fresh` (under a minute) adds a pulsing accent centre;
 * `stale` draws it empty and slashed (a price that has not traded lately).
 */
export function timeRingGlyph(fracLeft: number, value: string, label: string, opts: { fresh?: boolean; stale?: boolean; tone?: GlyphInk } = {}): GlyphSpec {
  const f = Math.max(0, Math.min(1, Number.isFinite(fracLeft) ? fracLeft : 0));
  const parts: GlyphPart[] = [{ k: "circle", cx: 6, cy: 6, r: RING_R, stroke: "raised", sw: 2 }];
  if (!opts.stale && f > 0) parts.push({ k: "circle", cx: 6, cy: 6, r: RING_R, stroke: opts.tone ?? "dim", sw: 2, dash: [r2(f * RING_C), r2(RING_C)], rot: -90, cap: f < 1 ? "round" : "butt" });
  if (opts.fresh) parts.push({ k: "circle", cx: 6, cy: 6, r: 1.6, fill: "accent", pulse: true });
  if (opts.stale) parts.push({ k: "path", d: "M3.5 8.5 8.5 3.5", stroke: "faint", sw: 1.4, cap: "round" });
  return spec(opts.stale ? "stale" : "ring", 12, 12, parts, value, label);
}

/** An hour: how long a flag's ring takes to empty. */
export const AGE_RING_MS = 60 * 60_000;

/** An age as a time ring over `windowMs` (an hour by default); under a minute it is fresh. */
export function ageRingGlyph(ageMs: number, label: string, windowMs = AGE_RING_MS): GlyphSpec {
  const a = Math.max(0, Number.isFinite(ageMs) ? ageMs : 0);
  return timeRingGlyph(1 - a / windowMs, agoText(a), label, { fresh: a < 60_000 });
}

/** "NEW" on the Ross Panel lasts this long: the ring drains over it. */
export const ROSS_NEW_MS = 5 * 60_000;

// ---------------------------------------------------------------------------------------- momentum

export type MomentumKind = "watching" | "building" | "breaking_out" | "running" | "pullback" | "fading" | "halted";

const MOMENTUM: Record<MomentumKind, { name: string; ink: GlyphInk; pulse?: boolean; parts: GlyphPart[] }> = {
  breaking_out: {
    name: "Breaking out",
    ink: "accent",
    pulse: true,
    parts: [
      { k: "path", d: "M1 9.5h14", stroke: "current", sw: 1.4, op: SOFT, cap: "round" },
      { k: "path", d: "M8 13V2.5M4.8 5.6 8 2.4l3.2 3.2", stroke: "current", sw: 1.7, cap: "round", join: "round" },
    ],
  },
  running: {
    name: "Running",
    ink: "accent",
    parts: [
      { k: "path", d: "M3.5 8 8 3.5 12.5 8", stroke: "current", sw: 1.7, op: SOFT, cap: "round", join: "round" },
      { k: "path", d: "M3.5 12.5 8 8l4.5 4.5", stroke: "current", sw: 1.7, cap: "round", join: "round" },
    ],
  },
  building: {
    name: "Building",
    ink: "warning",
    parts: [
      { k: "path", d: "M1.5 12.5h13L14.5 4z", fill: "current", op: SOFT },
      { k: "path", d: "M1.5 12.5h13V4", stroke: "current", sw: 1.7, cap: "round", join: "round" },
    ],
  },
  pullback: {
    name: "Pullback",
    ink: "dim",
    parts: [
      { k: "path", d: "M1.5 4 6 10l3-3", stroke: "current", sw: 1.7, cap: "round", join: "round" },
      { k: "path", d: "M9 7l5 5", stroke: "current", sw: 1.7, op: SOFT, cap: "round" },
    ],
  },
  watching: {
    name: "Watching",
    ink: "faint",
    parts: [
      { k: "path", d: "M1.5 8h9", stroke: "current", sw: 1.7, op: SOFT, cap: "round" },
      { k: "circle", cx: 12.5, cy: 8, r: 2, fill: "current" },
    ],
  },
  fading: {
    name: "Fading",
    ink: "faint",
    parts: [
      { k: "path", d: "M3.5 3.5 8 8l4.5-4.5", stroke: "current", sw: 1.7, op: SOFT, cap: "round", join: "round" },
      { k: "path", d: "M3.5 8 8 12.5 12.5 8", stroke: "current", sw: 1.7, cap: "round", join: "round" },
    ],
  },
  halted: {
    name: "Halted",
    ink: "warning",
    parts: [
      { k: "rect", x: 4, y: 3, w: 2.6, h: 10, rx: 1, fill: "current" },
      { k: "rect", x: 9.4, y: 3, w: 2.6, h: 10, rx: 1, fill: "current", op: SOFT },
    ],
  },
};

export const MOMENTUM_KINDS = Object.keys(MOMENTUM) as MomentumKind[];

/**
 * A Runners row's momentum state as one shape per state (owner decision 4: the shapes replace the
 * word everywhere). Breaking out pierces a line (and pulses), Running is stacked chevrons,
 * Building a wedge filling, Pullback a dip, Watching a dot on a line, Fading falling chevrons,
 * Halted the pause bars. Colour only where the app already spends it (accent for the two strong
 * states, amber for building and halted); the shape alone tells them apart. `detail` (since when,
 * provisional, the pullback depth) follows the name in the label.
 */
export function momentumGlyph(state: string | null | undefined, detail = ""): GlyphSpec {
  const k: MomentumKind = state && state in MOMENTUM ? (state as MomentumKind) : "watching";
  const m = MOMENTUM[k];
  return { kind: `momentum-${k}`, w: 14, h: 14, vw: 16, vh: 16, parts: m.parts, value: m.name, label: detail ? `Momentum · ${detail}` : "Momentum", ink: m.ink, ...(m.pulse ? { pulse: true } : {}) };
}

// ---------------------------------------------------------------------------------------- outcome race

/** Where a move of `pct` lands on the race: entry at 10, stop arm to −5 % at 0, target arm to +30 % at 30. */
export function raceX(pct: number): number {
  const p = Number.isFinite(pct) ? pct : 0;
  return r2(10 + (p >= 0 ? Math.min(p, 30) * (20 / 30) : Math.max(p, -5) * 2));
}

/**
 * A RESOLVED outcome (owner decision 8: no pending state, as today): the entry tick, the stop arm
 * to the left (−5 %), the target arm to the right with ticks at +10 and +20 (+30 at the end). The
 * end reached is filled with a dot. `reached` is the % the outcome stands for (+30 for "+30% before
 * −5%", −5 for "−5% first", the max gain for a Runners flag), `tone` its existing colour; `value` is
 * the outcome tag's own wording.
 */
export function outcomeRaceGlyph(reached: number, tone: "good" | "loss" | "muted" | "dim" | "text", value: string): GlyphSpec {
  const ink: GlyphInk = tone === "good" ? "good" : tone === "loss" ? "critical" : tone === "text" ? "text" : tone === "muted" ? "dim" : "faint";
  const x = raceX(reached);
  const parts: GlyphPart[] = [
    { k: "rect", x: 0, y: 4.5, w: 30, h: 1, fill: "raised" },
    { k: "rect", x: raceX(10) - 0.5, y: 3, w: 1, h: 4, fill: "faint", op: 0.7 },
    { k: "rect", x: raceX(20) - 0.5, y: 3, w: 1, h: 4, fill: "faint", op: 0.7 },
    { k: "rect", x: 9.5, y: 1, w: 1, h: 8, rx: 0.5, fill: "faint" },
  ];
  if (Math.abs(x - 10) > 0.01) parts.push({ k: "rect", x: Math.min(10, x), y: 4, w: r2(Math.abs(x - 10)), h: 2, rx: 1, fill: ink });
  parts.push({ k: "circle", cx: x, cy: 5, r: 3, fill: ink, stroke: "row", sw: 1.5 });
  return spec("race", 32, 10, parts, value, "Outcome since the flag (strict)");
}

// ---------------------------------------------------------------------------------------- Runners record

/** Past this many flags the strip stops growing (the count is in the value). */
export const RECORD_MAX_DOTS = 20;

/** The Runners record: one dot per flag today, filled (good) where it rocketed. */
export function recordGlyph(hits: number, flags: number, detail = ""): GlyphSpec | null {
  if (!Number.isFinite(flags) || flags <= 0) return null;
  const n = Math.min(RECORD_MAX_DOTS, Math.round(flags));
  const h = Math.max(0, Math.min(n, Math.round(flags > RECORD_MAX_DOTS ? (hits / flags) * n : hits)));
  const parts: GlyphPart[] = Array.from({ length: n }, (_, i) => ({ k: "circle", cx: i * 7 + 2.5, cy: 2.5, r: 2.5, fill: i < h ? "good" : "raised" }));
  return spec("record", n * 7 - 2, 5, parts, `${hits} of ${flags} rocketed today`, detail || "Runners record");
}

// ---------------------------------------------------------------------------------------- burst progress

/**
 * The research's typical burst follow-through (Runners Bursts, $0.15–$25): +18 % max within 30
 * minutes (median). A published research constant, the same one the Bursts heading always quoted;
 * not a per-stock baseline, so it lives with the glyph rather than on the wire.
 */
export const BURST_TYPICAL_MAX_PCT = 18;
export const BURST_RESEARCH_LINE = "Research ($0.15–$25): +18% max in 30 min (median), 1 in 3 reach +20% before −5%";

/** Fraction of the typical move a burst has made since its alert (0–1). */
export const burstProgress = (movePct: number, typical = BURST_TYPICAL_MAX_PCT): number => Math.max(0, Math.min(1, Number.isFinite(movePct) ? movePct / typical : 0));

/** Move since the alert against the typical: filled to the move, the end tick is the typical. */
export function moveVsTypicalGlyph(movePct: number, typical = BURST_TYPICAL_MAX_PCT): GlyphSpec {
  const f = burstProgress(movePct, typical);
  return spec(
    "progress",
    36,
    6,
    [
      { k: "rect", x: 0, y: 2, w: 36, h: 2, rx: 1, fill: "raised" },
      { k: "rect", x: 0, y: 1, w: r2(Math.max(2, f * 34)), h: 4, rx: 2, fill: "dim" },
      { k: "rect", x: 34.5, y: 0, w: 1.5, h: 6, rx: 0.75, fill: "faint" },
    ],
    `${glyphPct(movePct)} since the alert`,
    `Typical: +${typical}% max in 30 min (median); 1 in 3 reach +20% before −5%`,
  );
}

// ---------------------------------------------------------------------------------------- Halt watcher

/** 1–3 chevrons by points per second: under 0.5 one, under 1.2 two, else three. */
export function riseChevrons(points: number, secs: number): 1 | 2 | 3 {
  const speed = secs > 0 && Number.isFinite(points) ? Math.abs(points) / secs : 0;
  return speed < 0.5 ? 1 : speed < 1.2 ? 2 : 3;
}

/** Pressure rise: chevrons pointing the side's way (up = buying toward limit-up, down = selling). */
export function pressureRiseGlyph(points: number, secs: number, side: "bull" | "bear"): GlyphSpec {
  const n = riseChevrons(points, secs);
  const ink: GlyphInk = side === "bear" ? "critical" : "good";
  const parts: GlyphPart[] = [0, 1, 2].map((i) => {
    const y = r2(side === "bear" ? 2 + i * 4.2 : 12 - i * 4.2);
    return { k: "path", d: side === "bear" ? `M2 ${y}l4 3.2 4-3.2` : `M2 ${y}l4-3.2 4 3.2`, stroke: i < n ? ink : "raised", sw: 1.8, cap: "round", join: "round" };
  });
  const pts = Math.round(points);
  return spec("rise", 12, 16, parts, `${pts >= 0 ? "+" : "−"}${Math.abs(pts)} in ${secs}s`, `${side === "bear" ? "Selling" : "Buying"} pressure rise`);
}

/** The LULD gauge's gap: 0 at the band, log over 0–5 % away, full past it. */
export function bandGap(toBandPct: number): number {
  const t = Math.max(0, Number.isFinite(toBandPct) ? toBandPct : 0);
  return t < 0.005 ? 0 : r2(Math.min(1, Math.log(1 + t) / Math.log(6)));
}

/**
 * LULD proximity: a vertical gauge with the band as a wall (top = limit-up, bottom = limit-down)
 * and the price as a dot closing in; touching (pulsing) = at the band. `detail` carries the band
 * price and the time to it at this pace.
 */
export function luldBandGlyph(toBandPct: number, side: "bull" | "bear", detail: string): GlyphSpec {
  const ink: GlyphInk = side === "bear" ? "critical" : "good";
  const d = bandGap(toBandPct);
  const gap = 2.5 + d * 9;
  const at = d === 0;
  return spec(
    "band",
    10,
    16,
    [
      { k: "rect", x: 4.5, y: 1, w: 1, h: 14, fill: "raised" },
      { k: "rect", x: 0, y: side === "bear" ? 14 : 0, w: 10, h: 2, rx: 1, fill: ink },
      { k: "circle", cx: 5, cy: r2(side === "bear" ? 14 - gap - 1 : gap + 3), r: 2.6, fill: "text", ...(at ? { pulse: true } : {}) },
    ],
    at ? "at the band" : `${toBandPct.toFixed(1)}% to go`,
    detail,
  );
}

/** Halted: the pause bars on the warning chip (the word is the value and the accessible name). */
export function haltedGlyph(value: string, label: string): GlyphSpec {
  return spec(
    "halted",
    16,
    13,
    [
      { k: "rect", x: 0, y: 0, w: 16, h: 13, rx: 3, fill: "warning" },
      { k: "rect", x: 4, y: 2, w: 2.6, h: 9, rx: 1, fill: "bg" },
      { k: "rect", x: 9.4, y: 2, w: 2.6, h: 9, rx: 1, fill: "bg" },
    ],
    value,
    label,
  );
}

// ---------------------------------------------------------------------------------------- shelves and stages

export type ShelfState = "in" | "held" | "lost";

/** The volume shelf: the zone icon with its state, in it (plain), held (✓) or lost (✗). */
export function shelfGlyph(state: ShelfState, value: string, label: string): GlyphSpec {
  const parts: GlyphPart[] = [
    { k: "path", d: "M1 8.5h11v3a1 1 0 0 1-1 1H2a1 1 0 0 1-1-1z", fill: "good", op: SOFT },
    { k: "path", d: "M1 2 4 5.5l2-2 2.6 4", stroke: "dim", sw: 1.5, cap: "round", join: "round" },
  ];
  if (state === "held") parts.push({ k: "path", d: "M9.5 3.2l1.6 1.6 3-3.2", stroke: "good", sw: 1.6, cap: "round", join: "round" });
  if (state === "lost") parts.push({ k: "path", d: "M10 1.8l3.4 3.4M13.4 1.8 10 5.2", stroke: "critical", sw: 1.6, cap: "round" });
  return spec(`shelf-${state}`, 17, 14, parts, value, label);
}

export type StageGlyphKind = "forming" | "armed" | "near" | "crossing" | "triggered" | "invalidated";

/** The setup stage icon (RowMarks' StageIcon, unchanged): drawn in `current` (the stage's tone). */
export function stageGlyph(stage: StageGlyphKind, value: string, label: string): GlyphSpec {
  const parts: GlyphPart[] =
    stage === "forming"
      ? [{ k: "circle", cx: 6, cy: 6, r: 2.5, stroke: "current", sw: 1.5 }]
      : stage === "armed"
        ? [{ k: "circle", cx: 6, cy: 6, r: 4.2, stroke: "current", sw: 1.5 }]
        : stage === "near"
          ? [
              { k: "circle", cx: 6, cy: 6, r: 4.2, fill: "current", op: 0.35 },
              { k: "circle", cx: 6, cy: 6, r: 4.2, stroke: "current", sw: 1.5 },
            ]
          : stage === "crossing" || stage === "triggered"
            ? [
                { k: "path", d: "M6 1.5 10.5 10h-9z", fill: "current", op: stage === "crossing" ? 1 : 0.4 },
                { k: "path", d: "M6 1.5 10.5 10h-9z", stroke: "current", sw: 1.5, join: "round" },
              ]
            : [{ k: "path", d: "M3 3l6 6M9 3 3 9", stroke: "current", sw: 1.5, cap: "round" }];
  return spec(`stage-${stage}`, 12, 12, parts, value, label);
}

// ---------------------------------------------------------------------------------------- Signals

const FAMILY: Record<string, { name: string; parts: GlyphPart[] }> = {
  momentum_building: { name: "Momentum building", parts: [{ k: "path", d: "M1.5 13h3.5V9.5h3.5V6h3.5V2.5h2.5", stroke: "current", sw: 1.6, cap: "round", join: "round" }] },
  upward_acceleration: {
    name: "Upward acceleration",
    parts: [
      { k: "path", d: "M1.5 13C7 13 11 10 14.5 2.5", stroke: "current", sw: 1.6, cap: "round" },
      { k: "path", d: "M1.5 13h13", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
    ],
  },
  ignition: {
    name: "Ignition",
    parts: [
      { k: "path", d: "M8 1.5v4M8 10.5v4M1.5 8h4M10.5 8h4", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
      { k: "circle", cx: 8, cy: 8, r: 2, fill: "current" },
    ],
  },
  expansion: {
    name: "Bullish expansion",
    parts: [
      { k: "path", d: "M1.5 9 14.5 2.5M1.5 9 14.5 14", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
      { k: "path", d: "M1.5 9h13", stroke: "current", sw: 1.6, cap: "round" },
    ],
  },
  micro_pullback: { name: "Micro-pullback", parts: [{ k: "path", d: "M1.5 13 7 4.5l2 3.5 5.5-6", stroke: "current", sw: 1.6, cap: "round", join: "round" }] },
  range_breakout: {
    name: "Range breakout",
    parts: [
      { k: "rect", x: 1.5, y: 7, w: 9, h: 6.5, rx: 1, fill: "current", op: SOFT },
      { k: "path", d: "M7 10l7-7.5M10 2.5h4v4", stroke: "current", sw: 1.6, cap: "round", join: "round" },
    ],
  },
};

export const FAMILY_KINDS = Object.keys(FAMILY);

/** A detector family as a pictogram of the price shape it looks for; unknown families get a dot. */
export function familyGlyph(family: string): GlyphSpec {
  const f = FAMILY[family] ?? { name: family.replace(/_/g, " "), parts: [{ k: "circle", cx: 8, cy: 8, r: 2.5, fill: "current" }] };
  return { kind: `family-${family}`, w: 14, h: 14, vw: 16, vh: 16, parts: f.parts, value: f.name, label: "Detector family", ink: "dim" };
}

// ---------------------------------------------------------------------------------------- Alerts

/** An alert rule: a level crossed upward or downward. */
export function crossRuleGlyph(dir: "above" | "below"): GlyphSpec {
  const up = dir === "above";
  return {
    kind: `cross-${dir}`,
    w: 16,
    h: 16,
    vw: 16,
    vh: 16,
    parts: [
      { k: "path", d: "M1.5 8h13", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
      { k: "path", d: up ? "M8 14V2.5M4.8 5.6 8 2.4l3.2 3.2" : "M8 2v11.5M4.8 10.4 8 13.6l3.2-3.2", stroke: "current", sw: 1.6, cap: "round", join: "round" },
    ],
    value: `Price crosses ${dir}`,
    label: "Alert rule",
    ink: "dim",
  };
}

export const SESSION_NAMES = ["pre", "regular", "after"] as const;

/** Sessions watched: one pill per session (pre / regular / after, and overnight when given). */
export function sessionsGlyph(on: readonly boolean[], names: readonly string[] = SESSION_NAMES): GlyphSpec {
  const n = Math.max(1, on.length);
  const parts: GlyphPart[] = Array.from({ length: n }, (_, i) => ({ k: "rect", x: i * 9, y: 1, w: 8, h: 4, rx: 2, fill: on[i] ? "dim" : "raised" }));
  const shown = names.filter((_, i) => on[i]);
  return spec("sessions", n * 9 - 1, 6, parts, shown.length ? shown.join(", ") : "none", "Sessions watched");
}

/** Repeat: once (an arrow to a stop) or every time (a loop). */
export function repeatGlyph(once: boolean): GlyphSpec {
  return {
    kind: once ? "repeat-once" : "repeat-every",
    w: 14,
    h: 14,
    vw: 16,
    vh: 16,
    parts: once
      ? [
          { k: "path", d: "M2 8h9", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
          { k: "path", d: "M8.5 4.5 12 8l-3.5 3.5M14 3v10", stroke: "current", sw: 1.6, cap: "round", join: "round" },
        ]
      : [
          { k: "path", d: "M3 9.5a5 5 0 0 1 9-4.5", stroke: "current", sw: 1.6, cap: "round" },
          { k: "path", d: "M13 6.5a5 5 0 0 1-9 4.5", stroke: "current", sw: 1.6, op: SOFT, cap: "round" },
          { k: "path", d: "M12.5 2v3.2H9.3", stroke: "current", sw: 1.6, cap: "round", join: "round" },
        ],
    value: once ? "Once" : "Every time",
    label: "Repeat",
    ink: "dim",
  };
}

/** How far (fraction of 15 % of the level) the price still is from an alert level: 1 = at it. */
export function alertProximity(price: number, level: number, dir: "above" | "below"): number {
  if (!(price > 0) || !(level > 0)) return 0;
  const gap = dir === "above" ? level - price : price - level;
  return r2(Math.max(0, Math.min(1, 1 - gap / (level * 0.15))));
}

/** Proximity to an alert level: the trigger meter's shape, the price dot travelling to the level. */
export function proximityGlyph(price: number, level: number, dir: "above" | "below", fmt: (p: number) => string = glyphPrice): GlyphSpec {
  const f = alertProximity(price, level, dir);
  const away = price > 0 ? Math.abs(((level - price) / price) * 100) : 0;
  return spec(
    "proximity",
    48,
    8,
    [
      { k: "rect", x: 0, y: 3, w: 46, h: 2, rx: 1, fill: "raised" },
      { k: "rect", x: 0, y: 3, w: r2(f * 44), h: 2, rx: 1, fill: "dim" },
      { k: "circle", cx: r2(1 + f * 43), cy: 4, r: 3, fill: "dim" },
      { k: "rect", x: 46, y: 0, w: 2, h: 8, rx: 1, fill: "text" },
    ],
    `${fmt(price)} → ${fmt(level)}`,
    `${away.toFixed(1)}% from the level`,
  );
}

/** An alert's delivery: sent to the phone (✓), or held (amber !) with why. */
export function deliveredGlyph(ok: boolean, value: string): GlyphSpec {
  return {
    kind: ok ? "delivered" : "held",
    w: 14,
    h: 14,
    vw: 16,
    vh: 16,
    parts: [{ k: "rect", x: 4, y: 1.5, w: 8, h: 13, rx: 2, fill: "current", op: SOFT }, ok ? { k: "path", d: "M5.8 8.2l1.6 1.6 3-3.2", stroke: "current", sw: 1.6, cap: "round", join: "round" } : { k: "path", d: "M8 5v3.5M8 11v.01", stroke: "current", sw: 1.6, cap: "round" }],
    value,
    label: "Delivery",
    ink: ok ? "dim" : "warning",
  };
}

// ---------------------------------------------------------------------------------------- kept marks

/** The five pillars (kept from the lighter rows): filled = passes, ring = missing. */
export function pillarsGlyph(dots: readonly { state: "pass" | "fail" | "unknown" }[], passes: number, label: string): GlyphSpec {
  const parts: GlyphPart[] = dots.map((d, i) => (d.state === "pass" ? { k: "circle", cx: i * 10 + 3.5, cy: 3.5, r: 3.5, fill: "dim" } : { k: "circle", cx: i * 10 + 3.5, cy: 3.5, r: 2.8, stroke: "faint", sw: 1.4 }));
  return spec("pillars", Math.max(1, dots.length * 10 - 3), 7, parts, `${passes} of ${dots.length}`, label.replace(/ · \d+ of \d+( pass)?/, ""));
}

/** Relative volume (kept): three rising bars, 1 under 2×, 2 to 5×, 3 above. */
export function rvolGlyph(bars: 1 | 2 | 3, label: string): GlyphSpec {
  const v = label.replace(/^Relative volume\s*/, "");
  return spec(
    "rvol",
    13,
    12,
    [
      { k: "rect", x: 0, y: 7, w: 3, h: 5, rx: 1, fill: "dim" },
      { k: "rect", x: 5, y: 4, w: 3, h: 8, rx: 1, fill: bars >= 2 ? "dim" : "raised" },
      { k: "rect", x: 10, y: 0, w: 3, h: 12, rx: 1, fill: bars >= 3 ? "dim" : "raised" },
    ],
    v || label,
    "Relative volume",
  );
}

// ---------------------------------------------------------------------------------------- section heads

/** Hot stocks' Bull / Bear heads: up and down triangles, so the sections differ by shape too. */
export function sideTriangleGlyph(side: "bull" | "bear"): GlyphSpec {
  return spec("side", 9, 8, [{ k: "path", d: side === "bull" ? "M4.5 0 9 8H0z" : "M4.5 8 9 0H0z", fill: side === "bull" ? "good" : "critical" }], side === "bull" ? "Bull" : "Bear", "Section");
}

// ---------------------------------------------------------------------------------------- the values card

/**
 * One line of a row's values card or sheet: its glyph, or one of the app's icons (chart-core
 * icons.ts: flame, news, a Runners path) in an ink, or neither for plain text such as the price;
 * then its value and label.
 */
export interface ValueLine {
  glyph: GlyphSpec | null;
  icon?: { name: string; ink: GlyphInk };
  value: string;
  label: string;
}

/** A glyph as a values line. */
export const valueLine = (g: GlyphSpec): ValueLine => ({ glyph: g, value: g.value, label: g.label });

/** The values card/sheet's lines for a row: the price first (as text), then every glyph in row order. */
export function valueLines(price: string | null, priceLabel: string, glyphs: readonly (GlyphSpec | null | undefined | false)[]): ValueLine[] {
  const out: ValueLine[] = [];
  if (price) out.push({ glyph: null, value: price, label: priceLabel });
  for (const g of glyphs) if (g) out.push(valueLine(g));
  return out;
}

// ---------------------------------------------------------------------------------------- tape and trend (Layer 2 / Layer 1)

/** Layer 2's tape mark as the server sends it (crates/server/src/tape.rs `TapeMark`). */
export interface TapeWire {
  strength: "strong" | "mixed" | "weak";
  leans: number;
  /** Share of the 30 s window's volume at or above the ask / at or below the bid (0–1). */
  at_ask: number;
  at_bid: number;
  /** Mean bid size ÷ mean ask size (top of book only), null when unknown. */
  book: number | null;
  /** Prints per second, and that against the minute before. */
  rate: number;
  rate_x: number;
  /** 1–3 chevrons. */
  speed: number;
  trades: number;
  /** Six 5 s slices, `[at ask, at bid]`, the busiest slice = 1. */
  buckets: [number, number][];
  window_s: number;
}

/** Layer 1's trend tag as the server sends it (tape.rs `TrendTag`). */
export interface TrendWire {
  ma200: number;
  /** The alert price against the 200-day average: 0.38 = 38 % above. */
  vs_ma: number;
  /** The average now against 5 sessions earlier; null with under 205 sessions. */
  slope: number | null;
  side: "with" | "against" | "mixed";
}

/** A tape mark's ink: strong reads like text, mixed dim, weak faint (never a hue: 60/30/10). */
export const TAPE_INK: Record<TapeWire["strength"], GlyphInk> = { strong: "text", mixed: "dim", weak: "faint" };

export const TAPE_WORD: Record<TapeWire["strength"], string> = { strong: "Strong", mixed: "Mixed", weak: "Weak" };

/** "68% at ask". */
export const tapeShare = (t: Pick<TapeWire, "at_ask">): string => `${Math.round(t.at_ask * 100)}% at ask`;

/** "Bid 3.2× ask" / "Ask 2.0× bid" / "Bid = ask". */
export function tapeBook(book: number | null): string | null {
  if (book === null || !Number.isFinite(book) || book <= 0) return null;
  if (Math.abs(book - 1) < 0.05) return "Bid = ask";
  return book > 1 ? `Bid ${book.toFixed(1)}× ask` : `Ask ${(1 / book).toFixed(1)}× bid`;
}

/**
 * The tape glyph (owner pick 2026-12-08, Option B): a pill whose solid share is the volume bought
 * at the ask, then 1–3 chevrons for the speed against the minute before. One ink, set by the
 * strength (strong = text, mixed = dim, weak = faint); the empty part of the pill is the same ink
 * at 40 % (two-tone, no second hue).
 */
export function tapeGlyph(t: TapeWire): GlyphSpec {
  const ink = TAPE_INK[t.strength] ?? "faint";
  const share = Math.max(0, Math.min(1, Number.isFinite(t.at_ask) ? t.at_ask : 0));
  const track = 14;
  const fill = r2(Math.max(share > 0 ? 2.5 : 0, share * track));
  const parts: GlyphPart[] = [{ k: "rect", x: 0.5, y: 2.5, w: track, h: 5, rx: 2.5, fill: "current", op: SOFT }];
  if (fill > 0) parts.push({ k: "rect", x: 0.5, y: 2.5, w: fill, h: 5, rx: 2.5, fill: "current" });
  const n = Math.max(1, Math.min(3, Math.round(t.speed || 1)));
  for (let i = 0; i < n; i++) {
    const x = 17 + i * 3.4;
    parts.push({ k: "path", d: `M${r2(x)} 2.2l2.6 2.8-2.6 2.8`, stroke: "current", sw: 1.4, cap: "round", join: "round" });
  }
  const leans = `${t.leans} of 3 lean buy`;
  return spec("tape", 27, 10, parts, `${TAPE_WORD[t.strength] ?? "Weak"} · ${tapeShare(t)}`, `Tape, ${t.window_s || 30} s before the alert · ${leans}`, { ink });
}

/**
 * The trend glyph: a dashed line for the 200-day average (tilted up or down with its slope, flat
 * without one) and a dot over it (price above) or under it (below). Dim, never a hue.
 */
export function trendGlyph(t: TrendWire): GlyphSpec {
  const tilt = t.slope === null || !Number.isFinite(t.slope) || t.slope === 0 ? 0 : t.slope > 0 ? 1 : -1;
  const above = t.vs_ma > 0;
  // The average as three dashes along one line (renderers need no dash support on paths).
  const y = (x: number) => r2(6 + tilt * 1.5 - tilt * 0.25 * (x - 1));
  const dashes = [1, 5.2, 9.4].map((x) => `M${x} ${y(x)}L${r2(x + 2.6)} ${y(x + 2.6)}`).join("");
  const parts: GlyphPart[] = [
    { k: "path", d: dashes, stroke: "current", sw: 1.3, op: SOFT, cap: "round" },
    { k: "circle", cx: 9, cy: above ? 2.2 : 8.8, r: 1.9, fill: "current" },
  ];
  const word = t.side === "with" ? "With trend" : t.side === "against" ? "Against trend" : "Mixed trend";
  return spec("trend", 14, 11, parts, `${glyphPct(t.vs_ma * 100, 0)} vs MA200`, word, { ink: "dim" });
}

/** The chart's tape histogram in small (the Help page's sample): slices of `[at ask, at bid]`, the busiest = 1. */
export function tapeHistogramGlyph(buckets: readonly (readonly [number, number])[]): GlyphSpec {
  const n = Math.max(1, buckets.length);
  const w = 24;
  const bw = w / n;
  const parts: GlyphPart[] = [{ k: "rect", x: 0, y: 6.5, w, h: 0.8, fill: "current", op: SOFT }];
  buckets.forEach(([up, down], i) => {
    const hu = r2(Math.max(0, Math.min(1, up)) * 5.5);
    const hd = r2(Math.max(0, Math.min(1, down)) * 5.5);
    const x = r2(i * bw + bw * 0.15);
    if (hu > 0) parts.push({ k: "rect", x, y: r2(6.5 - hu), w: r2(bw * 0.7), h: hu, fill: "current" });
    if (hd > 0) parts.push({ k: "rect", x, y: 7.3, w: r2(bw * 0.7), h: hd, fill: "current", op: SOFT });
  });
  return spec("tapeHistogram", w, 13, parts, "Tape before the alert", "Up: bought at the ask · down: sold at the bid", { ink: "dim" });
}
