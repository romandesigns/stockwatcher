import {
  applyIndicatorColors,
  diffDrawings,
  drawingsFromDoc,
  drawingsNs,
  indicatorColorPatch,
  migrateSpecColors,
  parseChartSettings,
  parseDrawingSettings,
  parseIndicatorColors,
  parseIndicatorMemory,
  parseIndicators,
  parseLayers,
  rememberIndicators,
  resetIndicatorColorsPatch,
  stripIndicatorColors,
  SYNC_NS,
  type ChartLayers,
  type ChartSettings,
  type ColorRole,
  type Drawing,
  type DrawingSettings,
  type IndicatorColorActions,
  type IndicatorColors,
  type IndicatorSpec,
  type Timeframe,
  type ToolboxPlacement,
} from "@stockwatcher/chart-core";
import { DETECTORS_NS, HOD_FILTER_NS, detectorPatch, parseThemePref, TRADE_REVIEW_NS, parseReviewRev, type PanelDrop, type PanelPage, type ThemePref, parseDetectorSwitches, parseNoticeChartContext, pushRecentTicker, type NoticeChartContext, type AlertEventWire, type AlertsServerMessage, type AlertsStatusWire, type SettingsSync } from "@stockwatcher/shared";
import { createStore, type StoreApi } from "zustand/vanilla";
import { parsePracticeTrading, PRACTICE_TRADING_NS, type PracticeTrading } from "./practiceTrading.ts";
import { parseBrokerStatus, parseDailyLoss, parseStartingCash, parseTradingAccount, TRADING_NS, type BrokerStatus, type LiveAccount, type TradingAccount } from "./trading.ts";
import { ALERTS_NS, editedAlert, mergeActivity, parseAlertPrefs, parseAlertRules, parseAlertStates, type AlertPrefs, type AlertRule, type AlertStateWire } from "./alerts.ts";
import {
  APP_NS,
  MAX_DASHBOARD_CHARTS,
  movedFavorite,
  parseAssistant,
  parseDashboard,
  parseFavorites,
  parseHiddenPanels,
  parsePanelOrders,
  parseSearchRecents,
  toggledFavorites,
  parseSymbol,
  parseTradeQty,
  parseView,
  withPanelOrderReset,
  withPanelShown,
  withPanelDropped,
  type AssistantActivity,
  type DashboardSlot,
  type DashboardState,
  type HiddenPanels,
  type PanelOrders,
  type PanelState,
  type ViewState,
} from "./namespaces.ts";

/**
 * The two multi-chart panels (owner, 2026-12-05): the live dashboard's and the practice page's.
 * Same document shape, same rules and the same actions (PanelActions), each in its own synced
 * namespace with its own per-device selection, so nothing done on one ever moves the other.
 */
export type PanelKind = "dashboard" | "practice";

/** Where each panel lives: its synced namespace and its slices in AppState. */
export const PANEL_KEYS = {
  dashboard: { ns: APP_NS.dashboard, panel: "dashboard", selected: "dashboardSelected", selection: "dashboardSelection" },
  practice: { ns: APP_NS.practice, panel: "practice", selected: "practiceSelected", selection: "practiceSelection" },
} as const satisfies Record<PanelKind, { ns: string; panel: keyof AppState; selected: keyof AppState; selection: keyof AppState }>;

/** One panel's actions (`AppState.panels[kind]`): a stable object, the same for both panels. */
export interface PanelActions {
  /** How many charts (clamped to 1–4); the selection moves inside the new count. */
  setCount(count: number): void;
  /** Loads a ticker into one chart (and the search recents, and this device's picks). */
  setSymbol(slot: number, symbol: string): void;
  setTimeframe(slot: number, tf: Timeframe): void;
  /** One chart's own indicators / levels (used while studies are not linked). */
  setIndicators(slot: number, next: IndicatorSpec[]): void;
  setLayers(slot: number, next: ChartLayers): void;
  /** Loads a ticker into every chart while linked, else into every selected chart: one write. */
  loadIntoSelected(symbol: string): void;
  /** The paperclip toggle: link every chart to the next ticker picked. */
  setLinked(linked: boolean): void;
  /** A plain click: the selection becomes that chart alone. */
  select(slot: number): void;
  /** Shift+click: adds the chart to the selection or takes it out (never the last one). */
  toggle(slot: number): void;
}

// Every client's one store (owner, 2026-10-18: "global state in all clients"; Zustand chosen over
// Redux Toolkit). The web app, the desktop shell (the same web app) and the phone each create
// one with createAppStore and read it through a one-line `useApp` hook (zustand's useStore), so
// the state's shape and its rules live here once instead of in App.tsx and ChartScreen.tsx.
// docs/architecture/app-state.md.
//
// Three kinds of state, each with one owner:
// - SYNCED (the person's, on every device): mirrored from the settings sync engine
//   (@stockwatcher/shared settingsSync). A setter writes to the engine and the store follows the
//   engine's change event, so a local edit and another device's edit take the same path and the
//   store can never disagree with what will be sent.
// - DEVICE (this screen's layout): toolbox place, pane heights, tools shown. Persisted by the host
//   through `device.save`; the web keeps these inside its CandleChart instead (persistKey).
// - SESSION (this run only): open sheets and dialogs, the inspected candle, the shown symbol.
//
// Market data (series, tape, clock, quotes, paper state) is NOT here: chart-core's ChartStore and
// the feed hooks already hold it as external stores, and the replay clock is the server's, shared
// by every client by construction.

export interface DevicePrefs {
  toolbox: ToolboxPlacement;
  paneHeights: Record<string, number>;
  toolsVisible: boolean;
}

