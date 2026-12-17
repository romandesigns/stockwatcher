// The Halt watcher (owner, 2026-10-19; build-ups since 2026-10-20): the client side of the server's
// build-up board (protocol.ts `pressure.*`, crates/server/src/pressure.rs), its cue lines, and the gauge's
// geometry and colours, so the web and the phone draw the same card from the same numbers.

import type { PressureCardWire, PressureHaltWire, PressureMessage } from "./protocol.ts";
import { createServerClock } from "./serverClock.ts";
import { quoteChangePct } from "./tickers/quotes.ts";

export interface PressureCard {
  symbol: string;
  price: number;
  /** Percent, against the previous close when known, else the open (the quote board's rule). */
  changePct: number;
  /** The halt risk 0–100, what the gauge fills with; frozen at the halt while `halt` is set. */
  risk: number;
  /** The side the build-up pushes: `bull` toward limit up, `bear` toward limit down. */
  side: "bull" | "bear";
  /** That side's pressure now minus `riseSecs` earlier, points. */
  rise: number;
  riseSecs: number;
  /** The modelled LULD band on that side, dollars, and the distance to it in % of the price. */
  band: number;
  toBand: number;
  /**
   * Seconds to `band` at the current pace (the server's projection, 0 at the band); absent when
   * not moving toward it, too far out, halted, or from an older server.
   */
  toBandSecs?: number;
  /** The flow pressure 0–100 and its inputs (tooltip). */
  pressure: number;
  buyShare: number;
  pace: number;
  halt?: PressureHaltWire;
}

export type PressureBoard = readonly PressureCard[];

export const EMPTY_PRESSURE_BOARD: PressureBoard = [];

export interface PressureStatus {
  /** A pressure frame has arrived on the current connection, not merely an open socket. */
  connected: boolean;
  /** The wire's `t`, for a last-known label only; unchanged boards need no periodic frame. */
  asOf: number | null;
  /**
   * The market clock now (clock.v1), for a pause's ring; moves once a second while a pause with a
   * reopening time is on the board. Absent from an older server: the ring stands at `asOf`.
   */
  now?: number;
}

export const EMPTY_PRESSURE_STATUS: PressureStatus = { connected: false, asOf: null };

/** No wall-clock timeout: the server sends pressure frames only when the board changes. */
export function pressureFreshnessLine(status: PressureStatus, formatTime: (ms: number) => string): string {
  return status.connected ? "" : `Reconnecting${status.asOf === null ? "" : ` · last ${formatTime(status.asOf)}`}`;
}

/** The empty board's line: no card is the normal state (owner, 2026-10-20). */
export const NO_BUILDUPS = "No build-ups right now";

const clamp100 = (v: number) => Math.max(0, Math.min(100, Number.isFinite(v) ? v : 0));

function fromWire(c: PressureCardWire): PressureCard {
  return {
    symbol: c.s,
    price: c.p,
    changePct: quoteChangePct(c.p, c.pc, c.o),
    risk: clamp100(c.risk),
    side: c.side === "bear" ? "bear" : "bull",
    rise: c.rise,
    riseSecs: c.riseSecs,
    band: c.band,
    toBand: Math.max(0, c.toBand),
    ...(!c.halt && typeof c.toBandSecs === "number" && Number.isFinite(c.toBandSecs) && c.toBandSecs >= 0 ? { toBandSecs: Math.round(c.toBandSecs) } : {}),
    pressure: clamp100(c.pressure),
    buyShare: c.buyShare,
    pace: c.pace,
    ...(c.halt ? { halt: c.halt } : {}),
  };
}

/** The board a frame describes: snapshot and update alike carry the whole board. */
export function pressureBoardFrom(m: PressureMessage): PressureCard[] {
  return m.board.map(fromWire);
}

/**
 * A feed's pressure board, subscribed on demand like the quote channel: the first listener opts
 * the connection in, the last one leaving opts it out and empties the board (a board from minutes
 * ago would show halts that ended).
 */
export interface PressureChannel {
  get(): PressureBoard;
  /** Stable between status changes, suitable for useSyncExternalStore. */
  status(): PressureStatus;
  /** `fn` runs after every frame or connection-status change. Returns the unsubscribe. */
  subscribe(fn: () => void): () => void;
}

