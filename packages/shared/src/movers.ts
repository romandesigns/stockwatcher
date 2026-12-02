// The dashboard's movers (owner, 2026-10-30): Top Gainers, and Hot stocks as two sections, Bull
// and Bear, each sortable. The client side of the server's `movers.*` channel
// (crates/server/src/movers.rs): the server ranks its quote board once a tick for every client
// and pushes the three lists with one row per member, so no dashboard holds the whole quote board
// any more. This module folds the frames (merging the day-line slices, as mergeRocketDayLines
// does), sorts a list the way the owner picked, and draws a row's line.

import type { MoverRowWire, MoversMessage, MoversSessionKind, MoversSessions, MoversSessionState } from "./protocol.ts";
import { favoriteLine } from "./favorites.ts";
import type { RossLineView } from "./ross.ts";

export type MoversList = "gainers" | "bull" | "bear";
export const MOVERS_LISTS: readonly MoversList[] = ["gainers", "bull", "bear"];

export interface MoversState {
  /** Symbols in the server's rank order. */
  gainers: readonly string[];
  bull: readonly string[];
  bear: readonly string[];
  /** One row per member; null until the first frame. A row unchanged by a frame keeps its object (memo-friendly). */
  rows: ReadonlyMap<string, MoverRowWire> | null;
  /** The market clock of the last frame (epoch ms). */
  t: number | null;
  /** A frame has arrived on the connection open now (as `RossState.connected`). */
  connected: boolean;
  /** The current trading date's sessions, from the day frames (null from an older server or before the clock starts). */
  sessions: MoversSessions | null;
  /** The session whose Top Gainers this client follows (`setSession`), or null for the day list. */
  pick: MoversSessionKind | null;
  /** That session's Top Gainers, once its first frame arrived (null while it is on its way). */
  session: SessionGainers | null;
}

/** One session's Top Gainers (`movers.session.*`, crates/server/src/movers.rs). */
export interface SessionGainers {
  kind: MoversSessionKind;
  date: string | null;
  state: MoversSessionState | null;
  range: string | null;
  gainers: readonly string[];
  rows: ReadonlyMap<string, MoverRowWire>;
  t: number | null;
}

export const EMPTY_MOVERS: MoversState = { gainers: [], bull: [], bear: [], rows: null, t: null, connected: false, sessions: null, pick: null, session: null };

export interface MoversChannel {
  get(): MoversState;
  subscribe(fn: () => void): () => void;
  /** Follows one session's Top Gainers, or none (the day list); optional so a test double can leave it out. */
  setSession?(kind: MoversSessionKind | null): void;
}

const strings = (v: unknown): string[] | undefined => (Array.isArray(v) ? v.filter((s): s is string => typeof s === "string") : undefined);

const SESSION_KINDS: readonly MoversSessionKind[] = ["overnight", "pre", "regular", "after"];
const isSessionKind = (v: unknown): v is MoversSessionKind => SESSION_KINDS.includes(v as MoversSessionKind);

/** A `sessions` field as sent, or null for anything malformed. */
function parseSessions(v: unknown): MoversSessions | null {
  if (!v || typeof v !== "object") return null;
  const o = v as Record<string, unknown>;
  if (typeof o.date !== "string" || !Array.isArray(o.list)) return null;
  const list = o.list.filter(
    (x): x is MoversSessions["list"][number] =>
      !!x && typeof x === "object" && isSessionKind((x as { session?: unknown }).session) && typeof (x as { range?: unknown }).range === "string",
  );
  return { date: o.date, live: isSessionKind(o.live) ? o.live : null, list };
}

/**
 * Upserts rows with day-line slices (module docs): a slice from index `from` keeps the first
 * `from` points held for the same symbol and start; one this client cannot place drops the line
 * and asks for a resync.
 */
function mergeRows(held: ReadonlyMap<string, MoverRowWire> | null, incoming: MoverRowWire[], gone: string[]): { rows: Map<string, MoverRowWire>; resync: boolean } {
  let resync = false;
  const rows = new Map(held ?? []);
  for (const s of gone) rows.delete(s);
  for (const r of incoming) {
    const from = r.day_line_from ?? 0;
    if (!r.day_line || from === 0) {
      rows.set(r.symbol, r);
      continue;
    }
    const old = rows.get(r.symbol);
    if (old?.day_line && old.day_line_start === r.day_line_start && old.day_line.length >= from) {
      rows.set(r.symbol, { ...r, day_line: old.day_line.slice(0, from).concat(r.day_line), day_line_from: 0 });
      continue;
    }
    resync = true;
    const { day_line: _line, day_line_from: _from, day_line_start: _start, ...rest } = r;
    rows.set(r.symbol, rest);
  }
  return { rows, resync };
}