export interface AppState {
  // Synced.
  /**
   * The main chart's indicators. This list, `tickerIndicators` and every dashboard slot's own list
   * are shown with the GLOBAL line colours applied (`indicatorColors`, chart-core
   * applyIndicatorColors), so every chart draws a line in the same colour; their stored per-spec
   * colours are ignored once the global map exists and dropped when the list is next written.
   */
  indicators: IndicatorSpec[];
  /**
   * Every indicator line's colour, by identity and role (SYNC_NS.indicatorColors, chart-core
   * indicatorColors.ts); null until the namespace exists (until then per-spec colours apply).
   */
  indicatorColors: IndicatorColors | null;
  /**
   * The settings of indicators turned off, by id (SYNC_NS.indicatorMemory): turning one back on
   * restores them (rememberIndicators). Shared by the main chart, the dashboard charts and the
   * ticker page: an indicator's settings are the person's, whichever chart turned it off.
   */
  indicatorMemory: Record<string, IndicatorSpec>;
  /** The Insights ticker page chart's own indicators (SYNC_NS.tickerIndicators). */
  tickerIndicators: IndicatorSpec[];
  layers: ChartLayers;
  chartSettings: ChartSettings;
  /** The last chart settings change came from another device: the chart applies it without re-zooming (settings-sync.md). */
  chartSettingsFromRemote: boolean;
  drawingSettings: DrawingSettings;
  /** The ticker last opened on any device (null until one is). The chart may show another while it is outside the price band: see `shownSymbol`. */
  symbol: string | null;
  timeframe: Timeframe;
  bin: number;
  tradeQty: number;
  searchRecents: string[];
  /** The Favorites panel's tickers, in the owner's order (APP_NS.favorites). */
  favorites: string[];
  /** The shown symbol's drawings. */
  drawings: Drawing[];
  /** The dashboard's multi-chart panel: chart count and each slot's ticker and timeframe. */
  dashboard: DashboardState;
  /**
   * The practice page's multi-chart panel (APP_NS.practice; the dashboard's shape). Until the
   * namespace exists its first chart is the single practice chart's old ticker and timeframe
   * (`view`), so the upgrade keeps what was on screen.
   */
  practice: PanelState;
  /** What Claude last traded on the practice market (APP_NS.assistant); null when it never did. */
  assistant: AssistantActivity | null;
  /** The trade review's version on the server (TRADE_REVIEW_NS): when it moves, an open review reads itself again. */
  tradeReviewRev: number;
  /** Price alerts (alerts.ts), oldest first; their server-written states by id; the phone preferences. */
  alerts: AlertRule[];
  alertStates: Record<string, AlertStateWire>;
  alertPrefs: AlertPrefs;
  /** The runtime detector switches (packages/shared detectors.ts): id → on, for every device. */
  detectors: Record<string, boolean>;
  /** The HOD panel's category filter as stored (packages/shared hod.ts `parseHodFilter` reads it with the policy). */
  hodFilter: unknown;
  /** The colour theme setting (APP_NS.theme): follow the system (default), dark or light. */
  themePref: ThemePref;
  /** The panels switched off on each page (APP_NS.panels, Settings → Panels). */
  hiddenPanels: HiddenPanels;
  /** Where each page's panels sit (APP_NS.panels; dropped in the other group it moves there, in its own it swaps). */
  panelOrders: PanelOrders;
  /** Which account the live market's orders go to (Settings → Trading), and the server's word on Alpaca paper. */
  tradingAccount: TradingAccount;
  brokerStatus: BrokerStatus;
  /** What the simulator starts with, dollars (Settings → Trading). */
  simulatorCash: number;
  /** Percent of the day's opening balance whose loss stops new practice trades; 0 = never. */
  dailyLoss: number;
  /** The practice page's Trades options: size, stop, target, fee, confirm. */
  practiceTrading: PracticeTrading;

  // Server-pushed (the alerts service; not synced, not persisted: every connection gets it again).
  /** Activity, newest first (fires and hold-backs). */
  alertActivity: AlertEventWire[];
  /** Phone notifications today, the budget, registered phones; null before the first frame. */
  alertStatus: AlertsStatusWire | null;
  /** The last fire this client heard about live (not from a snapshot): hosts toast it. */
  lastFired: AlertEventWire | null;
  /**
   * Drawing alerts' fires heard live and not yet acknowledged, by alert id: the chart keeps each
   * one marked on its candle (chart-core drawingAlerts.ts) until the person acknowledges it
   * (`acknowledgeDrawingFire`). Session state on purpose: a fire seen on another device or before
   * a reload is in Activity, not re-flashed.
   */
  drawingFires: Record<string, { t: number; price: number; tone: "up" | "down" | "stop"; eventId: string }>;

  // Device.
  device: DevicePrefs | null;

  // Session.
  /** What the chart actually shows (the host decides: the synced symbol, or a fallback candidate); drawings follow it. */
  shownSymbol: string;
  inspectT: number | null;
  settingsOpen: boolean;
  searchOpen: boolean;
  tapeOpen: boolean;
  daysOpen: boolean;
  /** The dashboard chart a picked ticker loads into (0-based; always below `dashboard.count`). Per device. */
  dashboardSelected: number;
  /**
   * Every dashboard chart a picked ticker loads into, in the order they were selected; always
   * holds `dashboardSelected` (the last one added). One chart unless Shift+click added more
   * (owner, 2026-11-15). Per device and per session: like the selection itself, not synced.
   */
  dashboardSelection: readonly number[];
  /** The practice panel's selected chart and multi-selection: the dashboard's rules, its own values. */
  practiceSelected: number;
  practiceSelection: readonly number[];
  /** Each panel's actions (PanelActions), stable objects. */
  panels: Readonly<Record<PanelKind, PanelActions>>;
  /** One bounded, local event inspection; never synced or persisted with the dashboard. */
  /** A notice's frozen chart context, on the dashboard (always the live market). */
  noticeSelection: { index: number; source: "live"; context: NoticeChartContext } | null;
  /**
   * Tickers this device explicitly opened this session (a click, a tap, a search pick, a
   * notification), newest first. A host's "the ticker left the price band, show the first
   * candidate" fallback must never replace one of these (owner, 2026-10-23: the chart must always
   * show the ticker just picked; see `shownTicker`). Not synced: another device's pick still falls
   * back here like before.
   */
  picked: readonly string[];

