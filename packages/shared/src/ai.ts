// The AI panel (owner, 2026-12-16): the client side of the server's `ai.*` channel
// (crates/server/src/ai/panel.rs). The server computes everything (top picks, reasons, odds,
// sparklines, outcomes, the track record, the model line) and sends the whole state as one
// `ai.panel` frame on subscribe and on every change; clients only render it. Live only: a replay
// connection gets `live: false`. Beta, and framed as attention and ranking, never profit.

/** The welcome feature a server with the panel lists (an older one would reject the subscribe). */
export const AI_FEATURE = "ai.panel.v1";

export type AiPickState = "open" | "hit" | "miss" | "flat" | "na";

export interface AiReasonWire {
  /** volume | momentum | trend | highs | gap | history | time */
  id: string;
  label: string;
  /** The model's margin lost without this group (log-odds). */
  contrib: number;
}

export interface AiFactWire {
  id: string;
  label: string;
  value: number | null;
  /** `x` = a multiple, `%` = a fraction shown as a percent. */
  unit: "x" | "%" | string;
}

export interface AiPickWire {
  symbol: string;
  at_ns: number;
  price: number | null;
  last: number | null;
  /** Day change as a fraction (0.25 = +25 %), null without the prior close. */
  chg: number | null;
  prob: number | null;
  margin: number | null;
  nth: number;
  version: string;
  reasons: AiReasonWire[];
  facts: AiFactWire[];
  spark: { pre: (number | null)[]; post: (number | null)[] };
  entry: number | null;
  state: AiPickState;
  ret: number | null;
  mfe: number | null;
  mae: number | null;
  ends_ns: number;
  calib_note: string;
}

export interface AiCalibWire {
  lo: number;
  hi: number;
  n: number;
  hits: number;
  said: number | null;
  happened: number | null;
}

export interface AiCounts {
  picks: number;
  hits: number;
  misses: number;
  flats: number;
  open: number;
}

/** What the AI said against what happened, over every finished pick of the last 20 sessions and today. */
export interface AiCheckWire {
  /** Mean odds it gave those picks, and the share that hit (0..1). */
  said: number;
  happened: number;
  n: number;
  hits: number;
  sessions: number;
}

export interface AiPanelMessage {
  type: "ai.panel";
  v: number;
  live: boolean;
  beta: boolean;
  why?: string;
  framing?: string;
  day?: string | null;
  now_ns?: number;
  model: {
    id: string;
    version: string;
    source: "frozen" | "promoted" | string;
    since: string;
    why: string;
    theta: number;
    /** "Model v1 · live since 22 Nov · next check tonight 8:40 PM ET". */
    line?: string;
    /** The owner-facing model number: v1 = the frozen finalist, +1 per automatic upgrade. */
    number?: number;
    /** "v1". */
    label?: string;
    trained_through?: string;
    from_number?: number | null;
    rolled_back?: boolean;
    /** "AI model version: goes up by one each time it upgrades itself. Trained on data through …". */
    tooltip?: string;
  };
  loop?: { state?: string; text?: string; days?: number; needed?: number };
  top?: AiPickWire[];
  empty?: { kind: "silent" | "none"; text: string; why: string } | null;
  today?: AiCounts;
  /** Null until a pick has finished; absent from a server before 2026-12-18. */
  check?: AiCheckWire | null;
  picks?: AiPickWire[];
  week?: { marks: AiPickState[]; counts: AiCounts };
  track?: { sessions: number; of: number; rule: string; calib: AiCalibWire[]; days: (AiCounts & { day: string })[]; week: AiCounts };
}

export type AiClientMessage = { type: "ai.subscribe" } | { type: "ai.unsubscribe" };

export interface AiState {
  panel: AiPanelMessage | null;
  /** A frame has arrived on the connection open now. */
  connected: boolean;
  /** The server has the panel (welcome `ai.panel.v1`). */
  available: boolean;
}

export const EMPTY_AI: AiState = { panel: null, connected: false, available: true };

