import {
  createChartRouter,
  createSnapshotWatch,
  createServerIndicators,
  parseChartMessage,
  parsePaperMessage,
  type ChartIndicatorsSet,
  type ChartMessage,
  type ChartSubscribe,
  type ChartTapeSet,
  type ChartUnsubscribe,
  type IndicatorDemand,
  type OrderCancel,
  type OrderModify,
  type OrderPlace,
  type PaperMessage,
  type PaperState,
  type ReplayControl,
  type ServerIndicatorsChannel,
  type Timeframe,
  type WireWish,
} from "@stockwatcher/chart-core";
import { createAiChannel, AI_FEATURE, type AiChannel, createDetectionChannel, createHodChannel, HOD_FEATURE, type HodChannel, createPendingChannel, PENDING_FEATURE, type PendingChannel, createPrewatchChannel, createOpportunitiesChannel, OPPORTUNITIES_FEATURE, type OpportunitiesChannel, PREWATCH_FEATURE, type PrewatchChannel, isPracticeNoticeFrame, parsePracticeNotice, type NoticeStream, type PracticeNoticeMessage, type RunnersNoticeMessage, createFavoritesChannel, createMoversChannel, createPressureChannel, createQuoteSearchChannel, createRocketChannel, createRossChannel, createNoticesChannel, createSymbolsChannel, createTickerChannel, createWsClient, hasFeature, CHART_COALESCE_FEATURE, CLOCK_FEATURE, INDICATORS_FEATURE, INSIGHTS_TICKER_FEATURE, INSIGHTS_TICKER_INDICATORS_FEATURE, INDICATORS_LIMIT_FEATURE, LEVELS_FEATURE, MACD_STYLES_FEATURE, NOTICES_FEATURE, QUOTE_SEARCH_FEATURE, RUNNERS_NOTICE_FEATURE, SYMBOLS_FEATURE, WIRE_COMPACT_FEATURE, ZONES_FEATURE, type AlertsServerMessage, type ConnectionStatus, type DetectionChannel, type FavoritesChannel, type MarketSource, type MoversChannel, type PressureChannel, type QuoteSearchChannel, type RocketChannel, type RossChannel, type NoticesChannel, type SettingsSync, type SymbolsChannel, type TickerChannel, type WebSocketLike } from "@stockwatcher/shared";

import { deviceInfo, pushToken, subscribePushToken } from "../notifications/push";
import type { PhoneNotices } from "../notifications/runnersNoticeModel";
import { runnersRegisterFields, subscribeRunnersPush } from "../notifications/runnersPush";
import { wsUrl } from "./server";

/**
 * How the phone takes its chart frames (chart-core serverIndicators.ts `WireWish`): merged over
 * 150 ms, because one frame per print on four charts at a busy open is over 2,000 frames and
 * 500 KB a second (crates/server/src/chart_flow.rs), trade rows only while Time and sales is open,
 * and compact snapshots. What each merged frame leaves the chart with is what every print would.
 */
export const PHONE_WIRE: WireWish = { coalesceMs: 150, compact: true };

export interface ChartSubscription {
  symbol: string;
  timeframe: Timeframe;
  profileBin: number;
  /** The chart slot (the dashboard's panel, up to 4 per connection); absent = the default slot. */
  id?: string;
  /**
   * What the chart wants the server to compute (`indicators.v1`; chart-core `indicatorDemand`),
   * sent on `chart.subscribe` only when the server advertised it. Pure JS on purpose: it reaches
   * phones as an OTA update, so it must need no native module.
   */
  indicators?: IndicatorDemand;
}

export type PaperCommand = OrderPlace | OrderModify | OrderCancel | { type: "paper.reset" } | { type: "paper.trades.clear"; /** Only the replayed day's. */ today?: true };