  // Synced setters.
  /** Every indicator setter remembers what is turned off and restores what is turned back on (rememberIndicators). */
  setIndicators(next: IndicatorSpec[]): void;
  setTickerIndicators(next: IndicatorSpec[]): void;
  /** One line colour of an indicator, on every chart and device (null = back to the theme default). An entry patch. */
  setIndicatorColor(spec: IndicatorSpec, role: ColorRole, color: string | null): void;
  /** "Reset to default" for an indicator's colours: every stored role of its identity, everywhere. */
  resetIndicatorColors(spec: IndicatorSpec): void;
  /** The two above as one stable object, for every chart's `indicatorColorActions` prop. */
  indicatorColorActions: IndicatorColorActions;
  setLayers(next: ChartLayers): void;
  setChartSettings(next: ChartSettings): void;
  setDrawingSettings(next: DrawingSettings): void;
  /** Open a ticker everywhere: the synced view moves to it, it goes to the front of the recents, the readout resets. */
  openTicker(symbol: string): void;
  setTimeframe(tf: Timeframe): void;
  setBin(bin: number): void;
  setTradeQty(qty: number): void;
  setThemePref(pref: ThemePref): void;
  /** Shows or hides one dashboard panel on one page. */
  setPanelShown(page: PanelPage, panel: string, shown: boolean): void;
  /** Puts two panels of one page in each other's place. */
  dropPanel(page: PanelPage, id: string, drop: PanelDrop): void;
  /** One page's panels back where they are by default. */
  resetPanelOrder(page: PanelPage): void;
  /** Writes the shown symbol's drawings back as a per-drawing patch (never overwrites another device's edit of a different drawing). */
  setDrawings(next: Drawing[]): void;
  /** How many charts the dashboard shows (clamped to 1–4); the selection moves inside the new count. */
  setDashboardCount(count: number): void;
  /** Which market the dashboard reads (Settings → Data). */
  /** Which account the live market's chart orders go to (Settings → Trading). */
  setLiveAccount(account: LiveAccount): void;
  setSimulatorCash(dollars: number): void;
  setDailyLoss(pct: number): void;
  setPracticeTrading(change: Partial<PracticeTrading>): void;
  /** Loads a ticker into one dashboard chart (and the search recents). */
  setDashboardSymbol(slot: number, symbol: string): void;
  setDashboardTimeframe(slot: number, tf: Timeframe): void;
  /** One dashboard chart's own indicators / levels (used while studies are not linked). */
  setDashboardIndicators(slot: number, next: IndicatorSpec[]): void;
  setDashboardLayers(slot: number, next: ChartLayers): void;
  /**
   * Loads a ticker into the selected dashboard chart(s): every chart shown while the panel is
   * linked (`dashboard.linked`), otherwise every chart in `dashboardSelection`. Only the ticker
   * changes; each chart keeps its timeframe, indicators and drawings.
   */
  loadIntoSelected(symbol: string): void;
  /** The paperclip toggle: link every chart to the next ticker picked (synced with the panel). */
  setDashboardLinked(linked: boolean): void;
  selectNotice(context?: NoticeChartContext): void;
  /** Puts a ticker at the top of the search recents only (the phone's chart modal: it opens a ticker without loading it into any chart). */
  rememberTicker(symbol: string): void;
  /** Adds a ticker to the end of the favorites, or removes it when it is there (the star toggles). */
  toggleFavorite(symbol: string): void;
  /** Moves a favorite up (−1) or down (+1) in the list. */
  moveFavorite(symbol: string, delta: number): void;
  /** Adds an alert (or puts a deleted one back: Undo), written as one entry of `alerts`. The sessions picked become the next alert's default. */
  saveAlert(rule: AlertRule): void;
  /** Edits an alert: `editedAt` moves on, so the server re-arms it (a dragged line, the form). */
  updateAlert(id: string, patch: Partial<Omit<AlertRule, "id" | "createdAt" | "editedAt">>): void;
  removeAlert(id: string): void;
  /** Snoozes (until epoch ms) or un-snoozes (null) without re-arming. */
  snoozeAlert(id: string, until: number | null): void;
  setAlertPrefs(next: AlertPrefs): void;
  /** Switches a shipped detector on or off for every device (the server holds its alerts at once). */
  setDetectorOn(id: string, on: boolean): void;
  setHodFilter(next: { on: string[] }): void;
  /** A frame from the alerts service (the feed routes them here, whatever page is open). */
  applyAlertsMessage(m: AlertsServerMessage): void;
  /** Clears a drawing alert's fire marker (the toast's or banner's acknowledge, the alerts list). */
  acknowledgeDrawingFire(alertId: string): void;

  // Device setters (a no-op on a store without a device slice).
  setToolbox(p: ToolboxPlacement): void;
  setPaneHeights(h: Record<string, number>): void;
  setToolsVisible(v: boolean): void;

  // Session setters.
  showSymbol(symbol: string): void;
  setInspectT(t: number | null): void;
  setSettingsOpen(open: boolean): void;
  setSearchOpen(open: boolean): void;
  setTapeOpen(open: boolean): void;
  setDaysOpen(open: boolean): void;
  /** Selects one chart: the selection becomes that chart alone (a plain click). */
  selectDashboardChart(slot: number): void;
  /**
   * Shift+click: adds the chart to the selection, or takes it out when it is in it (never the last
   * one: a selection is never empty). An added chart becomes `dashboardSelected`.
   */
  toggleDashboardChart(slot: number): void;
}

/** One symbol's drawings as an external store, for screens that show several symbols at once (the dashboard). */
export interface DrawingsHandle {
  subscribe(onChange: () => void): () => void;
  get(): Drawing[];
  /** Written back as a per-drawing patch, like `setDrawings`. */
  set(next: Drawing[]): void;
}

export interface AppStoreOptions {
  /** The client's one settings engine (cached, attached to the socket by the feed). */
  sync: SettingsSync;
  /** This screen's layout, already loaded, and where to persist a change. Omit to keep layout out of the store (the web's CandleChart owns it). */
  device?: { initial: DevicePrefs; save: <K extends keyof DevicePrefs>(key: K, value: DevicePrefs[K]) => void };
  /**
   * Values this device kept locally before they synced (search recents, the trade size). Seeded
   * `ifAbsent` once, only while the engine knows nothing for that namespace: the first device to
   * connect makes its value the shared one, as chart-core's migrateLegacySettings does.
   */
  legacy?: { searchRecents?: unknown; tradeQty?: unknown; tickerIndicators?: unknown };
}

export type AppStore = StoreApi<AppState> & {
  /** Stops following the engine (tests, a hot reload). */
  dispose(): void;
  /** Any symbol's drawings, synced (one handle per symbol, reused). */
  drawingsFor(symbol: string): DrawingsHandle;
};

