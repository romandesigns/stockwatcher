import { parseIndicators, parseLayers, TIMEFRAMES, TRADE_SIZES, type ChartLayers, type IndicatorSpec, type Timeframe } from "@stockwatcher/chart-core";
import { knownPanels, MAX_FAVORITES, MAX_TICKER_RECENTS, parsePanelOrder, samePanelOrder, dropPanel, DEFAULT_PANEL_ORDER, type PanelDrop, type PanelOrder, type PanelPage } from "@stockwatcher/shared";

// The app-level state that syncs across devices on top of chart-core's SYNC_NS (owner,
// 2026-10-18: "sync everything possible"; docs/architecture/app-state.md). Same rules as the
// chart namespaces: the server stores them opaquely, so every value read back, local or remote,
// goes through a parser here and junk from another build falls back to defaults.
//
// - `view`          what the chart shows: ticker, timeframe, profile bin. Changing the ticker
//                   on the phone moves the desktop to it.
// - `tradeQty`      the quick trade menus' share size (TRADE_SIZES).
// - `searchRecents` recently opened tickers, newest first.
// - `dashboard`     the main page's multi-chart panel: how many charts (1–4) and each slot's ticker
//                   and timeframe (owner, 2026-10-18). Which chart is selected stays per device.
// - `practice`      the practice page's own multi-chart panel (owner, 2026-12-05: "the multi
//                   charting feature on the practice page with its associated behaviours"). The
//                   dashboard's document shape, in its own namespace: the practice page reads the
//                   replay market, the dashboard the live one, and a ticker or count changed on one
//                   never moves the other (stockwatcher-live-vs-replay). Selection per device.
// - `panels`        per page: the panels switched off in Settings → Panels, and their arrangement.

export const APP_NS = {
  view: "view",
  tradeQty: "tradeQty",
  searchRecents: "searchRecents",
  dashboard: "dashboard",
  practice: "practice",
  // The Favorites panel's list (owner, 2026-10-26), in the owner's order. The server reads it
  // too: it builds the panel's rows (crates/server/src/favorites.rs, same validation).
  favorites: "favorites",
  // The colour theme (owner, 2026-12-06): "system" (default), "dark" or "light", the same on
  // every device (shared palette.ts parseThemePref reads it).
  theme: "theme",
  // What Claude last traded on the practice market through the MCP (crates/mcp writes it,
  // 2026-12-26): the practice page says so and can follow it.
  assistant: "assistant",
  // Which panels the owner switched off (Settings → Panels, 2026-12-26), per page.
  panels: "panels",
} as const;

/** The session volume profile's bin widths, the same on every client. */
export const PROFILE_BINS = [0.01, 0.02, 0.05] as const;

export interface ViewState {
  /** The ticker last opened on any device; null until one is (each client then shows its own first candidate). */
  symbol: string | null;
  timeframe: Timeframe;
  bin: number;
}

export const DEFAULT_VIEW: ViewState = { symbol: null, timeframe: "1m", bin: PROFILE_BINS[0] };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** A ticker as the wire spells it (upper case; letters, digits, `.` and `-`, e.g. BRK.B), else null. */
export function parseSymbol(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const s = raw.trim().toUpperCase();
  return /^[A-Z][A-Z0-9.-]{0,11}$/.test(s) ? s : null;
}

/**
 * The panels switched off on each page. The document is `{ dashboard: { hidden: [id], order: {side,
 * bottom} }, practice: {…} }`: one object per page, the arrangement ({@link PanelOrders}) beside
 * `hidden`, and each writer keeps what it does not own. Ids are kept as they come: a panel this build does not know
 * is another build's, and dropping it here would switch it back on there.
 */
export type HiddenPanels = Readonly<Record<PanelPage, readonly string[]>>;
const MAX_HIDDEN_PANELS = 40;

export function parseHiddenPanels(raw: unknown): HiddenPanels {
  const page = (p: PanelPage): string[] => {
    const doc = isObj(raw) ? raw[p] : null;
    const ids = isObj(doc) && Array.isArray(doc.hidden) ? doc.hidden : [];
    return [...new Set(ids.filter((id): id is string => typeof id === "string" && id.length > 0 && id.length <= 40))].slice(0, MAX_HIDDEN_PANELS);
  };
  return { dashboard: page("dashboard"), practice: page("practice") };
}

