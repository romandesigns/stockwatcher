// Each panel row's glyphs (owner, 2026-12-06, "visual, not numeric"; glyphs.ts draws them): ONE
// mapping per panel from the data a row already has (its wire row and the view model the panel
// already builds) to the glyphs it shows and the lines of its values card / sheet. The web and the
// phone both call these, so a row shows the same glyphs, in the same order, with the same exact
// values on both clients. A glyph whose data is absent is null and is not drawn (never guessed).

import {
  ageRingGlyph,
  BURST_RESEARCH_LINE,
  changeBarGlyph,
  crossRuleGlyph,
  deliveredGlyph,
  dollarVolumeGlyph,
  familyGlyph,
  glyphPrice,
  haltedGlyph,
  luldBandGlyph,
  momentumGlyph,
  moveVsTypicalGlyph,
  outcomeRaceGlyph,
  pillarsGlyph,
  pressureRiseGlyph,
  proximityGlyph,
  recordGlyph,
  repeatGlyph,
  ROSS_NEW_MS,
  rvolGlyph,
  sessionsGlyph,
  shelfGlyph,
  stageGlyph,
  tapeBook,
  tapeGlyph,
  timeRingGlyph,
  trendGlyph,
  valueLine,
  type GlyphInk,
  type GlyphSpec,
  type StageGlyphKind,
  type TapeWire,
  type TrendWire,
  type ValueLine,
} from "./glyphs.ts";
import type { DetectionGroup, DetectionRowView } from "./detection.ts";
import type { FavoriteRowView, FavoriteRowWire } from "./favorites.ts";
import { haltPause, bandLine, bandLineShort, type PressureCard } from "./pressure.ts";
import type { AlertEventWire, MoverRowWire, RossRowWire } from "./protocol.ts";
import type { RocketPanelWire, RocketRowView, RocketRowWire, RocketTone } from "./rocket.ts";
import { ROSS_NEW_NS, rossSelectionLines, type RossRowView, type RossTone } from "./ross.ts";
import type { PathKind, RowMarks, StageMark } from "./rowMarks.ts";
import type { ZoneNoteView } from "./zones.ts";

// ---------------------------------------------------------------------------------------- shared pieces

/** The app's icon (chart-core icons.ts) a Runners path shows. */
export const PATH_ICON_NAME: Record<PathKind, "pathRunner" | "pathBurst" | "pathFast" | "pathRun" | "pathRunning"> = {
  runner: "pathRunner",
  burst: "pathBurst",
  fast: "pathFast",
  run: "pathRun",
  running: "pathRunning",
};

/** A tone (Ross / Runners / Detection) as a glyph ink. */
export function toneInk(tone: RossTone | RocketTone | "loss"): GlyphInk {
  switch (tone) {
    case "good":
      return "good";
    case "critical":
    case "loss":
      return "critical";
    case "warning":
      return "warning";
    case "accent":
      return "accent";
    case "text":
      return "text";
    case "muted":
      return "dim";
    default:
      return "faint";
  }
}

/** The Runners path's age as a time ring (the "3m" text it replaces). */
export function pathRing(m: RowMarks["path"]): GlyphSpec | null {
  return m ? ageRingGlyph(m.ageMs, m.label.replace(/ \((?:just now|[^)]* ago)\)/, "")) : null;
}

/** The setup stage icon of a mark (its trigger price is in the label, no longer on the row). */
export function stageMarkGlyph(s: StageMark | null): GlyphSpec | null {
  return s ? { ...stageGlyph(s.stage, s.label.split(" · ")[0] ?? s.label, s.label.split(" · ").slice(1).join(" · ") || "Setup stage"), ink: toneInk(s.tone) } : null;
}