/** The synced slices, read from the engine. */
function syncedFrom(sync: SettingsSync, shownSymbol: string) {
  const view = parseView(sync.get(APP_NS.view));
  const colors = parseIndicatorColors(sync.get(SYNC_NS.indicatorColors));
  return {
    indicators: applyIndicatorColors(parseIndicators(sync.get(SYNC_NS.indicators)), colors),
    indicatorColors: colors,
    indicatorMemory: parseIndicatorMemory(sync.get(SYNC_NS.indicatorMemory)),
    tickerIndicators: applyIndicatorColors(parseIndicators(sync.get(SYNC_NS.tickerIndicators)), colors),
    layers: parseLayers(sync.get(SYNC_NS.layers)),
    chartSettings: parseChartSettings(sync.get(SYNC_NS.chartSettings)),
    chartSettingsFromRemote: sync.origin(SYNC_NS.chartSettings) === "remote",
    drawingSettings: parseDrawingSettings(sync.get(SYNC_NS.drawingSettings)),
    symbol: view.symbol,
    timeframe: view.timeframe,
    bin: view.bin,
    tradeQty: parseTradeQty(sync.get(APP_NS.tradeQty)),
    searchRecents: parseSearchRecents(sync.get(APP_NS.searchRecents)),
    favorites: parseFavorites(sync.get(APP_NS.favorites)),
    drawings: shownSymbol ? drawingsFromDoc(sync.get(drawingsNs(shownSymbol))) : [],
    dashboard: coloredDashboard(parseDashboard(sync.get(APP_NS.dashboard)), colors),
    practice: coloredDashboard(readPanel(sync, "practice"), colors),
    assistant: parseAssistant(sync.get(APP_NS.assistant)),
    tradeReviewRev: parseReviewRev(sync.get(TRADE_REVIEW_NS)),
    alerts: parseAlertRules(sync.get(ALERTS_NS.rules)),
    alertStates: parseAlertStates(sync.get(ALERTS_NS.state)),
    alertPrefs: parseAlertPrefs(sync.get(ALERTS_NS.prefs)),
    detectors: parseDetectorSwitches(sync.get(DETECTORS_NS)),
    hodFilter: sync.get(HOD_FILTER_NS) ?? null,
    themePref: parseThemePref(sync.get(APP_NS.theme)),
    hiddenPanels: parseHiddenPanels(sync.get(APP_NS.panels)),
    panelOrders: parsePanelOrders(sync.get(APP_NS.panels)),
    tradingAccount: parseTradingAccount(sync.get(TRADING_NS.account)),
    brokerStatus: parseBrokerStatus(sync.get(TRADING_NS.status)),
    simulatorCash: parseStartingCash(sync.get(TRADING_NS.simulator)),
    dailyLoss: parseDailyLoss(sync.get(TRADING_NS.simulator)),
    practiceTrading: parsePracticeTrading(sync.get(PRACTICE_TRADING_NS)),
  };
}

/**
 * A panel's document as the engine holds it. The practice page showed one chart on the shared
 * `view` before it had a panel (until 2026-12-05): with no practice document yet its first chart
 * starts on that ticker and timeframe, so the upgrade never changes what was on screen, and the
 * first write of the panel stores it.
 */
function readPanel(sync: SettingsSync, kind: PanelKind): PanelState {
  const raw = sync.get(PANEL_KEYS[kind].ns);
  const panel = parseDashboard(raw);
  if (kind !== "practice" || raw !== undefined) return panel;
  const v = parseView(sync.get(APP_NS.view));
  return v.symbol ? { ...panel, slots: panel.slots.map((s, i) => (i === 0 ? { ...s, symbol: v.symbol, timeframe: v.timeframe } : s)) } : panel;
}

/** The dashboard with the global colours applied to each slot's own indicator list. */
function coloredDashboard(d: DashboardState, colors: IndicatorColors | null): DashboardState {
  if (!colors || !d.slots.some((s) => s.indicators?.length)) return d;
  return { ...d, slots: d.slots.map((s) => (s.indicators ? { ...s, indicators: applyIndicatorColors(s.indicators, colors) } : s)) };
}

/**
 * The one-time migration of per-spec colours into `indicatorColors` (chart-core
 * migrateSpecColors): while this device knows no global map, every per-spec colour it holds is
 * queued as an `ifAbsent` seed. The first device to connect makes its colours the global ones; on
 * the others the server's map wins and the seed is dropped. Nothing to migrate, nothing seeded.
 * Run at start, whenever a list arrives before the map does, and before every indicator or colour
 * write (with the list being written, latest of all), so a write that drops per-spec colours can
 * never get ahead of their seed.
 */
function seedIndicatorColors(sync: SettingsSync, incoming: readonly IndicatorSpec[] = []): void {
  if (sync.get(SYNC_NS.indicatorColors) !== undefined) return;
  const slots = [...parseDashboard(sync.get(APP_NS.dashboard)).slots, ...parseDashboard(sync.get(APP_NS.practice)).slots].map((s) => s.indicators ?? []);
  const memory = Object.values(parseIndicatorMemory(sync.get(SYNC_NS.indicatorMemory)));
  // Oldest first, the main chart last: there are no per-spec timestamps, so the main list, the
  // one most likely edited most recently, wins a conflict (indicatorColors.ts).
  const map = migrateSpecColors([memory, ...slots, parseIndicators(sync.get(SYNC_NS.tickerIndicators)), parseIndicators(sync.get(SYNC_NS.indicators)), incoming]);
  if (Object.keys(map).length) sync.seed(SYNC_NS.indicatorColors, map);
}

/** How many explicit picks are remembered (`AppState.picked`). */
const MAX_PICKED = 32;

function pushPicked(list: readonly string[], symbol: string): readonly string[] {
  if (list[0] === symbol) return list;
  return [symbol, ...list.filter((s) => s !== symbol)].slice(0, MAX_PICKED);
}

/**
 * What a chart shows for the ticker it was given: that ticker, unless it is no longer a candidate
 * (it traded out of the server's price band), in which case the first candidate. A ticker this
 * device explicitly opened (`picked`) is always shown as asked (owner, 2026-10-23): a click on a
 * Runners notification, a panel row or a search result for a ticker the candidate list (polled)
 * did not hold yet showed the first candidate instead, i.e. some other chart.
 */