export function isAiPanelMessage(v: unknown): v is AiPanelMessage {
  return !!v && typeof v === "object" && (v as { type?: unknown }).type === "ai.panel" && typeof (v as { live?: unknown }).live === "boolean";
}

export interface AiChannel {
  get(): AiState;
  subscribe(fn: () => void): () => void;
}

/** Subscribed on demand: the first listener opts in, the last opts out. */
export function createAiChannel(io: { subscribe(): void; unsubscribe(): void }): AiChannel & { apply(m: AiPanelMessage): void; setConnected(open: boolean): void; setAvailable(on: boolean): void } {
  let state: AiState = EMPTY_AI;
  const listeners = new Set<() => void>();
  const emit = () => {
    for (const l of listeners) l();
  };
  return {
    get: () => state,
    subscribe(fn) {
      listeners.add(fn);
      if (listeners.size === 1) io.subscribe();
      return () => {
        if (!listeners.delete(fn) || listeners.size > 0) return;
        io.unsubscribe();
        state = { ...EMPTY_AI, available: state.available };
      };
    },
    apply(m) {
      state = { ...state, panel: m, connected: true };
      emit();
    },
    setConnected(open) {
      if (open || !state.connected) return;
      state = { ...state, connected: false };
      emit();
    },
    setAvailable(on) {
      if (state.available === on) return;
      state = { ...state, available: on };
      emit();
    },
  };
}

// ---------------------------------------------------------------------------------- formatting

/** "62%" (whole percent), "—" when unknown. */
export function aiPct(p: number | null | undefined): string {
  return typeof p === "number" && Number.isFinite(p) ? `${Math.round(p * 100)}%` : "—";
}

/** "+25.3%" for a fraction. */
export function aiSignedPct(f: number | null | undefined, digits = 1): string {
  if (typeof f !== "number" || !Number.isFinite(f)) return "";
  const v = (f * 100).toFixed(digits);
  return f >= 0 ? `+${v}%` : `${v.replace("-", "−")}%`;
}

/** A pick price in the app's convention: 4 decimals under $1, else 2. */
export function aiPrice(p: number | null | undefined): string {
  if (typeof p !== "number" || !Number.isFinite(p)) return "—";
  return p < 1 ? p.toFixed(4) : p.toFixed(2);
}

/** An exact value of the tap card: `4.1×`, `+2.1%`. */
export function aiFact(f: AiFactWire): string {
  if (typeof f.value !== "number" || !Number.isFinite(f.value)) return "—";
  return f.unit === "x" ? `${f.value.toFixed(1)}×` : aiSignedPct(f.value);
}

/** The calibration bucket's label: "said 40–50%", "said 60%+". */
export function aiBucketLabel(c: AiCalibWire): string {
  const lo = Math.round(c.lo * 100);
  return c.hi >= 1 ? `said ${lo}%+` : `said ${lo}–${Math.round(c.hi * 100)}%`;
}

/** The sparkline's points: lead-in then since the pick, unknowns dropped; the pick's index. */
export function aiSpark(p: AiPickWire): { points: number[]; pickAt: number } {
  const pre = (p.spark?.pre ?? []).filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  const post = (p.spark?.post ?? []).filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  return { points: [...pre, ...post], pickAt: Math.max(0, pre.length - 1) };
}

/** "7 hit · 3 missed · 2 open" (zero parts omitted except hits). */
export function aiCountsLine(c: AiCounts | undefined): string {
  if (!c) return "";
  const parts = [`${c.hits} hit`, `${c.misses} missed`];
  if (c.flats > 0) parts.push(`${c.flats} flat`);
  if (c.open > 0) parts.push(`${c.open} open`);
  return parts.join(" · ");
}

/** The reason glyph ids the server sends, in display order of the legend. */
export const AI_REASON_IDS = ["volume", "momentum", "trend", "highs", "gap", "history", "time"] as const;

// -------------------------------------------------------------------------------------- layout
//
// How both clients lay out what the server sent: which block shows, how wide a bar is drawn, which
// tone a mark takes (each app maps a tone to its own token). No odds, outcomes or stats here.

/** Rows the panel and the phone's card list (the server's `top` is ≤ 5 already, best first). */
export const AI_CARD_ROWS = 5;