/** A row's kept marks as values lines, in the order the row draws them. */
export function marksValueLines(m: RowMarks | null): ValueLine[] {
  if (!m) return [];
  const out: ValueLine[] = [];
  if (m.flame?.lit) out.push({ glyph: null, icon: { name: "flame", ink: "flame" }, value: "Look now", label: m.flame.label.replace(/^Look now: /, "") });
  if (m.pillars) out.push(valueLine(pillarsGlyph(m.pillars.dots, m.pillars.passes, m.pillars.label)));
  if (m.rvol) out.push(valueLine(rvolGlyph(m.rvol.bars, m.rvol.label)));
  if (m.news) out.push({ glyph: null, icon: { name: "news", ink: m.news.dilution ? "warning" : "dim" }, value: m.news.label.replace(/^News: /, ""), label: "News today" });
  if (m.path) out.push({ glyph: pathRing(m.path), icon: { name: PATH_ICON_NAME[m.path.kind], ink: "dim" }, value: m.path.age === "now" ? "just now" : `${m.path.age} ago`, label: m.path.label });
  if (m.zone) out.push({ glyph: null, icon: { name: "demand", ink: "dim" }, value: m.zone.label.split(" · ")[0]!.replace(/^In demand zone /, ""), label: `Demand zone${m.zone.tested ? ", retested" : ""} · ${m.zone.label.split(" · ").slice(1).join(" · ")}` });
  const st = stageMarkGlyph(m.stage);
  if (st) out.push(valueLine(st));
  if (m.tail) out.push({ glyph: null, value: m.tail.label.replace(/^Last minute /, ""), label: "Last minute" });
  return out;
}

const priceLine = (price: string | null): ValueLine[] => (price ? [{ glyph: null, value: price, label: "Price" }] : []);

/** The Δ bar for a % change, or null when it is unknown. */
const delta = (pct: number | null | undefined, label?: string): GlyphSpec | null => (typeof pct === "number" && Number.isFinite(pct) ? changeBarGlyph(pct, label) : null);

const lines = (...xs: (GlyphSpec | null | undefined | false)[]): ValueLine[] => xs.filter((g): g is GlyphSpec => !!g).map(valueLine);

// ---------------------------------------------------------------------------------------- movers

export interface MoverGlyphs {
  change: GlyphSpec;
  dollarVolume: GlyphSpec;
  halted: GlyphSpec | null;
  values: ValueLine[];
}

/** A Top Gainers / Hot stocks row: Δ bar, $-traded pills, halted; then its marks. `changeWord`: "today", "in pre-market". */
export function moverRowGlyphs(r: MoverRowWire, marks: RowMarks | null, changeWord = "today"): MoverGlyphs {
  const basis = r.pcb === "split" ? "vs previous close, split-adjusted" : r.pcb === "guard" ? "vs today's first price (the close is on another share basis)" : "vs previous close";
  const change = changeBarGlyph(r.chg, `Day change ${changeWord}, ${basis}`);
  const dollarVolume = dollarVolumeGlyph(r.dv);
  const halted = r.halted ? haltedGlyph("Halted", "Trading paused") : null;
  return { change, dollarVolume, halted, values: [...priceLine(glyphPrice(r.price / 1_000_000)), ...lines(change, dollarVolume, halted), ...marksValueLines(marks)] };
}

// ---------------------------------------------------------------------------------------- Runners

/** The section heading's research note (the Bursts paragraph), as an info glyph. */
export function infoGlyph(value: string, label: string): GlyphSpec {
  return {
    kind: "info",
    w: 13,
    h: 13,
    vw: 16,
    vh: 16,
    parts: [
      { k: "circle", cx: 8, cy: 8, r: 6, fill: "current", op: 0.4 },
      { k: "path", d: "M8 7.2v4M8 4.8v.01", stroke: "current", sw: 1.5, cap: "round" },
    ],
    value,
    label,
    ink: "faint",
  };
}

/** The Bursts heading's ⓘ: what a burst is and what the research measured. */
export const burstsInfoGlyph = (): GlyphSpec => infoGlyph("Heavy buying confirmed, typically 5–9 min into a move (about halfway)", BURST_RESEARCH_LINE);

/** The header's record strip: one dot per flag today, filled where it rocketed; the strategy line in its label. */
export function rocketRecordGlyph(p: RocketPanelWire, detail: string): GlyphSpec | null {
  return recordGlyph(p.today.hits, p.today.alerts, detail);
}

/** The % an outcome reached, for the race: null while pending (owner decision 8: resolved only). */
export function rocketOutcomeReached(w: RocketRowWire, v: Pick<RocketRowView, "outcome">): number | null {
  if (!v.outcome) return null;
  if (w.kind === "burst" && w.burst) {
    const o = w.burst.outcome;
    switch (o.state) {
      case "cont30":
        return 30;
      case "cont20":
        return 20;
      case "cont10":
        return 10;
      case "stopped":
        return -5;
      case "faded":
        return Math.max(0, o.mfe ?? 0);
      default:
        return null;
    }
  }
  const o = w.outcome;
  if (o.state === "pending") return null;
  if (v.outcome.label.startsWith("ran later")) return Math.max(0, o.gain_2h ?? 0);
  return Math.max(0, o.gain ?? 0);
}