export function createPressureChannel(io: { subscribe(): void; unsubscribe(): void }): PressureChannel & { apply(m: PressureMessage): void; setConnected(open: boolean): void; setServerClock(on: boolean): void; applyClock(nowMs: number): void } {
  let board: PressureBoard = EMPTY_PRESSURE_BOARD;
  let status: PressureStatus = EMPTY_PRESSURE_STATUS;
  const listeners = new Set<() => void>();
  const clock = createServerClock();
  const withClock = ({ now: _now, ...s }: PressureStatus): PressureStatus => {
    const now = clock.shown();
    return now === null ? s : { ...s, now };
  };
  return {
    setServerClock(on) {
      if (clock.setAvailable(on)) status = withClock(status);
    },
    applyClock(nowMs) {
      // Only a pause counting down to a known time moves with the clock.
      const counting = listeners.size > 0 && board.some((c) => c.halt !== undefined && haltPause(c.halt).reopenAt !== null);
      if (!clock.apply(nowMs, counting)) return;
      status = withClock(status);
      for (const l of listeners) l();
    },
    get: () => board,
    status: () => status,
    subscribe(fn) {
      listeners.add(fn);
      if (listeners.size === 1) io.subscribe();
      return () => {
        if (!listeners.delete(fn)) return;
        if (listeners.size > 0) return;
        io.unsubscribe();
        board = EMPTY_PRESSURE_BOARD;
        status = EMPTY_PRESSURE_STATUS;
      };
    },
    apply(m) {
      board = pressureBoardFrom(m);
      clock.sync();
      if (!status.connected || status.asOf !== m.t) status = withClock({ connected: true, asOf: m.t });
      for (const l of listeners) l();
    },
    // Retain last-known rows but mark them stale. A reopened socket is not fresh until apply.
    setConnected(open) {
      if (open || !status.connected) return;
      status = { ...status, connected: false };
      for (const l of listeners) l();
    },
  };
}

// --- The build-up cue -----------------------------------------------------------------------

type Cue = Pick<PressureCard, "side" | "rise" | "riseSecs" | "toBand">;

function riseText(c: Cue): string {
  return `${c.rise >= 0 ? "+" : "−"}${Math.abs(Math.round(c.rise))}`;
}

function bandName(side: "bull" | "bear"): string {
  return side === "bear" ? "LULD down" : "LULD up";
}

function distance(c: Cue): string {
  return c.toBand < 0.005 ? `at ${bandName(c.side)}` : `${c.toBand.toFixed(1)}% to ${bandName(c.side)}`;
}

/**
 * The line under the ticker (owner's "minimal, compact UI"): how fast the pressure built and how
 * far the band is, "+45 in 30s · 1.2% to LULD up" ("… · at LULD up" once there).
 */
export function buildupCue(c: Cue): string {
  return `${riseText(c)} in ${c.riseSecs}s · ${distance(c)}`;
}

/** The same for the phone's mini cell, ~56 px wide: "+45 · 1.2%↑" ("+45 · at↑" at the band). */
export function buildupCueShort(c: Cue): string {
  const arrow = c.side === "bear" ? "↓" : "↑";
  return `${riseText(c)} · ${c.toBand < 0.005 ? "at" : `${c.toBand.toFixed(1)}%`}${arrow}`;
}

/** For a screen reader or a tooltip, spelled out. */
export function buildupSentence(c: Cue & Pick<PressureCard, "band">, formatPrice: (p: number) => string): string {
  const who = c.side === "bear" ? "selling" : "buying";
  const band = `the ${c.side === "bear" ? "lower" : "upper"} LULD band at ${formatPrice(c.band)}`;
  const where = c.toBand < 0.005 ? `at ${band}` : `${c.toBand.toFixed(1)}% from ${band}`;
  return `${who} pressure ${c.rise >= 0 ? "up" : "down"} ${Math.abs(Math.round(c.rise))} points in ${c.riseSecs} seconds, ${where}`;
}

// --- The band and the countdown ------------------------------------------------------------
// Owner, 2026-11-03: "The halts gauges don't allow me time to react and jump on the trade before it
// continues going upwards until halting." So the card says where the band is and how long the price
// takes to get there at its pace, to place an order ahead of the pause. Display only: when a card
// appears is the server's (crates/server/src/pressure.rs "Entry and exit").

/**
 * "at the band", "<30 s", "~45 s", "~2 min": the server's projection in words, the same as
 * crates/server/src/pressure.rs `eta_text` (both tested on the same cases). Coarse on purpose: it is
 * a straight line through the last 30 s, not a clock.
 */