/** What the panel shows: nothing (no server support / no frame yet), the empty note, or picks. */
export type AiBlock = { kind: "hidden" } | { kind: "empty"; text: string; why: string } | { kind: "picks"; top: AiPickWire[] };

export function aiBlock(s: AiState): AiBlock {
  const p = s.panel;
  if (!s.available || !p) return { kind: "hidden" };
  // A connection without a live model (b-good off, replay) gets `live: false` and a reason.
  if (!p.live) return { kind: "empty", text: "No edge right now", why: p.why ?? "The model is not running on this market." };
  const top = (p.top ?? []).slice(0, AI_CARD_ROWS);
  if (top.length === 0) return { kind: "empty", text: p.empty?.text ?? "No edge right now", why: p.empty?.why ?? "" };
  return { kind: "picks", top };
}

/** A 0..1 bar width for a probability or rate the server sent (unknown draws nothing). */
export function aiFill(v: number | null | undefined): number {
  return typeof v === "number" && Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0;
}

/** A week mark's tone: status colours carry meaning (hit, miss); the rest stay neutral. */
export function aiMarkTone(m: AiPickState): "good" | "critical" | "neutral" {
  return m === "hit" ? "good" : m === "miss" ? "critical" : "neutral";
}

/**
 * The model's version tag ("v1") and its tooltip, as the server sends them (`model.label`,
 * `model.tooltip`; null against a server that does not send a label yet).
 */
export function aiModelTag(p: AiPanelMessage | null): { label: string; tooltip: string } | null {
  const m = p?.model;
  if (!m || typeof m.label !== "string" || !m.label) return null;
  return { label: m.label, tooltip: typeof m.tooltip === "string" ? m.tooltip : "" };
}

/** The day change's tone: up good, down critical, unknown/flat neutral. */
export function aiChgTone(chg: number | null | undefined): "good" | "critical" | "neutral" {
  if (typeof chg !== "number" || !Number.isFinite(chg) || chg === 0) return "neutral";
  return chg > 0 ? "good" : "critical";
}

/** Today's earlier picks: the ones not already shown as a top card, newest first (server order). */
export function aiEarlier(p: AiPanelMessage | null): AiPickWire[] {
  if (!p?.picks) return [];
  const shown = new Set((p.top ?? []).map((t) => `${t.symbol}:${t.at_ns}`));
  return p.picks.filter((x) => !shown.has(`${x.symbol}:${x.at_ns}`));
}

/** A finished pick's outcome word. */
export function aiStateLabel(s: AiPickState): string {
  return s === "hit" ? "Hit" : s === "miss" ? "Missed" : s === "flat" ? "Flat" : s === "open" ? "Open" : "—";
}

/** The pick to show in the sheet: the newest frame's copy of it, else the one tapped. */
export function aiFindPick(p: AiPanelMessage | null, tapped: AiPickWire | null): AiPickWire | null {
  if (!tapped) return null;
  const all = [...(p?.top ?? []), ...(p?.picks ?? [])];
  return all.find((x) => x.symbol === tapped.symbol && x.at_ns === tapped.at_ns) ?? tapped;
}

/** The "AI said / happened" bars with their caption, or null when the server has nothing to compare yet. */
export function aiCheck(p: AiPanelMessage | null): { said: number; happened: number; caption: string } | null {
  const c = p?.check;
  if (!c || !(c.n > 0)) return null;
  const picks = `${c.n} finished ${c.n === 1 ? "pick" : "picks"}`;
  return { said: aiFill(c.said), happened: aiFill(c.happened), caption: `${picks} · ${c.sessions} ${c.sessions === 1 ? "day" : "days"}` };
}

/** Calibration columns to draw, all five even when a bucket is still empty. */
export function aiCalibCols(calib: readonly AiCalibWire[] | undefined): { c: AiCalibWire; said: number; happened: number; known: boolean }[] {
  return (calib ?? []).map((c) => ({ c, said: aiFill(c.said), happened: aiFill(c.happened), known: c.n > 0 && typeof c.happened === "number" }));
}