/** A session frame folded into the state: ignored unless it is the followed session's. */
function applySessionMessage(state: MoversState, m: Extract<MoversMessage, { type: "movers.session.snapshot" | "movers.session.update" }>, incoming: MoverRowWire[]): { state: MoversState; resync: boolean } {
  if (!isSessionKind(m.session) || m.session !== state.pick) return { state, resync: false };
  const header = { kind: m.session, date: m.date ?? null, state: m.state ?? null, range: m.range ?? null, t: typeof m.t === "number" ? m.t : null };
  if (m.type === "movers.session.snapshot") {
    return { state: { ...state, session: { ...header, gainers: strings(m.gainers) ?? [], rows: new Map(incoming.map((r) => [r.symbol, r])) }, connected: true }, resync: false };
  }
  // An update before its snapshot (a switch in flight) cannot be placed: wait for the snapshot.
  const held = state.session?.kind === m.session ? state.session : null;
  if (!held) return { state, resync: false };
  const merged = mergeRows(held.rows, incoming, strings(m.gone) ?? []);
  return { state: { ...state, session: { ...header, gainers: strings(m.gainers) ?? held.gainers, rows: merged.rows }, connected: true }, resync: merged.resync };
}

/**
 * One frame folded into the state. A snapshot replaces everything; an update replaces the lists
 * it carries, upserts its rows (a slice from index `from` keeps the first `from` points held for
 * the same symbol and start) and drops `gone`. A slice this client cannot place drops that line
 * and asks for a fresh snapshot (`resync`).
 */
export function applyMoversMessage(state: MoversState, m: MoversMessage): { state: MoversState; resync: boolean } {
  const incoming = Array.isArray(m.rows) ? m.rows.filter((r) => r && typeof r.symbol === "string") : [];
  if (m.type === "movers.session.snapshot" || m.type === "movers.session.update") return applySessionMessage(state, m, incoming);
  const t = typeof m.t === "number" ? m.t : state.t;
  const sessions = "sessions" in m && m.sessions !== undefined ? parseSessions(m.sessions) : state.sessions;
  if (m.type === "movers.snapshot") {
    return {
      state: { ...state, gainers: strings(m.gainers) ?? [], bull: strings(m.bull) ?? [], bear: strings(m.bear) ?? [], rows: new Map(incoming.map((r) => [r.symbol, r])), t, connected: true, sessions },
      resync: false,
    };
  }
  const { rows, resync } = mergeRows(state.rows, incoming, strings(m.gone) ?? []);
  return {
    state: { ...state, gainers: strings(m.gainers) ?? state.gainers, bull: strings(m.bull) ?? state.bull, bear: strings(m.bear) ?? state.bear, rows, t, connected: true, sessions },
    resync,
  };
}

/** Subscribed on demand like the Favorites channel: the first listener opts in, the last opts out. */
export function createMoversChannel(io: { subscribe(): void; unsubscribe(): void; session?(kind: MoversSessionKind | null): void }): MoversChannel & { apply(m: MoversMessage): void; setConnected(open: boolean): void } {
  let pick: MoversSessionKind | null = null;
  const empty = (): MoversState => (pick ? { ...EMPTY_MOVERS, pick } : EMPTY_MOVERS);
  let state: MoversState = EMPTY_MOVERS;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    subscribe(fn) {
      listeners.add(fn);
      if (listeners.size === 1) io.subscribe();
      return () => {
        if (!listeners.delete(fn)) return;
        if (listeners.size > 0) return;
        io.unsubscribe();
        state = empty();
      };
    },
    setSession(kind) {
      if (kind === pick) return;
      pick = kind;
      // The old session's rows go at once; the new one's snapshot follows the request.
      state = { ...state, pick, session: null };
      io.session?.(kind);
      for (const l of listeners) l();
    },
    apply(m) {
      const next = applyMoversMessage(state, m);
      state = next.state;
      if (next.resync && listeners.size > 0) io.subscribe();
      for (const l of listeners) l();
    },
    setConnected(open) {
      if (open || !state.connected) return;
      state = { ...state, connected: false };
      for (const l of listeners) l();
    },
  };
}

/** A list's rows in the server's rank order (a member without a row yet is skipped). */
export function moversRows(state: MoversState, list: MoversList): MoverRowWire[] {
  const rows = state.rows;
  if (!rows) return [];
  const out: MoverRowWire[] = [];
  for (const s of state[list]) {
    const r = rows.get(s);
    if (r) out.push(r);
  }
  return out;
}