export interface MobileFeed {
  subscribe(sub: ChartSubscription, emit: (m: ChartMessage) => void): () => void;
  /** Checks the connection now and replaces a dead one (shared ws.ts `checkConnection`). */
  checkConnection(): void;
  control(cmd: Omit<ReplayControl, "type">): void;
  paperLatest(): PaperState | null;
  onPaper(fn: (m: PaperMessage) => void): () => void;
  sendPaper(cmd: PaperCommand): void;
  /** Ticker searches ranked on the server (`quotes.search.v1`, crates/server/src/quote_search.rs). */
  quoteSearch: QuoteSearchChannel;
  /** The server's Halt watcher board (the dashboard's gauges); subscribing opts the connection in. */
  pressure: PressureChannel;
  ross: RossChannel;
  /** The Favorites card's rows (the list is the synced `favorites` setting); subscribing opts in. */
  favorites: FavoritesChannel;
  /**
   * Top Gainers and Hot stocks Bull / Bear, ranked on the server once a tick (`movers.*`,
   * crates/server/src/movers.rs); subscribing opts in. Never the whole quote board for them.
   */
  movers: MoversChannel;
  /**
   * The price-band candidate list, pushed by a server with `symbols.v1` (crates/server/src/
   * symbols.rs); `useCandidates` polls `/api/symbols` without it, as every older APK does.
   */
  symbols: SymbolsChannel;
  /**
   * Today's notification log, pushed by a server with `notices.v1` (crates/server/src/notices.rs).
   */
  notices: NoticesChannel;
  /**
   * The Insights ticker page's package, one symbol-day while that screen is open, from a server
   * with `insights.ticker.v1` (crates/server/src/insights); without it the screen is never offered.
   */
  ticker: TickerChannel;
  /** Rocket watch (experimental): flags of a likely +30 % leg; subscribing opts the connection in. */
  rocket: RocketChannel;
  /** Independent authoritative event discovery; it does not subscribe to chart bars. */
  detection: DetectionChannel;
  /** The HOD Momentum scanner (`hod.*`, server with `hod.v1`); subscribing opts the connection in. */
  hod: HodChannel;
  /** The AI picks panel (`ai.*`, server with `ai.panel.v1`), live only; subscribing opts the connection in. */
  ai: AiChannel;
  /** The News pending card (`pending.*`, server with `pending.v1`); subscribing opts the connection in. */
  pending: PendingChannel;
  /** The pre-open Watch card (`prewatch.*`, server with `prewatch.v1`); subscribing opts the connection in. */
  prewatch: PrewatchChannel;
  /** The Opportunities list (`opportunities.*`, server with `opportunities.v1`); subscribing opts the connection in. */
  opportunities: OpportunitiesChannel;
  /** Which market this connection is on. */
  source: MarketSource;
  /**
   * Chart indicators computed by the server (`indicators.v1`). Against a server without it the
   * chart keeps computing them itself, as every APK installed before it still does.
   */
  indicators: ServerIndicatorsChannel;
  /**
   * The replay market's `practice.notice` frames (the Chart tab's practice connection): in-app
   * toasts only. Taken off the socket before anything else reads it, so the phone's notice handler
   * (notifications/runnersNotices.ts), which rings local notifications, never sees one.
   */
  practiceNotices: NoticeStream<PracticeNoticeMessage>;
  /** Every real `runners.notice` as it arrives on this connection (the practice screen labels them "Live"). */
  liveNotices: NoticeStream<RunnersNoticeMessage>;
  close(): void;
}

/**
 * The phone's connection to the server's /ws: the same protocol as the web
 * app's feed (apps/web/src/feed/serverFeed.ts). shared's client does hello +
 * token, heartbeat and backoff; chart.* and paper.* frames are teed off the
 * raw socket because shared's parser only knows the handshake messages;
 * quotes.* frames are shared's own and pass straight through to it.
 */
/** shared ws.ts `PROBE_TIMEOUT_MS` / chart-core `SNAPSHOT_TIMEOUT_MS`, shortened by tests. */
export interface FeedTimeouts {
  probeTimeoutMs?: number;
  snapshotTimeoutMs?: number;
}