export interface RocketGlyphs {
  change: GlyphSpec | null;
  fresh: GlyphSpec | null;
  halted: GlyphSpec | null;
  /** A burst's move since the alert against the typical; null on other rows. */
  progress: GlyphSpec | null;
  shelf: GlyphSpec | null;
  momentum: GlyphSpec;
  race: GlyphSpec | null;
  /** Layer 2's tape mark and Layer 1's trend tag (tape.rs), null when the row has none. */
  tape: GlyphSpec | null;
  trend: GlyphSpec | null;
  values: ValueLine[];
}

/** The tape mark's exact numbers for the values card / sheet: the glyph's line, then each read. */
export function tapeValueLines(t: TapeWire | null | undefined): ValueLine[] {
  if (!t) return [];
  const out: ValueLine[] = [valueLine(tapeGlyph(t))];
  out.push({ glyph: null, value: `${Math.round(t.at_ask * 100)}% at ask · ${Math.round(t.at_bid * 100)}% at bid`, label: "Volume vs the best bid and ask" });
  const book = tapeBook(t.book);
  if (book) out.push({ glyph: null, value: book, label: "Size at the best bid and ask (top of book only)" });
  out.push({ glyph: null, value: `${t.rate.toFixed(1)}/s · ${t.rate_x.toFixed(1)}×`, label: "Trades per second vs the minute before" });
  return out;
}

/** The trend tag's exact numbers: the glyph's line, then the average and its slope. */
export function trendValueLines(t: TrendWire | null | undefined): ValueLine[] {
  if (!t) return [];
  const g = trendGlyph(t);
  const slope = t.slope === null ? "slope unknown" : `${t.slope > 0 ? "rising" : t.slope < 0 ? "falling" : "flat"} ${Math.abs(t.slope * 100).toFixed(1)}% in 5 days`;
  return [valueLine(g), { glyph: null, value: `MA200 ${glyphPrice(t.ma200)}`, label: `200-day average, ${slope}` }];
}

/** The volume-shelf note as the shelf glyph (its sentence line is gone). */
export function shelfNoteGlyph(n: ZoneNoteView | null | undefined): GlyphSpec | null {
  if (!n) return null;
  if (n.state === "in_shelf") return shelfGlyph("in", n.label.replace(/^In volume shelf /, ""), `Volume shelf: price is in it${n.baseRate ? ` · ${n.baseRate}` : ""}`);
  return shelfGlyph(n.state, n.state === "held" ? "Held" : "Lost", n.state === "held" ? "Volume shelf: price came back in and held" : "Volume shelf: price fell through it");
}

/** A Runners row (flag, burst, running, run, fast). */
export function rocketRowGlyphs(w: RocketRowWire, v: RocketRowView, marks: RowMarks | null): RocketGlyphs {
  const pc = w.pc ?? w.prev_close ?? null;
  const change = w.last !== null && pc ? delta((w.last / pc - 1) * 100) : null;
  const fresh = v.fresh ? timeRingGlyph(1, "just now", "Flagged under a minute ago", { fresh: true }) : null;
  const halted = v.halted ? haltedGlyph("Halted", "Trading paused") : null;
  const progress = v.burst && typeof w.from_flag_pct === "number" ? moveVsTypicalGlyph(w.from_flag_pct) : null;
  const shelf = shelfNoteGlyph(v.zone ?? null);
  const m = v.momentum;
  const detail = [v.burst?.live ? [v.burst.headline, v.burst.since, v.burst.move].filter(Boolean).join(" · ") : "", m.since, m.provisional ? "provisional" : "", m.note].filter(Boolean).join(" · ");
  const momentum = momentumGlyph(m.state, detail);
  const reached = rocketOutcomeReached(w, v);
  const race = reached !== null && v.outcome ? outcomeRaceGlyph(reached, v.outcome.tone === "loss" ? "loss" : v.outcome.tone === "good" ? "good" : v.outcome.tone === "text" ? "text" : v.outcome.tone === "muted" ? "muted" : "dim", v.outcome.label) : null;
  const kept = marksValueLines(marks);
  // The stage after the momentum and outcome, as the row draws it.
  const stageAt = kept.findIndex((l) => l.glyph?.kind.startsWith("stage-"));
  const head = stageAt < 0 ? kept : kept.slice(0, stageAt);
  const tail = stageAt < 0 ? [] : kept.slice(stageAt);
  const tape = w.tape ? tapeGlyph(w.tape) : null;
  const trend = w.trend ? trendGlyph(w.trend) : null;
  return {
    change,
    fresh,
    halted,
    progress,
    shelf,
    momentum,
    race,
    tape,
    trend,
    values: [...priceLine(w.last !== null ? glyphPrice(w.last) : null), ...lines(change, fresh, halted), ...head, ...lines(progress, shelf, momentum, race), ...tail, ...tapeValueLines(w.tape), ...trendValueLines(w.trend)],
  };
}