/** The document with one panel shown or hidden on one page; everything else in it is left as it is. */
export function withPanelShown(raw: unknown, page: PanelPage, id: string, shown: boolean): Record<string, unknown> {
  const doc = isObj(raw) ? raw : {};
  const rest = parseHiddenPanels(raw)[page].filter((p) => p !== id);
  return { ...doc, [page]: { ...(isObj(doc[page]) ? doc[page] : {}), hidden: shown ? rest : [...rest, id] } };
}

/**
 * Where each page's panels sit (packages/shared panels.ts `PanelOrder`). A page with no `order` has
 * the default arrangement, and going back to it removes the key rather than storing a copy, so that
 * page follows the default if a later build changes it.
 */
export type PanelOrders = Readonly<Record<PanelPage, PanelOrder>>;

export function parsePanelOrders(raw: unknown): PanelOrders {
  const page = (p: PanelPage): PanelOrder => {
    const doc = isObj(raw) ? raw[p] : null;
    return parsePanelOrder(isObj(doc) ? doc.order : null);
  };
  return { dashboard: page("dashboard"), practice: page("practice") };
}

function withPanelOrder(raw: unknown, page: PanelPage, order: PanelOrder | null): Record<string, unknown> {
  const doc = isObj(raw) ? raw : {};
  const { order: _, ...rest } = isObj(doc[page]) ? doc[page] : {};
  return { ...doc, [page]: order ? { ...rest, order } : rest };
}

/** The document with one panel of a page dropped somewhere else ({@link PanelDrop}). */
export function withPanelDropped(raw: unknown, page: PanelPage, id: string, drop: PanelDrop): Record<string, unknown> {
  const next = dropPanel(parsePanelOrders(raw)[page], id, drop);
  // A newer build's panel in it may sit anywhere: then the arrangement is kept, whatever it looks like here.
  const all = [...next.side, ...next.bottom];
  const isDefault = samePanelOrder(next, DEFAULT_PANEL_ORDER) && knownPanels(all).length === all.length;
  return withPanelOrder(raw, page, isDefault ? null : next);
}

/** The document with one page back in the default arrangement; what is switched off stays off. */
export function withPanelOrderReset(raw: unknown, page: PanelPage): Record<string, unknown> {
  return withPanelOrder(raw, page, null);
}

/** Claude's last practice trade: the ticker, and when (epoch ms, the MCP's clock). */
export interface AssistantActivity {
  symbol: string;
  at: number;
}

export function parseAssistant(raw: unknown): AssistantActivity | null {
  if (!isObj(raw)) return null;
  const symbol = parseSymbol(raw.symbol);
  return symbol && typeof raw.at === "number" && Number.isFinite(raw.at) ? { symbol, at: raw.at } : null;
}

export function parseView(raw: unknown): ViewState {
  if (!isObj(raw)) return DEFAULT_VIEW;
  return {
    symbol: parseSymbol(raw.symbol),
    timeframe: (TIMEFRAMES as readonly unknown[]).includes(raw.timeframe) ? (raw.timeframe as Timeframe) : DEFAULT_VIEW.timeframe,
    bin: (PROFILE_BINS as readonly unknown[]).includes(raw.bin) ? (raw.bin as number) : DEFAULT_VIEW.bin,
  };
}

export function parseTradeQty(raw: unknown): number {
  return (TRADE_SIZES as readonly unknown[]).includes(raw) ? (raw as number) : TRADE_SIZES[0];
}

/** The most charts the dashboard panel holds: the server's limit per connection (MAX_CHARTS_PER_CONNECTION). */
export const MAX_DASHBOARD_CHARTS = 4;

export interface DashboardSlot {
  /** The ticker loaded into this chart; null until one is (the device then shows a candidate). */
  symbol: string | null;
  timeframe: Timeframe;
  /**
   * This chart's own indicators and levels, used only while Settings → Chart → "Same indicators
   * and levels on every chart" is off; null = it follows the shared set (and starts from it when
   * first changed). Kept while linked, so unlinking again brings each chart's own set back.
   */
  indicators: IndicatorSpec[] | null;
  layers: ChartLayers | null;
}

export interface DashboardState {
  /** Charts shown, 1–MAX_DASHBOARD_CHARTS. Slots past it keep their ticker for when it grows again. */
  count: number;
  /** Always MAX_DASHBOARD_CHARTS slots. */
  slots: DashboardSlot[];
  /**
   * The paperclip toggle (owner, 2026-11-15): while on, a ticker picked anywhere loads into EVERY
   * chart shown, not only the selected one(s). Only the ticker changes; each chart keeps its own
   * timeframe, indicators and drawings. Synced like the rest of the panel.
   */
  linked: boolean;
}