export function createMobileFeed(token: string | null, onStatus?: (s: ConnectionStatus) => void, settings?: SettingsSync, clientName = "mobile", source?: MarketSource, onAlerts?: (m: AlertsServerMessage) => void, runnersNotices?: PhoneNotices, timeouts?: FeedTimeouts): MobileFeed {
  // Chart frames go only to the slots they belong to (chart-core chartRouter.ts), as on the web.
  const router = createChartRouter();
  const current = new Map<string, (m: ChartMessage) => void>();
  const paperListeners = new Set<(m: PaperMessage) => void>();
  let raw: WebSocketLike | null = null;
  let paper: PaperState | null = null;
  // The practice screen's toasts (MobileFeed `practiceNotices`, `liveNotices`).
  const practiceListeners = new Set<(m: PracticeNoticeMessage) => void>();
  const liveListeners = new Set<(m: RunnersNoticeMessage) => void>();
  const stream = <T,>(set: Set<(m: T) => void>): NoticeStream<T> => ({
    subscribe(fn) {
      set.add(fn);
      return () => void set.delete(fn);
    },
  });

  // Late-bound: the channel is built before the client it drives.
  const quoteSearch = createQuoteSearchChannel({ send: (m) => client.send(m) });
  const pressure = createPressureChannel({ subscribe: () => client.subscribePressure(), unsubscribe: () => client.unsubscribePressure() });
  const ross = createRossChannel({ subscribe: () => client.subscribeRoss(), unsubscribe: () => client.unsubscribeRoss() });
  const favorites = createFavoritesChannel({ subscribe: () => client.subscribeFavorites(), unsubscribe: () => client.unsubscribeFavorites() });
  // The Top Gainers card's session pick follows one session's list besides (movers.session).
  const movers = createMoversChannel({ subscribe: () => client.subscribeMovers(), unsubscribe: () => client.unsubscribeMovers(), session: (k) => client.selectMoversSession(k) });
  const symbols = createSymbolsChannel({ subscribe: () => client.subscribeSymbols(), unsubscribe: () => client.unsubscribeSymbols() });
  const notices = createNoticesChannel({ subscribe: () => client.subscribeNotices(), unsubscribe: () => client.unsubscribeNotices() });
  const ticker = createTickerChannel({ subscribe: (w) => client.subscribeTicker(w), unsubscribe: () => client.unsubscribeTicker(), setIndicators: (d) => client.setTickerIndicators(d) });
  const rocket = createRocketChannel({ subscribe: () => client.subscribeRocket(), unsubscribe: () => client.unsubscribeRocket() });
  const hod = createHodChannel({ subscribe: () => client.subscribeHod(), unsubscribe: () => client.unsubscribeHod() });
  const ai = createAiChannel({ subscribe: () => client.subscribeAi(), unsubscribe: () => client.unsubscribeAi() });
  const pending = createPendingChannel({ subscribe: () => client.subscribePending(), unsubscribe: () => client.unsubscribePending() });
  // The Opportunities list, opted in while its panel is mounted.
  const opportunities = createOpportunitiesChannel({ subscribe: () => client.subscribeOpportunities(), unsubscribe: () => client.unsubscribeOpportunities() });
  const prewatch = createPrewatchChannel({ subscribe: () => client.subscribePrewatch(), unsubscribe: () => client.unsubscribePrewatch() });
  const detection = createDetectionChannel({ subscribe: () => client.subscribeDetection(), unsubscribe: () => client.unsubscribeDetection(), resync: () => client.subscribeDetection(), source });

  const sendRaw = (msg: ChartSubscribe | ChartUnsubscribe | ChartIndicatorsSet | ChartTapeSet | ReplayControl | PaperCommand) => {
    if (raw && raw.readyState === 1) raw.send(JSON.stringify(msg));
  };
  // Server-computed indicators (indicators.v1): chart-core serverIndicators.ts, as on the web.
  const serverIndicators = createServerIndicators(sendRaw, (id) => current.has(id), PHONE_WIRE);
  // The default slot ("") goes without an id: exactly the single-chart protocol.
  const subscribeFrame = (id: string, s: Pick<ChartSubscription, "symbol" | "timeframe" | "profileBin">): ChartSubscribe => ({ type: "chart.subscribe", symbol: s.symbol, timeframe: s.timeframe, profileBin: s.profileBin, ...(id ? { id } : {}), ...serverIndicators.subscribeFields(id) });

  // This phone's push token and its Runners opt-ins (src/notifications/runnersPush.ts): on every
  // connection, and again when either changes while connected (a switch in Settings → Runners,
  // phone alerts turned on), so the server's copy follows at once.
  let open = false;
  const registerPush = () => {
    const t = pushToken();
    if (open && t) client.send({ type: "push.register", token: t, ...deviceInfo(), ...runnersRegisterFields() });
    // The Runners notice opt-in follows the same changes: a token gained stops it (the push
    // rings instead), a switch changed resends the kinds (runnersNoticeModel.ts). Only to a server
    // that sends notices: an older one would not know the message.
    if (open && runnersNotices?.serverSends()) client.refreshRunnersNotify();
  };
  const unsubPush = [subscribePushToken(registerPush), subscribeRunnersPush(registerPush)];

  // A chart whose snapshot is overdue was most likely subscribed into a connection that died
  // without closing (a phone back from the background, a cellular handover): check it
  // (chart-core snapshotWatch.ts; the empty chart, 2026-11-15).
  const watch = createSnapshotWatch(() => client.checkConnection(), timeouts?.snapshotTimeoutMs);
  const client = createWsClient({
    url: wsUrl(),
    token,
    probeTimeoutMs: timeouts?.probeTimeoutMs,
    // Which screen's socket this is, in the server's connect log ("mobile", "mobile-dashboard").
    client: clientName,
    // Which server market: the dashboard tab reads live, the chart tab replay.
    source,
    // Runs before onStatus("open") and its resubscribe, so those carry the indicators or not.
    onWelcome: (w) => {
      serverIndicators.setAvailable(hasFeature(w, INDICATORS_FEATURE));
      // Key levels and zones computed on the server (levels.v1, zones.v1): asked on the resubscribe.
      serverIndicators.setContext(hasFeature(w, LEVELS_FEATURE), hasFeature(w, ZONES_FEATURE));
      serverIndicators.setLimitAvailable(hasFeature(w, INDICATORS_LIMIT_FEATURE));
      serverIndicators.setWire(hasFeature(w, CHART_COALESCE_FEATURE), hasFeature(w, WIRE_COMPACT_FEATURE));
      serverIndicators.setMacdStyles(hasFeature(w, MACD_STYLES_FEATURE));
      symbols.setAvailable(hasFeature(w, SYMBOLS_FEATURE));
      notices.setAvailable(hasFeature(w, NOTICES_FEATURE));
      ticker.setAvailable(hasFeature(w, INSIGHTS_TICKER_FEATURE), hasFeature(w, INSIGHTS_TICKER_INDICATORS_FEATURE), hasFeature(w, MACD_STYLES_FEATURE));
      quoteSearch.setAvailable(hasFeature(w, QUOTE_SEARCH_FEATURE));
      hod.setAvailable(hasFeature(w, HOD_FEATURE));
      ai.setAvailable(hasFeature(w, AI_FEATURE));
      pending.setAvailable(hasFeature(w, PENDING_FEATURE));
      prewatch.setAvailable(hasFeature(w, PREWATCH_FEATURE));
      opportunities.setAvailable(hasFeature(w, OPPORTUNITIES_FEATURE));
      // The server decides time (clock.v1): the Runners panel's ages follow its clock frames and
      // its toasts come as `runners.event`.
      rocket.setServerClock(hasFeature(w, CLOCK_FEATURE));
      // So do the halt watcher's pause ring and the News pending timers.
      pressure.setServerClock(hasFeature(w, CLOCK_FEATURE));
      pending.setServerClock(hasFeature(w, CLOCK_FEATURE));
      // The server rings this phone's Runners banners as `runners.notice` (runners.notice.v1),
      // read before the welcome's opt-in below is sent.
      runnersNotices?.setServerSends(hasFeature(w, RUNNERS_NOTICE_FEATURE));
    },
    // Asked on every welcome and by refreshRunnersNotify (null: a push token, or an older server).
    runnersNotify: () => runnersNotices?.notifyMessage() ?? null,
    onRunnersNotice: (m) => {
      runnersNotices?.handle(m);
      for (const l of liveListeners) l(m);
    },
    onStatus: (s) => {
      onStatus?.(s);
      open = s === "open";
      // The Ross Panel keeps its last rows while the socket is down, so it has to be told: a
      // panel nobody is updating must not read as live (shared/ross.ts `rossFreshness`).
      ross.setConnected(s === "open");
      favorites.setConnected(s === "open");
      movers.setConnected(s === "open");
      symbols.setConnected(s === "open");
      notices.setConnected(s === "open");
      pressure.setConnected(s === "open");
      rocket.setConnected(s === "open");
      detection.setConnected(s === "open");
      hod.setConnected(s === "open");
      ai.setConnected(s === "open");
      pending.setConnected(s === "open");
      prewatch.setConnected(s === "open");
      opportunities.setConnected(s === "open");
      // Subscriptions do not survive a reconnect.
      if (s === "open") {
        for (const [id, a] of router.entries()) {
          sendRaw(subscribeFrame(id, a));
          watch.expect(id);
        }
        quoteSearch.resend();
        // This phone's push token, on every connection (idempotent; heals a lost or rotated one).
        registerPush();
      }
    },
    onMessage: (m) => {
      if (m.type === "quotes.search.snapshot" || m.type === "quotes.search.update" || m.type === "quotes.directory") quoteSearch.apply(m);
      else if (m.type === "runners.event") rocket.applyEvent(m);
    },
    onPressure: (m) => pressure.apply(m),
    onRoss: (m) => ross.apply(m),
    onFavorites: (m) => favorites.apply(m),
    onMovers: (m) => movers.apply(m),
    onSymbols: (m) => symbols.apply(m),
    onNotices: (m) => notices.apply(m),
    onTicker: (m) => ticker.apply(m),
    onTickerIndicators: (m) => ticker.applyIndicators(m),
    onRocket: (m) => rocket.apply(m),
    onDetection: (m) => detection.apply(m),
    onHod: (m) => hod.apply(m),
    onAi: (m) => ai.apply(m),
    onPending: (m) => pending.apply(m),
    onPrewatch: (m) => prewatch.apply(m),
    onOpportunities: (m) => opportunities.apply(m),
    onDetectionError: (reason) => detection.reject(reason),
    // Price alerts (Activity, fires): the app store takes them whatever tab is open.
    onAlerts,
    // Synced settings (src/settings/sync.ts): attached on every welcome by the shared client.
    settings,
    createSocket: (url) => {
      const socket = new WebSocket(url);
      let inner: WebSocketLike["onmessage"] = null;
      socket.addEventListener("message", (ev: { data: unknown }) => {
        // A socket the shared client has given up on (abandon: no answer to a ping, a heartbeat
        // timeout) still delivers frames on React Native until the native side reports it closed:
        // its WebSocket has no readyState check on messages. Its chart and paper frames are older
        // than the replacement's and would overwrite the account and charts; shared's own handler
        // drops them (`socket !== ws`), but this tee runs before it. `raw` is the newest socket,
        // the only one the shared client still reads.
        if ((socket as unknown) !== raw) return;
        // A replay's practice notice (practice.notice.v1) goes to the practice screen's toasts and
        // nowhere else: taken here, before the shared client (and so the phone's notice handler,
        // which rings local notifications) could read it.
        if (typeof ev.data === "string" && isPracticeNoticeFrame(ev.data)) {
          let m: PracticeNoticeMessage | null = null;
          try {
            m = parsePracticeNotice(JSON.parse(ev.data));
          } catch {
            m = null;
          }
          if (m) for (const l of practiceListeners) l(m);
          return;
        }
        // A quotes.search.snapshot is large: skip the chart/paper parsers (the server writes
        // `type` first), which would each JSON.parse it again on the phone's JS thread. The
        // settings.* and pressure.* frames are shared's own too and take the same shortcut.
        if (typeof ev.data === "string" && (ev.data.startsWith('{"type":"quotes.') || ev.data.startsWith('{"type":"settings.') || ev.data.startsWith('{"type":"pressure.') || ev.data.startsWith('{"type":"ross.') || ev.data.startsWith('{"type":"favorites.') || ev.data.startsWith('{"type":"movers.') || ev.data.startsWith('{"type":"symbols.') || ev.data.startsWith('{"type":"notices.') || ev.data.startsWith('{"type":"insights.') || ev.data.startsWith('{"type":"rocket.') || ev.data.startsWith('{"type":"detection.') || ev.data.startsWith('{"type":"hod.') || ev.data.startsWith('{"type":"ai.') || ev.data.startsWith('{"type":"pending.') || ev.data.startsWith('{"type":"prewatch.') || ev.data.startsWith('{"type":"opportunities.') || ev.data.startsWith('{"type":"alert'))) {
          inner?.({ data: ev.data });
          return;
        }
        const chart = parseChartMessage(ev.data);
        if (chart) {
          if (chart.type === "replay.clock") for (const c of [rocket, pressure, pending]) c.applyClock(chart.clock.now);
          router.dispatch(chart);
          return;
        }
        const pm = parsePaperMessage(ev.data);
        if (pm) {
          if (pm.type === "paper.state") paper = pm;
          for (const l of paperListeners) l(pm);
          return;
        }
        inner?.({ data: ev.data as string });
      });
      // The shared client assigns onmessage; this accessor keeps that
      // handler for non-chart frames instead of letting it replace the tee.
      Object.defineProperty(socket, "onmessage", { configurable: true, get: () => inner, set: (fn: WebSocketLike["onmessage"]) => (inner = fn) });
      raw = socket as unknown as WebSocketLike;
      return raw;
    },
  });

  return {
    subscribe(sub, emit) {
      const id = sub.id ?? "";
      // A token per subscription, so a stale cleanup never removes the slot's newer subscription.
      const token = (m: ChartMessage) => {
        if (m.type === "chart.snapshot") watch.seen(id);
        emit(m);
      };
      router.add(id, sub, token);
      current.set(id, token);
      serverIndicators.held(id, sub.indicators);
      sendRaw(subscribeFrame(id, sub));
      watch.expect(id);
      return () => {
        if (current.get(id) !== token) return;
        current.delete(id);
        watch.forget(id);
        router.remove(id);
        serverIndicators.released(id);
        if (id) sendRaw({ type: "chart.unsubscribe", id });
      };
    },
    checkConnection: () => client.checkConnection(),
    control: (cmd) => sendRaw({ type: "replay.control", ...cmd }),
    paperLatest: () => paper,
    onPaper(fn) {
      paperListeners.add(fn);
      return () => {
        paperListeners.delete(fn);
      };
    },
    sendPaper: (cmd) => sendRaw(cmd),
    quoteSearch,
    pressure,
    ross,
    favorites,
    movers,
    symbols,
    notices,
    ticker,
    rocket,
    detection,
    hod,
    ai,
    pending,
    prewatch,
    opportunities,
    source: source ?? "live",
    indicators: serverIndicators.channel,
    practiceNotices: stream(practiceListeners),
    liveNotices: stream(liveListeners),
    close() {
      for (const u of unsubPush) u();
      runnersNotices?.setServerSends(false);
      watch.clear();
      client.close();
      router.clear();
      current.clear();
      serverIndicators.clear();
      paperListeners.clear();
      practiceListeners.clear();
      liveListeners.clear();
    },
  };
}