// ---------------------------------------------------------------------------------------- Halt watcher

/** The gauge's reading as a values line (the number is off the ring: owner decision 7). */
export function haltRiskLine(c: PressureCard): ValueLine {
  return { glyph: null, value: `${Math.round(c.risk)} of 100`, label: `${c.side === "bear" ? "Limit-down" : "Limit-up"} halt risk${c.halt ? " (frozen at the halt)" : ""}` };
}

export interface HaltGlyphs {
  change: GlyphSpec | null;
  rise: GlyphSpec | null;
  band: GlyphSpec | null;
  halted: GlyphSpec | null;
  /** A LULD pause draining over its 5 minutes, empty once extended; null for another halt (no expected end), one the closing auction will reopen, or without a clock. */
  pause: GlyphSpec | null;
  /**
   * The order line, always on the row (owner, 2026-12-06, kept from 2026-11-03: the band is the
   * price to place an order at ahead of the halt): "Upper band $3.63 · ~2 min at this pace", and
   * "↑ $3.63 · ~2 min" for a narrow row. Just the band while halted or without a countdown.
   */
  bandText: { long: string; short: string };
  values: ValueLine[];
}

/**
 * A Halt watcher row. `nowMs` is the board's market clock (the pause ring's fill); `formatTime`
 * renders epoch ms as ET HH:MM; `formatPrice` the band as an order price.
 */
export function haltRowGlyphs(c: PressureCard, nowMs: number | null, formatTime: (ms: number) => string, formatPrice: (p: number) => string): HaltGlyphs {
  const change = delta(c.changePct);
  const bandText = { long: bandLine(c, formatPrice), short: bandLineShort(c, formatPrice) };
  if (c.halt) {
    const { luld, reopenAt, extended } = haltPause(c.halt);
    const halted = haltedGlyph(`Halted ${formatTime(c.halt.start)}`, luld ? "LULD pause" : `Trading halt${c.halt.reason ? ` (${c.halt.reason})` : ""}`);
    // An extended pause keeps its ring, empty: its five minutes are gone and no new time is known.
    const pause =
      nowMs === null
        ? null
        : reopenAt !== null
          ? timeRingGlyph((reopenAt - nowMs) / (reopenAt - c.halt.start), `reopens ~${formatTime(reopenAt)}`, "Time left in the pause (a pause can be extended)", { tone: "warning" })
          : extended
            ? timeRingGlyph(0, "extended", "The pause ran past its five minutes; no reopening time yet", { tone: "warning" })
            : null;
    return { change, rise: null, band: null, halted, pause, bandText, values: [haltRiskLine(c), ...lines(change, halted, pause), { glyph: null, value: bandText.long, label: "As of the halt" }] };
  }
  const rise = pressureRiseGlyph(c.rise, c.riseSecs, c.side);
  const band = luldBandGlyph(c.toBand, c.side, bandLine(c, formatPrice));
  const share = Math.round((c.side === "bear" ? 1 - c.buyShare : c.buyShare) * 100);
  const flow: ValueLine = { glyph: null, value: `${share}% ${c.side === "bear" ? "on downticks" : "on upticks"}`, label: `pressure ${Math.round(c.pressure)} · ${c.pace.toFixed(1)}× its pace this session` };
  return { change, rise, band, halted: null, pause: null, bandText, values: [haltRiskLine(c), ...lines(rise, band), flow, ...priceLine(formatPrice(c.price)), ...lines(change)] };
}

// ---------------------------------------------------------------------------------------- Ross Panel