export function shownTicker(current: string, candidates: readonly string[], picked: readonly string[] = []): string {
  if (candidates.length === 0 || candidates.includes(current) || picked.includes(current)) return current;
  return candidates[0]!;
}

export function createAppStore({ sync, device, legacy }: AppStoreOptions): AppStore {
  if (legacy) {
    if (sync.get(APP_NS.searchRecents) === undefined && legacy.searchRecents !== undefined && legacy.searchRecents !== null) {
      const recents = parseSearchRecents(legacy.searchRecents);
      if (recents.length) sync.seed(APP_NS.searchRecents, recents);
    }
    if (sync.get(APP_NS.tradeQty) === undefined && legacy.tradeQty !== undefined && legacy.tradeQty !== null) {
      sync.seed(APP_NS.tradeQty, parseTradeQty(legacy.tradeQty));
    }
    if (sync.get(SYNC_NS.tickerIndicators) === undefined && Array.isArray(legacy.tickerIndicators)) {
      const specs = parseIndicators(legacy.tickerIndicators);
      if (specs.length) sync.seed(SYNC_NS.tickerIndicators, specs);
    }
  }

  // An indicator list change, with the turned-off settings remembered and the turned-on ones
  // restored. Read from the engine, not the slices, so two quick toggles both land; the memory is
  // written as an entry patch, so two devices turning off different indicators keep both.
  const withMemory = (prev: readonly IndicatorSpec[], next: readonly IndicatorSpec[]): IndicatorSpec[] => {
    const r = rememberIndicators(prev, parseIndicators(next), parseIndicatorMemory(sync.get(SYNC_NS.indicatorMemory)));
    if (Object.keys(r.set).length || r.remove.length) sync.patch(SYNC_NS.indicatorMemory, r.set, r.remove);
    return r.specs;
  };
  // Lists are written without per-spec colours (they are global now), after the migration seed.
  const writeIndicators = (ns: string, next: readonly IndicatorSpec[]) => {
    seedIndicatorColors(sync, next);
    sync.set(ns, stripIndicatorColors(withMemory(stripIndicatorColors(parseIndicators(sync.get(ns))), stripIndicatorColors(next))));
  };
  seedIndicatorColors(sync);

  const currentView = (): ViewState => parseView(sync.get(APP_NS.view));
  const writeView = (patch: Partial<ViewState>) => sync.set(APP_NS.view, { ...currentView(), ...patch });
  // Only the page that changed is written: a client that was offline (or has not had its snapshot
  // yet) would otherwise send its old copy of the other page too, and bring back panels the owner
  // had hidden there from another device.
  const savePanels = (page: PanelPage, next: Record<string, unknown>) => sync.patch(APP_NS.panels, { [page]: next[page] });
  const writeSlot = (kind: PanelKind, slot: number, patch: Partial<DashboardSlot>) => {
    if (!Number.isInteger(slot) || slot < 0 || slot >= MAX_DASHBOARD_CHARTS) return;
    const d = readPanel(sync, kind);
    sync.set(PANEL_KEYS[kind].ns, { ...d, slots: d.slots.map((s, i) => (i === slot ? { ...s, ...patch } : s)) });
  };
  // One ticker into one or more charts, as ONE write of the panel document (several charts linked or
  // multi-selected change together, never one by one), one recents entry and one explicit pick.
  // Only `symbol` is patched: each chart keeps its own timeframe, indicators and layers. A notice's
  // frozen context belongs to a dashboard chart (live only), so only a dashboard write clears it.
  const setSymbolIn = (kind: PanelKind, targets: readonly number[], raw: string) => {
    const symbol = parseSymbol(raw);
    if (!symbol) return;
    const slots = new Set(targets.filter((i) => Number.isInteger(i) && i >= 0 && i < MAX_DASHBOARD_CHARTS));
    if (slots.size === 0) return;
    sync.set(APP_NS.searchRecents, pushRecentTicker(store.getState().searchRecents, symbol));
    const d = readPanel(sync, kind);
    sync.set(PANEL_KEYS[kind].ns, { ...d, slots: d.slots.map((s, i) => (slots.has(i) ? { ...s, symbol } : s)) });
    const st = store.getState();
    const clearsNotice = kind === "dashboard" && st.noticeSelection && slots.has(st.noticeSelection.index);
    store.setState({ picked: pushPicked(st.picked, symbol), ...(clearsNotice ? { noticeSelection: null } : {}) });
  };
  // The selection slices of one panel, read and written by kind.
  const selectionOf = (kind: PanelKind) => {
    const s = store.getState();
    return kind === "dashboard"
      ? { panel: s.dashboard, selected: s.dashboardSelected, selection: s.dashboardSelection }
      : { panel: s.practice, selected: s.practiceSelected, selection: s.practiceSelection };
  };
  const setSelection = (kind: PanelKind, selected: number, selection: readonly number[]) =>
    store.setState(kind === "dashboard" ? { dashboardSelected: selected, dashboardSelection: selection } : { practiceSelected: selected, practiceSelection: selection });
  const panelActions = (kind: PanelKind): PanelActions => ({
    setCount: (raw) => {
      const count = Math.min(MAX_DASHBOARD_CHARTS, Math.max(1, Math.round(raw)));
      sync.set(PANEL_KEYS[kind].ns, { ...readPanel(sync, kind), count });
    },
    setSymbol: (slot, raw) => setSymbolIn(kind, [slot], raw),
    setTimeframe: (slot, timeframe) => writeSlot(kind, slot, { timeframe }),
    setIndicators: (slot, next) => {
      // An unlinked chart starts from the shared list (DashboardSlot.indicators null).
      const own = readPanel(sync, kind).slots[slot]?.indicators;
      seedIndicatorColors(sync, next);
      writeSlot(kind, slot, { indicators: stripIndicatorColors(withMemory(stripIndicatorColors(own ?? parseIndicators(sync.get(SYNC_NS.indicators))), stripIndicatorColors(next))) });
    },
    setLayers: (slot, next) => writeSlot(kind, slot, { layers: parseLayers(next) }),
    loadIntoSelected: (symbol) => {
      const { panel, selection } = selectionOf(kind);
      setSymbolIn(kind, panel.linked ? Array.from({ length: panel.count }, (_, i) => i) : selection, symbol);
    },
    setLinked: (linked) => sync.set(PANEL_KEYS[kind].ns, { ...readPanel(sync, kind), linked: linked === true }),
    select: (slot) => {
      if (Number.isInteger(slot) && slot >= 0 && slot < selectionOf(kind).panel.count) setSelection(kind, slot, [slot]);
    },
    toggle: (slot) => {
      const { panel, selected, selection } = selectionOf(kind);
      if (!Number.isInteger(slot) || slot < 0 || slot >= panel.count) return;
      if (!selection.includes(slot)) return setSelection(kind, slot, [...selection, slot]);
      if (selection.length === 1) return;
      const rest = selection.filter((i) => i !== slot);
      setSelection(kind, selected === slot ? rest[rest.length - 1]! : selected, rest);
    },
  });
  const panels: Record<PanelKind, PanelActions> = { dashboard: panelActions("dashboard"), practice: panelActions("practice") };
  // Another device (or this one) changed a panel's document: the selection keeps only charts still shown (never empty).
  const clampedSelection = (count: number, selected: number, selection: readonly number[]) => {
    const sel = Math.min(selected, count - 1);
    const kept = selection.filter((i) => i < count);
    return { selected: sel, selection: kept.includes(sel) ? kept : [...kept, sel] };
  };

  const store = createStore<AppState>()((set, get) => ({
    ...syncedFrom(sync, ""),
    device: device?.initial ?? null,
    shownSymbol: "",
    inspectT: null,
    settingsOpen: false,
    searchOpen: false,
    tapeOpen: false,
    daysOpen: false,
    dashboardSelected: 0,
    dashboardSelection: [0],
    practiceSelected: 0,
    practiceSelection: [0],
    panels,
    noticeSelection: null,
    picked: [],
    alertActivity: [],
    alertStatus: null,
    lastFired: null,
    drawingFires: {},

    setIndicators: (next) => writeIndicators(SYNC_NS.indicators, next),
    setTickerIndicators: (next) => writeIndicators(SYNC_NS.tickerIndicators, next),
    setIndicatorColor: (spec, role, color) => {
      seedIndicatorColors(sync);
      const p = indicatorColorPatch(spec, role, color);
      sync.patch(SYNC_NS.indicatorColors, p.set, p.remove);
    },
    resetIndicatorColors: (spec) => {
      seedIndicatorColors(sync);
      sync.patch(SYNC_NS.indicatorColors, {}, resetIndicatorColorsPatch(spec, parseIndicatorColors(sync.get(SYNC_NS.indicatorColors))));
    },
    indicatorColorActions: {
      set: (spec, role, color) => get().setIndicatorColor(spec, role, color),
      reset: (spec) => get().resetIndicatorColors(spec),
    },
    setLayers: (next) => sync.set(SYNC_NS.layers, next),
    setChartSettings: (next) => sync.set(SYNC_NS.chartSettings, next),
    setDrawingSettings: (next) => sync.set(SYNC_NS.drawingSettings, next),
    openTicker: (raw) => {
      const symbol = parseSymbol(raw);
      if (!symbol) return;
      sync.set(APP_NS.searchRecents, pushRecentTicker(get().searchRecents, symbol));
      writeView({ symbol });
      set({ inspectT: null, picked: pushPicked(get().picked, symbol) });
    },
    rememberTicker: (raw) => {
      const symbol = parseSymbol(raw);
      if (symbol) sync.set(APP_NS.searchRecents, pushRecentTicker(get().searchRecents, symbol));
    },
    setTimeframe: (timeframe) => {
      writeView({ timeframe });
      set({ inspectT: null });
    },
    setBin: (bin) => writeView({ bin }),
    setTradeQty: (qty) => sync.set(APP_NS.tradeQty, parseTradeQty(qty)),
    setThemePref: (pref) => sync.set(APP_NS.theme, parseThemePref(pref)),
    setPanelShown: (page, panel, shown) => savePanels(page, withPanelShown(sync.get(APP_NS.panels), page, panel, shown)),
    dropPanel: (page, id, drop) => savePanels(page, withPanelDropped(sync.get(APP_NS.panels), page, id, drop)),
    resetPanelOrder: (page) => savePanels(page, withPanelOrderReset(sync.get(APP_NS.panels), page)),
    setDrawings: (next) => {
      const ns = get().shownSymbol ? drawingsNs(get().shownSymbol) : null;
      if (!ns) return;
      const p = diffDrawings(sync.get(ns), next);
      if (p) sync.patch(ns, p.set, p.remove);
    },
    setDashboardCount: panels.dashboard.setCount,
    setLiveAccount: (account) => {
      sync.set(TRADING_NS.account, { live: account === "alpaca_paper" ? "alpaca_paper" : "simulator" });
    },
    setSimulatorCash: (dollars) => {
      sync.set(TRADING_NS.simulator, { startingCash: parseStartingCash({ startingCash: dollars }), dailyLossPct: parseDailyLoss(sync.get(TRADING_NS.simulator)) });
    },
    setPracticeTrading: (change) => sync.set(PRACTICE_TRADING_NS, parsePracticeTrading({ ...parsePracticeTrading(sync.get(PRACTICE_TRADING_NS)), ...change })),
    setDailyLoss: (pct) => {
      sync.set(TRADING_NS.simulator, { startingCash: parseStartingCash(sync.get(TRADING_NS.simulator)), dailyLossPct: parseDailyLoss({ dailyLossPct: pct }) });
    },
    setDashboardSymbol: panels.dashboard.setSymbol,
    // Read from the engine, not the slice, so two quick toggles both land.
    toggleFavorite: (symbol) => sync.set(APP_NS.favorites, toggledFavorites(parseFavorites(sync.get(APP_NS.favorites)), symbol)),
    moveFavorite: (symbol, delta) => sync.set(APP_NS.favorites, movedFavorite(parseFavorites(sync.get(APP_NS.favorites)), symbol, delta)),
    setDashboardTimeframe: panels.dashboard.setTimeframe,
    setDashboardIndicators: panels.dashboard.setIndicators,
    setDashboardLayers: panels.dashboard.setLayers,
    loadIntoSelected: panels.dashboard.loadIntoSelected,
    setDashboardLinked: panels.dashboard.setLinked,
    selectNotice: (raw) => {
      const s = get();
      const context = parseNoticeChartContext(raw, s.dashboard.slots[s.dashboardSelected]?.symbol ?? undefined);
      set({ noticeSelection: context ? { index: s.dashboardSelected, source: "live", context } : null });
    },
    saveAlert: (rule) => {
      sync.patch(ALERTS_NS.rules, { [rule.id]: rule });
      const prefs = get().alertPrefs;
      if (rule.sessions.length && rule.sessions.join() !== prefs.sessions.join()) sync.set(ALERTS_NS.prefs, { ...prefs, sessions: rule.sessions });
    },
    updateAlert: (id, patch) => {
      const cur = get().alerts.find((a) => a.id === id);
      if (cur) sync.patch(ALERTS_NS.rules, { [id]: editedAlert(cur, patch) });
    },
    removeAlert: (id) => sync.patch(ALERTS_NS.rules, {}, [id]),
    snoozeAlert: (id, until) => {
      const cur = get().alerts.find((a) => a.id === id);
      // Not an edit: snoozing keeps the state (a cooling alert stays cooling under the snooze).
      if (cur) sync.patch(ALERTS_NS.rules, { [id]: { ...cur, snoozeUntil: until } });
    },
    setAlertPrefs: (next) => sync.set(ALERTS_NS.prefs, next),
    // An entry patch: another device's flip of another detector survives.
    setDetectorOn: (id, on) => sync.patch(DETECTORS_NS, detectorPatch(id, on)),
    setHodFilter: (next) => sync.set(HOD_FILTER_NS, next),
    applyAlertsMessage: (m) => {
      switch (m.type) {
        case "alerts.history": {
          const { type: _t, events, ...status } = m;
          set({ alertActivity: mergeActivity([], Array.isArray(events) ? events : [], true), alertStatus: status });
          return;
        }
        case "alerts.status": {
          const { type: _t, ...status } = m;
          set({ alertStatus: status });
          return;
        }
        case "alert.fired": {
          const s = get().alertStatus;
          const e = m.event;
          const tone = e.tone === "up" || e.tone === "down" || e.tone === "stop" ? e.tone : null;
          set({
            alertActivity: mergeActivity(get().alertActivity, [e], false),
            lastFired: e,
            ...(s && typeof m.phoneToday === "number" ? { alertStatus: { ...s, phoneToday: m.phoneToday } } : {}),
            ...(tone && typeof e.price === "number" ? { drawingFires: { ...get().drawingFires, [e.alertId]: { t: e.t, price: e.price, tone, eventId: e.id } } } : {}),
          });
          return;
        }
        case "alert.held":
        case "alert.updated":
          set({ alertActivity: mergeActivity(get().alertActivity, [m.event], false) });
          return;
      }
    },

    acknowledgeDrawingFire: (alertId) => {
      const cur = get().drawingFires;
      if (!(alertId in cur)) return;
      const { [alertId]: _gone, ...rest } = cur;
      set({ drawingFires: rest });
    },

    setToolbox: (toolbox) => updateDevice("toolbox", toolbox),
    setPaneHeights: (paneHeights) => updateDevice("paneHeights", paneHeights),
    setToolsVisible: (toolsVisible) => updateDevice("toolsVisible", toolsVisible),

    showSymbol: (shownSymbol) => {
      if (shownSymbol === get().shownSymbol) return;
      set({ shownSymbol, drawings: shownSymbol ? drawingsFromDoc(sync.get(drawingsNs(shownSymbol))) : [] });
    },
    setInspectT: (inspectT) => set({ inspectT }),
    setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
    setSearchOpen: (searchOpen) => set({ searchOpen }),
    setTapeOpen: (tapeOpen) => set({ tapeOpen }),
    setDaysOpen: (daysOpen) => set({ daysOpen }),
    selectDashboardChart: panels.dashboard.select,
    toggleDashboardChart: panels.dashboard.toggle,
  }));

  function updateDevice<K extends keyof DevicePrefs>(key: K, value: DevicePrefs[K]) {
    const cur = store.getState().device;
    if (!cur || !device) return;
    store.setState({ device: { ...cur, [key]: value } });
    device.save(key, value);
  }

  // Follow the engine: a local edit (optimistic) and another device's edit both arrive here.
  // Only the slice whose namespace changed is re-read, so an unrelated namespace (another
  // symbol's drawings) never re-renders anything.
  const colorsNow = () => store.getState().indicatorColors;
  const unsubscribe = sync.subscribe((ns) => {
    const s = store.getState();
    // A list (or the memory) arriving before any global map may carry per-spec colours to migrate.
    // After a microtask: a snapshot announces its namespaces one by one, and the seed must see all
    // of them (a write in between seeds synchronously itself, so it cannot run ahead of it).
    if (s.indicatorColors === null && (ns === SYNC_NS.indicators || ns === SYNC_NS.tickerIndicators || ns === SYNC_NS.indicatorMemory || ns === APP_NS.dashboard || ns === APP_NS.practice)) queueMicrotask(() => seedIndicatorColors(sync));
    switch (ns) {
      case SYNC_NS.indicators:
        return store.setState({ indicators: applyIndicatorColors(parseIndicators(sync.get(ns)), colorsNow()) });
      case SYNC_NS.indicatorMemory:
        return store.setState({ indicatorMemory: parseIndicatorMemory(sync.get(ns)) });
      case SYNC_NS.tickerIndicators:
        return store.setState({ tickerIndicators: applyIndicatorColors(parseIndicators(sync.get(ns)), colorsNow()) });
      case SYNC_NS.indicatorColors: {
        // A colour changed (on this device or another): every chart's list is re-coloured.
        const colors = parseIndicatorColors(sync.get(ns));
        return store.setState({
          indicatorColors: colors,
          indicators: applyIndicatorColors(parseIndicators(sync.get(SYNC_NS.indicators)), colors),
          tickerIndicators: applyIndicatorColors(parseIndicators(sync.get(SYNC_NS.tickerIndicators)), colors),
          dashboard: coloredDashboard(parseDashboard(sync.get(APP_NS.dashboard)), colors),
          practice: coloredDashboard(readPanel(sync, "practice"), colors),
        });
      }
      case SYNC_NS.layers:
        return store.setState({ layers: parseLayers(sync.get(ns)) });
      case SYNC_NS.chartSettings:
        return store.setState({ chartSettings: parseChartSettings(sync.get(ns)), chartSettingsFromRemote: sync.origin(ns) === "remote" });
      case SYNC_NS.drawingSettings:
        return store.setState({ drawingSettings: parseDrawingSettings(sync.get(ns)) });
      case APP_NS.tradeQty:
        return store.setState({ tradeQty: parseTradeQty(sync.get(ns)) });
      case APP_NS.theme:
        return store.setState({ themePref: parseThemePref(sync.get(ns)) });
      case APP_NS.panels:
        return store.setState({ hiddenPanels: parseHiddenPanels(sync.get(ns)), panelOrders: parsePanelOrders(sync.get(ns)) });
      // These three were read at start-up only until 2026-12-27, so a page kept the values it had
      // loaded with (a fresh browser: the defaults) whatever was saved, here or elsewhere.
      case TRADING_NS.simulator:
        return store.setState({ simulatorCash: parseStartingCash(sync.get(ns)), dailyLoss: parseDailyLoss(sync.get(ns)) });
      case PRACTICE_TRADING_NS:
        return store.setState({ practiceTrading: parsePracticeTrading(sync.get(ns)) });
      case TRADING_NS.account:
        return store.setState({ tradingAccount: parseTradingAccount(sync.get(ns)) });
      case TRADING_NS.status:
        return store.setState({ brokerStatus: parseBrokerStatus(sync.get(ns)) });
      case APP_NS.assistant:
        return store.setState({ assistant: parseAssistant(sync.get(ns)) });
      case TRADE_REVIEW_NS:
        return store.setState({ tradeReviewRev: parseReviewRev(sync.get(ns)) });
      case APP_NS.searchRecents:
        return store.setState({ searchRecents: parseSearchRecents(sync.get(ns)) });
      case APP_NS.favorites:
        return store.setState({ favorites: parseFavorites(sync.get(ns)) });
      case ALERTS_NS.rules:
        return store.setState({ alerts: parseAlertRules(sync.get(ns)) });
      case ALERTS_NS.state:
        return store.setState({ alertStates: parseAlertStates(sync.get(ns)) });
      case ALERTS_NS.prefs:
        return store.setState({ alertPrefs: parseAlertPrefs(sync.get(ns)) });
      case DETECTORS_NS:
        return store.setState({ detectors: parseDetectorSwitches(sync.get(ns)) });
      case HOD_FILTER_NS:
        return store.setState({ hodFilter: sync.get(ns) ?? null });
      case APP_NS.dashboard: {
        // The old Settings → Data choice (`source`, removed 2026-11-23: the dashboard is live
        // only) is taken out of the synced panel, so an older client still reading it falls back
        // to live too. After a microtask, as the colour seed: never a write inside a snapshot's
        // announcement. Every other field is kept as it is.
        if (hasDashboardSource(sync.get(ns))) queueMicrotask(() => dropDashboardSource(sync));
        const dashboard = coloredDashboard(parseDashboard(sync.get(ns)), colorsNow());
        // Fewer charts (from any device): the selection stays on a chart that is still shown.
        const n = s.noticeSelection;
        const keepNotice = n && n.index < dashboard.count && dashboard.slots[n.index]?.symbol === n.context.symbol;
        // Fewer charts: the selection keeps only charts still shown (never empty).
        const { selected: dashboardSelected, selection: dashboardSelection } = clampedSelection(dashboard.count, s.dashboardSelected, s.dashboardSelection);
        return store.setState({ dashboard, dashboardSelected, dashboardSelection, ...(n && !keepNotice ? { noticeSelection: null } : {}) });
      }
      case APP_NS.practice: {
        const practice = coloredDashboard(readPanel(sync, "practice"), colorsNow());
        const { selected: practiceSelected, selection: practiceSelection } = clampedSelection(practice.count, s.practiceSelected, s.practiceSelection);
        return store.setState({ practice, practiceSelected, practiceSelection });
      }
      case APP_NS.view: {
        const v = parseView(sync.get(ns));
        // No practice document yet: its first chart still follows the old single chart's view (readPanel).
        const practice = sync.get(APP_NS.practice) === undefined ? { practice: coloredDashboard(readPanel(sync, "practice"), colorsNow()) } : {};
        if (v.symbol === s.symbol && v.timeframe === s.timeframe && v.bin === s.bin) return;
        // Another ticker or timeframe (from any device): the inspected candle no longer exists.
        const moved = v.symbol !== s.symbol || v.timeframe !== s.timeframe;
        return store.setState({ symbol: v.symbol, timeframe: v.timeframe, bin: v.bin, ...practice, ...(moved ? { inspectT: null } : {}) });
      }
      default:
        if (s.shownSymbol && ns === drawingsNs(s.shownSymbol)) store.setState({ drawings: drawingsFromDoc(sync.get(ns)) });
    }
  });

  // Per-symbol drawing handles for the dashboard's charts, built on the engine's memoized views.
  const handles = new Map<string, DrawingsHandle>();
  const drawingsFor = (raw: string): DrawingsHandle => {
    const symbol = raw.trim().toUpperCase();
    let h = handles.get(symbol);
    if (!h) {
      const ns = drawingsNs(symbol);
      const view = sync.view(ns, drawingsFromDoc);
      h = {
        subscribe: view.subscribe,
        get: view.get,
        set: (next) => {
          if (!symbol) return;
          const p = diffDrawings(sync.get(ns), next);
          if (p) sync.patch(ns, p.set, p.remove);
        },
      };
      handles.set(symbol, h);
    }
    return h;
  };

  return Object.assign(store, { dispose: unsubscribe, drawingsFor });
}

/** A synced dashboard document that still carries the removed `source` field. */
function hasDashboardSource(raw: unknown): raw is Record<string, unknown> {
  return typeof raw === "object" && raw !== null && !Array.isArray(raw) && "source" in raw;
}

/** Rewrites the synced dashboard without `source` (see the APP_NS.dashboard case). */
function dropDashboardSource(sync: SettingsSync): void {
  const raw = sync.get(APP_NS.dashboard);
  if (!hasDashboardSource(raw)) return;
  const { source: _source, ...rest } = raw;
  sync.set(APP_NS.dashboard, rest);
}