export function bandEtaText(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  if (s === 0) return "at the band";
  if (s < 30) return "<30 s";
  if (s < 90) return `~${Math.floor((s + 2) / 5) * 5} s`;
  return `~${Math.floor((s + 30) / 60)} min`;
}

type BandCard = Pick<PressureCard, "side" | "band" | "toBandSecs" | "halt">;

/** The countdown when there is one to show (not halted, moving toward the band). */
function eta(c: BandCard): number | null {
  return c.halt === undefined && c.toBandSecs !== undefined ? c.toBandSecs : null;
}

function countdown(secs: number): string {
  return secs === 0 ? "at the band" : `${bandEtaText(secs)} at this pace`;
}

/** "Upper band $3.63 · ~2 min at this pace" ("… · at the band"; just the band without a countdown). */
export function bandLine(c: BandCard, formatPrice: (p: number) => string): string {
  const band = `${c.side === "bear" ? "Lower" : "Upper"} band ${formatPrice(c.band)}`;
  const s = eta(c);
  return s === null ? band : `${band} · ${countdown(s)}`;
}

/** The same for a narrow row: "↑ $3.63 · ~2 min" ("↑ $3.63 · at band"). */
export function bandLineShort(c: BandCard, formatPrice: (p: number) => string): string {
  const band = `${c.side === "bear" ? "↓" : "↑"} ${formatPrice(c.band)}`;
  const s = eta(c);
  return s === null ? band : `${band} · ${s === 0 ? "at band" : bandEtaText(s)}`;
}

/** The countdown alone, for the phone's mini cell ("~2 min", "at band"); empty without one. */
export function bandEtaShort(c: BandCard): string {
  const s = eta(c);
  return s === null ? "" : s === 0 ? "at band" : bandEtaText(s);
}

/**
 * The countdown for a screen reader or a tooltip, after `buildupSentence` (which names the band):
 * "about 2 min to the band at this pace", "under 30 s …"; empty without a countdown (at the band,
 * `buildupSentence` already says so).
 */
export function bandEtaSentence(c: BandCard): string {
  const s = eta(c);
  if (s === null || s === 0) return "";
  const t = bandEtaText(s);
  return `${t.startsWith("<") ? `under ${t.slice(1)}` : `about ${t.slice(1)}`} to the band at this pace`;
}

/** `buildupSentence` with the countdown when there is one. */
export function buildupWithEta(c: Cue & BandCard, formatPrice: (p: number) => string): string {
  const t = bandEtaSentence(c);
  return t ? `${buildupSentence(c, formatPrice)}, ${t}` : buildupSentence(c, formatPrice);
}

// --- Halts --------------------------------------------------------------------------------

/**
 * A LULD trading pause lasts 5 minutes (it can be extended), so its reopening is an estimate. Only
 * for a server without `halts.reopen.v1` ({@link haltPause}).
 */
export const LULD_PAUSE_MS = 5 * 60_000;

export interface HaltPause {
  /** A LULD trading pause, not a news or regulatory halt. */
  luld: boolean;
  /** When it should reopen, epoch ms; null when nobody knows. */
  reopenAt: number | null;
  /** It ran past its five minutes: the exchange extended it and has not said until when. */
  extended: boolean;
}

/**
 * What is known about a halt's end: the server's answer when it sends one (`extended` comes with
 * every LULD pause, `reopenEst` only while the time is known), else the old rule here, five minutes
 * from the start, which kept promising that time after an extension.
 */
export function haltPause(h: PressureHaltWire): HaltPause {
  if (typeof h.extended === "boolean") return { luld: true, reopenAt: !h.extended && typeof h.reopenEst === "number" ? h.reopenEst : null, extended: h.extended };
  const luld = h.reason === "LUDP";
  return { luld, reopenAt: luld ? h.start + LULD_PAUSE_MS : null, extended: false };
}

/**
 * The card's amber line in place of the change %: "Halted ~10:47" for a LULD pause (its expected
 * reopening, approximate because a pause can be extended), "Halted 10:42 · extended" once it was,
 * and "Halted 10:42" otherwise (the halt's time: a news or regulatory halt has no expected end).
 * `formatTime` renders epoch ms as ET HH:MM.
 */