export interface RossGlyphs {
  change: GlyphSpec | null;
  /** NEW: a ring draining over its 5 minutes (the accent badge it replaces). */
  isNew: GlyphSpec | null;
  halted: GlyphSpec | null;
  values: ValueLine[];
}

/** A Ross member. `cutoffNs` is the panel's cutoff (the NEW window's clock). */
export function rossRowGlyphs(w: RossRowWire, v: RossRowView, marks: RowMarks | null, cutoffNs: number): RossGlyphs {
  const change = delta(w.gain_bp !== null ? w.gain_bp / 100 : null, "Day gain vs previous close");
  const admitted = w.membership.episodes.at(-1)?.admitted_at;
  const ageNs = admitted !== undefined ? cutoffNs - admitted : null;
  const isNew = v.badge?.label === "NEW" && ageNs !== null ? timeRingGlyph(1 - ageNs / ROSS_NEW_NS, `joined ${Math.max(0, Math.floor(ageNs / 60e9))}m ago`, `New on the watchlist (NEW for ${ROSS_NEW_MS / 60_000} min)`) : null;
  const halted = v.badge?.label === "HALTED" ? haltedGlyph("Halted", "Trading paused") : null;
  return { change, isNew, halted, values: [...priceLine(v.price !== "—" ? v.price : null), ...lines(change, isNew, halted), ...marksValueLines(marks ? { ...marks, rvol: null } : null), ...rossSelectionLines(w, cutoffNs).map((line) => ({ glyph: null, ...line }))] };
}

/** The Ross row's detection link: family + stage glyphs (the line stays a button). */
export function detectionLinkGlyphs(family: string, stateLabel: string, stage: StageGlyphKind): { family: GlyphSpec; stage: GlyphSpec } {
  return { family: familyGlyph(family), stage: stageGlyph(stage, stateLabel, "Detection stage") };
}

// ---------------------------------------------------------------------------------------- Signals

const DETECTION_STAGE: Record<DetectionRowView["stage"], StageGlyphKind> = {
  crossing: "crossing",
  near: "near",
  triggered: "triggered",
  forming: "forming",
  failed: "invalidated",
  other: "armed",
};

/** A detection stage as the stage icon it shows. */
export const detectionStageGlyphKind = (stage: DetectionRowView["stage"]): StageGlyphKind => DETECTION_STAGE[stage];

export interface SignalGlyphs {
  change: GlyphSpec | null;
  ross: GlyphSpec | null;
  news: boolean;
  family: GlyphSpec;
  stage: GlyphSpec;
  age: GlyphSpec;
  values: ValueLine[];
}

/** The Ross membership dot on a Signals row. */
export const rossDotGlyph = (): GlyphSpec => ({ kind: "ross", w: 6, h: 6, vw: 6, vh: 6, parts: [{ k: "circle", cx: 3, cy: 3, r: 3, fill: "accent", op: 0.7 }], value: "On the Ross Panel", label: "Five-pillar watchlist" });

/** A Signals row. `nowNs` is the snapshot's clock (the age ring). */
export function signalRowGlyphs(g: DetectionGroup, v: DetectionRowView, nowNs: number): SignalGlyphs {
  const e = g.selected;
  const change = delta(e.gain_bp !== null ? e.gain_bp / 100 : null, "Day gain vs previous close");
  const ross = v.ross ? rossDotGlyph() : null;
  const family = familyGlyph(e.family);
  const stage = { ...stageGlyph(DETECTION_STAGE[v.stage], v.label, v.note || "Setup stage"), ink: toneInk(v.tone), ...(v.pulse ? { pulse: true } : {}) };
  const age = ageRingGlyph(Math.max(0, (nowNs - g.lastMaterialAt) / 1_000_000), "Last change");
  const news: ValueLine[] = v.news ? [{ glyph: null, icon: { name: "news", ink: "dim" }, value: "Qualifying news", label: "News today" }] : [];
  const meter: ValueLine[] = v.meter !== null ? [{ glyph: null, value: `${Math.round(v.meter * 100)}% of the way`, label: "Price between the pullback low and the trigger" }] : [];
  return { change, ross, news: v.news, family, stage, age, values: [...priceLine(v.price !== "—" ? v.price : null), ...lines(change, ross), ...news, ...lines(age, family, stage), ...meter] };
}

// ---------------------------------------------------------------------------------------- Favorites