/** What a list can be sorted by: dollar volume (the server's Hot stocks order), change, price, ticker. */
export type MoverSortKey = "dv" | "chg" | "price" | "symbol";
export const MOVER_SORT_KEYS: readonly MoverSortKey[] = ["dv", "chg", "price", "symbol"];

/**
 * A sort: `dir` 1 is the key's natural order, -1 reversed. Natural is "strongest first": the most
 * dollars, the highest price, A→Z, and for change the biggest move in the list's direction (up
 * for Gainers and Bull, the most negative first for Bear).
 */
export interface MoverSort {
  key: MoverSortKey;
  dir: 1 | -1;
}

export const DEFAULT_MOVER_SORT: MoverSort = { key: "dv", dir: 1 };

/** A second press on the active key flips it; another key starts in its natural order. */
export function nextMoverSort(cur: MoverSort, key: MoverSortKey): MoverSort {
  return cur.key === key ? { key, dir: cur.dir === 1 ? -1 : 1 } : { key, dir: 1 };
}

/** A stored sort, or the default for anything else (another build's value, junk). */
export function parseMoverSort(raw: unknown): MoverSort {
  if (typeof raw !== "object" || raw === null) return DEFAULT_MOVER_SORT;
  const { key, dir } = raw as { key?: unknown; dir?: unknown };
  return MOVER_SORT_KEYS.includes(key as MoverSortKey) && (dir === 1 || dir === -1) ? { key: key as MoverSortKey, dir } : DEFAULT_MOVER_SORT;
}

/** `rows` sorted for `list` (a new array). Ties keep the server's rank order, so equal rows never swap. */
export function sortMovers(rows: readonly MoverRowWire[], sort: MoverSort, list: MoversList): MoverRowWire[] {
  const sign = sort.key === "chg" && list === "bear" ? -1 : 1;
  const natural = (a: MoverRowWire, b: MoverRowWire): number => {
    switch (sort.key) {
      case "dv":
        return b.dv - a.dv;
      case "chg":
        return sign * (b.chg - a.chg);
      case "price":
        return b.price - a.price;
      case "symbol":
        return a.symbol < b.symbol ? -1 : a.symbol > b.symbol ? 1 : 0;
    }
  };
  const ranked = rows.map((r, i) => ({ r, i }));
  ranked.sort((a, b) => sort.dir * natural(a.r, b.r) || a.i - b.i);
  return ranked.map((x) => x.r);
}

/** The row chart: the day line with the live price as its end, toned against the previous close (as a favorite's). */
export function moverLine(r: MoverRowWire): RossLineView | null {
  return favoriteLine(r);
}

/** A short label for each sort key (the segmented control). */
export const MOVER_SORT_LABEL: Record<MoverSortKey, string> = { dv: "$ volume", chg: "% change", price: "Price", symbol: "Ticker" };

/**
 * Each sort key's icon (chart-core icons.ts): the segmented control shows icons, not words (owner,
 * 2026-10-31); MOVER_SORT_LABEL stays the name for tooltips and screen readers.
 */
export const MOVER_SORT_ICON: Record<MoverSortKey, "sortDollar" | "sortPercent" | "sortPrice" | "sortAlpha"> = { dv: "sortDollar", chg: "sortPercent", price: "sortPrice", symbol: "sortAlpha" };

/**
 * The rows a dashboard panel shows, for its count (a panel hides at 0): Top Gainers, or Hot
 * stocks' Bull and Bear together. While a session is picked Top Gainers counts at least 1, so the
 * panel (and its session switch) stays up to say when an empty session opens.
 */
export function moversCount(state: MoversState, panel: "gainers" | "hot"): number {
  if (panel === "hot") return state.bull.length + state.bear.length;
  if (state.pick) return Math.max(1, state.session?.gainers.length ?? 0);
  return state.gainers.length;
}

// ---- Top Gainers by trading session (owner, 2026-12-02; crates/server/src/movers.rs) ----

/** What the Top Gainers session switch shows: the day list (as before), or one session's. */
export type GainersPick = "day" | MoversSessionKind;
export const GAINERS_PICKS: readonly GainersPick[] = ["day", "overnight", "pre", "regular", "after"];
export const DEFAULT_GAINERS_PICK: GainersPick = "day";

/** Segment labels: the desktop switch's, and the phone's short ones (the range goes on a caption line there). */
export const GAINERS_PICK_LABEL: Record<GainersPick, string> = { day: "Day", overnight: "Overnight", pre: "Pre", regular: "Regular", after: "After" };
export const GAINERS_PICK_SHORT: Record<GainersPick, string> = { day: "Day", overnight: "Night", pre: "Pre", regular: "Reg", after: "After" };