export function haltLine(h: PressureHaltWire, formatTime: (ms: number) => string): string {
  const p = haltPause(h);
  return p.reopenAt !== null ? `Halted ~${formatTime(p.reopenAt)}` : `Halted ${formatTime(h.start)}${p.extended ? " · extended" : ""}`;
}

/** The same for a screen reader or a tooltip, spelled out. */
export function haltSentence(h: PressureHaltWire, formatTime: (ms: number) => string): string {
  const p = haltPause(h);
  if (!p.luld) return `halted at ${formatTime(h.start)}${h.reason ? ` (${h.reason})` : ""}`;
  return `halted at ${formatTime(h.start)} by a LULD pause${p.reopenAt !== null ? `, reopening about ${formatTime(p.reopenAt)}` : p.extended ? ", extended, no reopening time yet" : ""}`;
}

// --- The gauge ------------------------------------------------------------------------------

/**
 * A shadcn-style radial half ring in a 200 × 116 box (owner, 2026-10-19, design canvas "Halt
 * Watcher", option A "fill"; it replaced a 240° speedometer with a needle): a thick round-capped
 * track from 180° (left) clockwise over the top to 360° (right), filled in proportion to the 0–100
 * reading (the halt risk since 2026-10-20), with the reading inside the ring.
 */
export const GAUGE = { width: 200, height: 116, cx: 100, cy: 100, r: 74, start: 180, sweep: 180, stroke: 24 } as const;

function point(deg: number): [number, number] {
  const a = (deg * Math.PI) / 180;
  return [GAUGE.cx + GAUGE.r * Math.cos(a), GAUGE.cy + GAUGE.r * Math.sin(a)];
}

/** An SVG arc path on the gauge's radius from `a0` to `a1` degrees, clockwise (≤ 180°). */
export function gaugeArc(a0: number, a1: number): string {
  const [x0, y0] = point(a0);
  const [x1, y1] = point(a1);
  const f = (n: number) => n.toFixed(2);
  return `M ${f(x0)} ${f(y0)} A ${GAUGE.r} ${GAUGE.r} 0 0 1 ${f(x1)} ${f(y1)}`;
}

export interface GaugeGeometry {
  track: string;
  /** The filled arc; null at (near) zero, where a round cap would draw a dot. */
  value: string | null;
  /** The rounded 0–100 value shown. */
  label: number;
}

export function gaugeGeometry(reading: number): GaugeGeometry {
  const v = Math.max(0, Math.min(100, Number.isFinite(reading) ? reading : 0)) / 100;
  return {
    track: gaugeArc(GAUGE.start, GAUGE.start + GAUGE.sweep),
    value: v > 0.005 ? gaugeArc(GAUGE.start, GAUGE.start + GAUGE.sweep * v) : null,
    label: Math.round(v * 100),
  };
}

/**
 * Where a 0–100 reading ends on the gauge's arc (viewBox units): the end dot that marks the reading
 * now that the number is off the ring (owner, 2026-12-06, "visual, not numeric": the risk number
 * is on hover/tap, the dot marks the reading).
 */
export function gaugeEnd(reading: number): { x: number; y: number } {
  const v = Math.max(0, Math.min(100, Number.isFinite(reading) ? reading : 0)) / 100;
  const [x, y] = point(GAUGE.start + GAUGE.sweep * v);
  return { x: Math.round(x * 100) / 100, y: Math.round(y * 100) / 100 };
}

/**
 * Which colour fills the ring: the side the build-up pushes (the server's `side`), green toward
 * limit up, red toward limit down, the platform's status good/critical (the candles' colours);
 * `halted` is the neutral grey. Each app maps the tone to its own tokens.
 */
export function gaugeTone(side: "bull" | "bear", halted: boolean): "good" | "critical" | "halted" {
  return halted ? "halted" : side === "bear" ? "critical" : "good";
}

/** "limit-up risk" / "limit-down risk", the caption under the reading on a full-size card. */
export function gaugeCaption(side: "bull" | "bear", halted: boolean): string {
  return halted ? "halted" : side === "bear" ? "limit-down risk" : "limit-up risk";
}

/** "limit-up halt risk 81 of 100", for the gauge's accessible name. */
export function riskPhrase(card: Pick<PressureCard, "side" | "risk">): string {
  return `${card.side === "bear" ? "limit-down" : "limit-up"} halt risk ${Math.round(card.risk)} of 100`;
}