export interface FavoriteGlyphs {
  change: GlyphSpec | null;
  halted: GlyphSpec | null;
  stale: GlyphSpec | null;
  values: ValueLine[];
}

/** A favorite (its day-line facts, volume, distance from the high and premarket high, go in the values too). */
export function favoriteRowGlyphs(w: FavoriteRowWire | null, v: FavoriteRowView | null, marks: RowMarks | null): FavoriteGlyphs {
  const price = typeof w?.price === "number" ? w.price : null;
  const base = w ? (w.pc ?? w.prev_close ?? w.ref ?? null) : null;
  const change = price !== null && base ? delta((price / base - 1) * 100) : null;
  const halted = v?.halted ? haltedGlyph("Halted", "Trading paused") : null;
  const stale = v?.stale ? timeRingGlyph(0, v.stale, "Price is stale", { stale: true }) : null;
  const facts: ValueLine[] = [];
  if (v?.volume) facts.push({ glyph: null, value: v.volume, label: "Shares today" });
  if (v?.fromHigh) facts.push({ glyph: null, value: v.fromHigh, label: "From the day's high" });
  if (v?.pmHigh) facts.push({ glyph: null, value: v.pmHigh.replace(/^PM high /, ""), label: "Premarket high" });
  return { change, halted, stale, values: [...priceLine(v && !v.empty ? v.price : null), ...lines(change, halted), ...facts, ...marksValueLines(marks), ...lines(stale)] };
}

// ---------------------------------------------------------------------------------------- Alerts

/** What the alert row needs of a rule (app-state AlertRule, kept structural so shared does not depend on app-state). */
export interface AlertRuleLike {
  rule: { kind: string; dir?: string; price?: number };
  fire: "once" | "every";
  sessions: readonly string[];
  expiresAt: number | null;
  editedAt: number;
  createdAt: number;
}

export interface AlertGlyphs {
  /** A price rule's direction (others keep their text). */
  cross: GlyphSpec | null;
  /** The level as typed, stays text. */
  level: string | null;
  proximity: GlyphSpec | null;
  repeat: GlyphSpec;
  sessions: GlyphSpec;
  expiry: GlyphSpec | null;
  values: ValueLine[];
}

const ALL_SESSIONS = ["pre", "regular", "after", "overnight"] as const;

/**
 * An alert row. `price` is the symbol's live price when the page has one (proximity is drawn only
 * then); `expiryText` the existing "expires Fri" wording; `nowMs` the clock.
 */
export function alertRowGlyphs(r: AlertRuleLike, nowMs: number, expiryText: string | null, price: number | null = null): AlertGlyphs {
  const dir = r.rule.kind === "price" && (r.rule.dir === "above" || r.rule.dir === "below") ? r.rule.dir : null;
  const cross = dir ? crossRuleGlyph(dir) : null;
  const level = dir && typeof r.rule.price === "number" ? glyphPrice(r.rule.price) : null;
  const proximity = dir && typeof r.rule.price === "number" && price !== null && price > 0 ? proximityGlyph(price, r.rule.price, dir) : null;
  const repeat = repeatGlyph(r.fire === "once");
  const withOvernight = r.sessions.includes("overnight");
  const names = withOvernight ? ALL_SESSIONS : ALL_SESSIONS.slice(0, 3);
  const sessions = sessionsGlyph(names.map((n) => r.sessions.includes(n)), names);
  const span = r.expiresAt !== null ? r.expiresAt - Math.max(r.editedAt, r.createdAt) : 0;
  const expiry = r.expiresAt !== null && expiryText ? timeRingGlyph(span > 0 ? (r.expiresAt - nowMs) / span : 0, expiryText, "Time left before it expires") : null;
  const levelLine: ValueLine[] = level ? [{ glyph: cross, value: level, label: cross ? cross.value : "Level" }] : [];
  return { cross, level, proximity, repeat, sessions, expiry, values: [...levelLine, ...lines(proximity, repeat, sessions, expiry)] };
}

/** An Activity line's delivery: sent to the phone (✓) or held (amber !), with the note as the value. */
export function activityDeliveredGlyph(e: AlertEventWire): GlyphSpec {
  const held = e.kind === "held" || e.phone === "held" || e.phone === "failed";
  return deliveredGlyph(!held, e.note || (held ? "Held" : e.phone === "sent" ? "Sent to phone" : "In app"));
}
