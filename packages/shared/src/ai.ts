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