const EMPTY_SLOT: DashboardSlot = { symbol: null, timeframe: "1m", indicators: null, layers: null };

export const DEFAULT_DASHBOARD: DashboardState = { count: 1, slots: Array.from({ length: MAX_DASHBOARD_CHARTS }, () => EMPTY_SLOT), linked: false };

export function parseDashboard(raw: unknown): DashboardState {
  if (!isObj(raw)) return DEFAULT_DASHBOARD;
  const count = typeof raw.count === "number" && Number.isInteger(raw.count) && raw.count >= 1 && raw.count <= MAX_DASHBOARD_CHARTS ? raw.count : DEFAULT_DASHBOARD.count;
  const list = Array.isArray(raw.slots) ? raw.slots : [];
  const slots = Array.from({ length: MAX_DASHBOARD_CHARTS }, (_, i): DashboardSlot => {
    const s = list[i];
    if (!isObj(s)) return EMPTY_SLOT;
    return {
      symbol: parseSymbol(s.symbol),
      timeframe: (TIMEFRAMES as readonly unknown[]).includes(s.timeframe) ? (s.timeframe as Timeframe) : EMPTY_SLOT.timeframe,
      indicators: Array.isArray(s.indicators) ? parseIndicators(s.indicators) : null,
      layers: isObj(s.layers) ? parseLayers(s.layers) : null,
    };
  });
  // The dashboard reads ONLY the live market (owner, 2026-11-23: the replay simulator must not
  // collide with it). The Settings → Data switch that let it read replay is gone, and a saved
  // `source: "replay"` from before is dropped here: it reads as live, and the next write of the
  // panel leaves it out. Replay data appears only on the practice page (the Chart nav item).
  return { count, slots, linked: raw.linked === true };
}

/**
 * A multi-chart panel's document: the dashboard's and the practice page's share one shape and one
 * parser, so every rule (1–4 charts, slots kept past the count, the paperclip) is the same on both.
 */
export type PanelState = DashboardState;
export type PanelSlot = DashboardSlot;
export const parsePanel = parseDashboard;

/**
 * Which of a panel's charts a screen with room for `room` of them shows: the selected chart always,
 * with its neighbours, in slot order (the phone: one chart on the Fold's cover screen, up to two
 * unfolded, owner 2026-10-19, while the panel itself may hold four from the desktop). The charts
 * not shown keep their tickers and are one tap away (the phone's chart switcher).
 */
export function visibleSlots(count: number, selected: number, room: number): number[] {
  const n = Math.max(1, Math.min(count, room));
  const sel = Math.max(0, Math.min(selected, count - 1));
  const start = Math.max(0, Math.min(sel - (n - 1), count - n));
  return Array.from({ length: n }, (_, i) => start + i);
}

/** The favorites list: valid tickers, first occurrence kept, in order, at most MAX_FAVORITES. */
export function parseFavorites(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const out: string[] = [];
  for (const r of raw) {
    const s = parseSymbol(r);
    if (s && !out.includes(s)) out.push(s);
    if (out.length >= MAX_FAVORITES) break;
  }
  return out;
}

/** The list with `symbol` added at the end, or removed when it is already there. */
export function toggledFavorites(list: readonly string[], symbol: string): string[] {
  const s = parseSymbol(symbol);
  if (!s) return [...list];
  return list.includes(s) ? list.filter((x) => x !== s) : [...list, s].slice(0, MAX_FAVORITES);
}

/** The list with `symbol` moved by `delta` places (clamped); unchanged when it is not in it. */
export function movedFavorite(list: readonly string[], symbol: string, delta: number): string[] {
  const i = list.indexOf(symbol);
  if (i < 0) return [...list];
  const j = Math.max(0, Math.min(list.length - 1, i + delta));
  const out = list.filter((x) => x !== symbol);
  out.splice(j, 0, symbol);
  return out;
}

/** Valid, de-duplicated tickers, newest first, capped like pushRecentTicker. */
export function parseSearchRecents(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const out: string[] = [];
  for (const r of raw) {
    const s = parseSymbol(r);
    if (s && !out.includes(s)) out.push(s);
    if (out.length >= MAX_TICKER_RECENTS) break;
  }
  return out;
}