/** The ranges of a normal day, until the server's own (an early close's) arrive. Day is against the previous close. */
const DEFAULT_RANGE: Record<MoversSessionKind, string> = { overnight: "20:00\u201304:00", pre: "04:00\u201309:30", regular: "09:30\u201316:00", after: "16:00\u201320:00" };
const SESSION_NAME: Record<MoversSessionKind, string> = { overnight: "The overnight session", pre: "Pre-market", regular: "The regular session", after: "After-hours" };
const SESSION_WORD: Record<MoversSessionKind, string> = { overnight: "overnight", pre: "pre-market", regular: "regular-session", after: "after-hours" };
const CHANGE_WORD: Record<MoversSessionKind, string> = { overnight: "overnight", pre: "in pre-market", regular: "in the regular session", after: "in after-hours" };

/** A stored pick, or the default for anything else (another build's value, junk). */
export function parseGainersPick(raw: unknown): GainersPick {
  return GAINERS_PICKS.includes(raw as GainersPick) ? (raw as GainersPick) : DEFAULT_GAINERS_PICK;
}

/** The picked session for the channel (`setSession`): null for the day list. */
export function pickSession(pick: GainersPick): MoversSessionKind | null {
  return pick === "day" ? null : pick;
}

/** A session's ET range, the server's when known ("04:00–09:30"), else a normal day's; Day's is "vs close". */
export function gainersRange(state: MoversState, pick: GainersPick): string {
  if (pick === "day") return "vs close";
  if (state.session?.kind === pick && state.session.range) return state.session.range;
  return state.sessions?.list.find((s) => s.session === pick)?.range ?? DEFAULT_RANGE[pick];
}

/** The session open now, for the switch's live dot. */
export function liveSession(state: MoversState): MoversSessionKind | null {
  return state.sessions?.live ?? null;
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** "Tue Dec 1" for a "YYYY-MM-DD" trading date, never shifted by the viewer's time zone. */
function dayLabel(date: string): string {
  const [y, m, d] = date.split("-").map(Number) as [number, number, number];
  return `${WEEKDAYS[new Date(Date.UTC(y, m - 1, d)).getUTCDay()]} ${MONTHS[m - 1]} ${d}`;
}

/** What the Top Gainers panel shows for a pick. */
export interface GainersView {
  /** In rank order (sort them with sortMovers). */
  rows: MoverRowWire[];
  /** Under the title: "% today · $250K+" or "% in pre · 04:00–09:30 ET · $250K+". */
  caption: string;
  /** The phone's shorter caption line: "Pre · 04:00–09:30 ET · % in session". */
  shortCaption: string;
  /** How a row's change reads to a screen reader: "today", "in pre-market". */
  changeWord: string;
  /** One line when the list is empty and something is known about why (null while loading or when rows exist). */
  note: string | null;
}

/** The view of `pick` over the channel state (module docs above). */
export function gainersView(state: MoversState, pick: GainersPick): GainersView {
  if (pick === "day") {
    return { rows: moversRows(state, "gainers"), caption: "% today \u00b7 $250K+", shortCaption: "% today \u00b7 $250K+", changeWord: "today", note: null };
  }
  const range = gainersRange(state, pick);
  const caption = `% in ${GAINERS_PICK_LABEL[pick].toLowerCase()} \u00b7 ${range} ET \u00b7 $250K+`;
  const shortCaption = `${GAINERS_PICK_LABEL[pick]} \u00b7 ${range} ET \u00b7 % in session`;
  const changeWord = CHANGE_WORD[pick];
  const s = state.session?.kind === pick ? state.session : null;
  const rows: MoverRowWire[] = [];
  if (s) for (const sym of s.gainers) {
    const r = s.rows.get(sym);
    if (r) rows.push(r);
  }
  let note: string | null = null;
  if (s && rows.length === 0) {
    const start = range.split("\u2013")[0];
    note =
      s.state === "upcoming"
        ? `${SESSION_NAME[pick]} opens at ${start} ET. The list fills from the first trade.`
        : s.state === "live"
          ? `No ${SESSION_WORD[pick]} gainers yet: the list needs 100+ prints and $250K+ traded in the session.`
          : `No ${SESSION_WORD[pick]} gainers${s.date ? ` on ${dayLabel(s.date)}` : ""}.`;
  }
  return { rows, caption, shortCaption, changeWord, note };
}
