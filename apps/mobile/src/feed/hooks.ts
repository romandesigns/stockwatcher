import { ChartStore, frameScheduler, parsePaperTrades, parseReplayAlerts, parseReplayDayState, sameIndicatorDemand, serverAnswer, type ChartLevels, type ChartMessage, type ChartZones, type Clock, type IndicatorDemand, type IndicatorValues, type PaperState, type PaperTrades, type ReplayAlert, type ReplayDayState, type Series, type TapeTrade, type Timeframe } from "@stockwatcher/chart-core";
import type { ChartTrading } from "@stockwatcher/chart-native";
import { authenticatedFetch, EMPTY_SEARCH_STATE, EMPTY_SYMBOLS, parseLiveSession, withMarketSource, type DetectionChannel, type DetectionState, type FavoritesChannel, type FavoritesState, type LiveSession, type MarketSource, type MoversChannel, type MoversState, type PressureBoard, type PressureChannel, type PressureStatus, type QuoteSearchChannel, type QuoteSearchHandle, type QuoteSearchMeta, type QuoteSearchQuery, type QuoteSearchState, type RocketChannel, type RocketState, type RossChannel, type RossState, type SymbolsChannel, type SymbolsState, zoneSelector, type ZoneView } from "@stockwatcher/shared";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";

import { SERVER_URL } from "./server";
import type { MobileFeed } from "./serverFeed";

const TAPE_MAX = 50;

/**
 * Indicator bars the phone asks the server for (`limit`, `indicators.limit.v1`): the newest
 * 1500, about 6 hours of 15 s bars or a whole extended day of 1 m, instead of the up to 4000 a
 * snapshot carries (measured on the fixture day's 15 s chart, 9 lines: 312 KB instead of 796 KB,
 * on cellular, at every chart open, extended-hours flip and reconnect; 155 KB from a server with
 * `wire.compact.v1`, serverFeed.ts `PHONE_WIRE`). The values are the server's own either way (at
 * 7 significant digits when compact); zoomed out past them, the chart asks for every bar
 * (`loadIndicatorHistory`).
 */
export const INDICATOR_BAR_LIMIT = 1500;

/** Feed subscription → ChartStore + a short tape (the web's useChartFeed, trimmed for the phone). */
/**
 * `slot`: the chart's slot on a connection carrying several (the dashboard); omitted = the default slot.
 *
 * The demand goes out with `limit: INDICATOR_BAR_LIMIT` until the chart calls
 * `loadIndicatorHistory` (its `onIndicatorHistory`: zoomed out past the bars sent).
 *
 * `demand`: what the chart shows of its indicators (chart-core `indicatorDemand`). As on the web
 * (apps/web/src/feed/useChartFeed.ts): with a server that computes them (`indicators.v1`) it goes
 * on the subscription, a change goes out as `chart.indicators.set`, and `indicators` is the
 * server's values for the chart to draw; against an older server `indicators` is undefined (the
 * chart draws none and notes that the server needs an update), and null before the first welcome.
 * `levels` and `zones` likewise (`levels.v1`, `zones.v1`): undefined only once a welcome said the
 * server lacks them; null while the answer, or the welcome itself, is still on its way.
 *
 * `tapeOpen`: this chart's trade list is on screen. Only then does the server send its rows
 * (`chart.coalesce.v1`, as `tape.batch`); an older server sends every print regardless.
 */
export function useChartFeed(feed: MobileFeed, symbol: string, timeframe: Timeframe, profileBin = 0.01, slot?: string, wanted?: IndicatorDemand, tapeOpen = false) {
  // One notification per display frame (chart-core `frameScheduler`): a candle frame and the
  // indicator, levels and zones frames that follow it render together, once, instead of once per
  // socket message with the candle drawn over the previous values in between.
  const store = useMemo(() => new ChartStore({ maxCandles: 3000, schedule: frameScheduler }), []);
  useEffect(() => () => store.dispose(), [store]);
  // The chart (symbol|timeframe) zoomed out past the limited values: it asks for every bar from
  // then on, whatever its extended-hours setting, until it shows another chart.
  const chartKey = `${symbol}|${timeframe}`;
  const [fullFor, setFullFor] = useState<string | null>(null);
  const demand = useMemo(() => (wanted && fullFor !== chartKey ? { ...wanted, limit: INDICATOR_BAR_LIMIT } : wanted), [wanted, fullFor, chartKey]);
  const loadIndicatorHistory = useCallback(() => setFullFor(chartKey), [chartKey]);
  const [tape, setTape] = useState<TapeTrade[]>([]);
  // Read at subscribe time without re-subscribing on a toggle; `sent` is what the server last heard.
  const demandRef = useRef(demand);
  // A layout effect runs before every passive effect of the commit, so the subscribe below reads this render's demand.
  useLayoutEffect(() => {
    demandRef.current = demand;
  });
  const sent = useRef<IndicatorDemand | undefined>(undefined);
  // Before the subscribe below, so a chart that mounts with its list open asks for the rows there.
  useEffect(() => {
    if (!tapeOpen) return;
    feed.indicators.setTape(slot, true);
    return () => feed.indicators.setTape(slot, false);
  }, [feed, slot, tapeOpen]);
  useEffect(() => {
    let pending: TapeTrade[] = [];
    let frame = 0;
    // Prints arrive in bursts at high replay speed: batch per frame.
    const flush = () => {
      frame = 0;
      const batch = pending;
      pending = [];
      setTape((prev) => [...batch.reverse(), ...prev].slice(0, TAPE_MAX));
    };
    const onMessage = (m: ChartMessage) => {
      if (m.type === "chart.snapshot") {
        pending = [];
        setTape([]);
        store.applySnapshot(m);
      } else if (m.type === "chart.update" || m.type === "chart.remove" || m.type === "chart.gap") store.applyIncrement(m);
      else if (m.type === "replay.clock") store.applyClock(m.clock);
      else if (m.type === "chart.halt" || m.type === "chart.luld") store.applySymbolEvent(m);
      else if (m.type === "chart.indicators") store.applyIndicators(m);
      else if (m.type === "chart.indicator") store.applyIndicatorIncrement(m);
      else if (m.type === "chart.levels") store.applyLevels(m);
      else if (m.type === "chart.zones") store.applyZones(m);
      else if (m.symbol === symbol) {
        // The latest rows, sent when the list opens: they replace whatever it last held.
        if (m.type === "tape.batch" && m.recent) {
          pending = [];
          setTape([]);
        }
        for (const row of m.type === "tape.batch" ? m.rows : [m]) pending.push(row);
        if (!frame) frame = requestAnimationFrame(flush);
      }
    };
    sent.current = demandRef.current;
    const off = feed.subscribe({ symbol, timeframe, profileBin, ...(slot ? { id: slot } : {}), ...(demandRef.current ? { indicators: demandRef.current } : {}) }, onMessage);
    return () => {
      off();
      cancelAnimationFrame(frame);
    };
  }, [feed, store, symbol, timeframe, profileBin, slot]);
  useEffect(() => {
    if (!demand || (sent.current && sameIndicatorDemand(sent.current, demand))) return;
    // Extended hours flipped: the other rth's values are frozen from when this chart last showed
    // them (ChartStore `dropIndicators`); no lines until the answer, which on cellular takes a while.
    if (sent.current && sent.current.rth !== demand.rth) store.dropIndicators(symbol, timeframe, demand.rth);
    if (demand.zones && sent.current && (!sent.current.zones || sent.current.rth !== demand.rth)) store.dropZones(symbol, timeframe, demand.rth);
    sent.current = demand;
    feed.indicators.set(slot, demand);
  }, [feed, store, symbol, timeframe, slot, demand]);
  const indicatorsOn = useSyncExternalStore(
    useCallback((cb: () => void) => feed.indicators.subscribe(cb), [feed]),
    useCallback(() => feed.indicators.available(), [feed]),
  );
  const indicatorsKnown = useSyncExternalStore(
    useCallback((cb: () => void) => feed.indicators.subscribe(cb), [feed]),
    useCallback(() => feed.indicators.known(), [feed]),
  );
  const subscribe = useCallback((cb: () => void) => store.subscribe(cb), [store]);
  const series = useSyncExternalStore(subscribe, useCallback((): Series | undefined => store.getSeries(symbol, timeframe), [store, symbol, timeframe]));
  const clock = useSyncExternalStore(subscribe, useCallback((): Clock | null => store.getClock(), [store]));
  const rth = demand?.rth ?? false;
  const serverValues = useSyncExternalStore(subscribe, useCallback((): IndicatorValues | undefined => store.getIndicators(symbol, timeframe, rth), [store, symbol, timeframe, rth]));
  // null while the server computes them but has not answered yet, or before the first welcome:
  // no lines and no note. undefined = this server computes none (the chart says it needs an update).
  const indicators = !demand ? undefined : serverAnswer(indicatorsOn, indicatorsKnown, serverValues);
  const levelsOn = useSyncExternalStore(
    useCallback((cb: () => void) => feed.indicators.subscribe(cb), [feed]),
    useCallback(() => feed.indicators.levels(), [feed]),
  );
  const zonesOn = useSyncExternalStore(
    useCallback((cb: () => void) => feed.indicators.subscribe(cb), [feed]),
    useCallback(() => feed.indicators.zones(), [feed]),
  );
  // The server computes the MACD styles (`indicators.macd.v2`): the chart offers them and draws them.
  const macdStyles = useSyncExternalStore(
    useCallback((cb: () => void) => feed.indicators.subscribe(cb), [feed]),
    useCallback(() => feed.indicators.macdStyles(), [feed]),
  );
  const serverLevels = useSyncExternalStore(subscribe, useCallback((): ChartLevels | undefined => store.getLevels(symbol, timeframe), [store, symbol, timeframe]));
  const serverZones = useSyncExternalStore(subscribe, useCallback((): ChartZones | undefined => store.getZones(symbol, timeframe, rth), [store, symbol, timeframe, rth]));
  const levels = serverAnswer(levelsOn, indicatorsKnown, serverLevels);
  const zones = serverAnswer(zonesOn, indicatorsKnown, demand?.zones ? serverZones?.zones : null);
  return { series, tape, clock, indicators, levels, zones, loadIndicatorHistory, macdStyles };
}

/** The feed's paper broker as the chart's `trading` prop. */
export function usePaperTrading(feed: MobileFeed): ChartTrading {
  const subscribe = useCallback((cb: () => void) => feed.onPaper(cb), [feed]);
  const state = useSyncExternalStore(subscribe, useCallback((): PaperState | null => feed.paperLatest(), [feed]));
  return useMemo(
    () => ({
      state,
      onPlace: (o) => feed.sendPaper({ type: "order.place", ...o }),
      onModify: (c) => feed.sendPaper({ type: "order.modify", ...c }),
      onCancel: (id) => feed.sendPaper({ type: "order.cancel", id }),
    }),
    [feed, state],
  );
}

/** How long after a failed read of the past trades it is tried again. */
const TRADES_RETRY_MS = 5000;

/**
 * The practice market's past trades (the web's usePaperTrades; crates/server/src/trade_log.rs): read
 * once, and again whenever `paper.state` names a newer one (`lastTradeId`), so nothing is polled and
 * a reconnect catches up by itself. Null until read, or while there are none.
 */
export function usePracticeTrades(feed: MobileFeed, token: string | null): PaperTrades | null {
  const subscribe = useCallback((cb: () => void) => feed.onPaper(cb), [feed]);
  const lastId = useSyncExternalStore(subscribe, useCallback(() => feed.paperLatest()?.lastTradeId ?? 0, [feed]));
  const [data, setData] = useState<PaperTrades | null>(null);
  const [failures, setFailures] = useState(0);
  const need = lastId > 0 && data?.lastId !== lastId;
  useEffect(() => {
    if (!need) return;
    let live = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    void authenticatedFetch(`${SERVER_URL}/api/paper/trades?source=replay`, token)
      .then((res) => (res.ok ? res.json() : null))
      .catch(() => null)
      .then((body: unknown) => {
        if (!live) return;
        const parsed = parsePaperTrades(body);
        if (parsed) setData(parsed);
        else retry = setTimeout(() => setFailures((n) => n + 1), TRADES_RETRY_MS);
      });
    return () => {
      live = false;
      clearTimeout(retry);
    };
  }, [need, lastId, token, failures]);
  return data;
}

const NOOP = () => {};

/** Whether the connected server ranks ticker searches (`quotes.search.v1`), and its directory. */
export function useQuoteSearchMeta(channel: QuoteSearchChannel): QuoteSearchMeta {
  const subscribe = useCallback((cb: () => void) => channel.watch(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.meta(), [channel]));
}

/**
 * One server-ranked search while `enabled` (the web's useQuoteSearch): opening sends
 * `quotes.search`, closing `quotes.search.stop`; `query` may change freely.
 */
export function useQuoteSearch(channel: QuoteSearchChannel, enabled: boolean, id: string, query: QuoteSearchQuery): QuoteSearchState {
  const [handle, setHandle] = useState<QuoteSearchHandle | null>(null);
  const latest = useRef(query);
  useEffect(() => {
    latest.current = query;
    handle?.set(query);
  }, [handle, query]);
  useEffect(() => {
    if (!enabled) return;
    const h = channel.open(id, latest.current);
    setHandle(h);
    return () => {
      h.close();
      setHandle(null);
    };
  }, [channel, enabled, id]);
  const subscribe = useCallback((cb: () => void) => (handle ? handle.subscribe(cb) : NOOP), [handle]);
  return useSyncExternalStore(subscribe, useCallback(() => handle?.get() ?? EMPTY_SEARCH_STATE, [handle]));
}

/** The server's Ross Panel while mounted (the web's useRoss). */
export function useRoss(channel: RossChannel): RossState {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

/** The Favorites card's rows while mounted (the web's useFavorites). */
export function useFavorites(channel: FavoritesChannel): FavoritesState {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

/**
 * Top Gainers and Hot stocks Bull / Bear while the dashboard shows them (the web's useMovers):
 * the first listener opts the connection in to movers.* frames, the last opts it out.
 */
export function useMovers(channel: MoversChannel): MoversState {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

/** Rocket watch while mounted (the web's useRocket). */
export function useRocket(channel: RocketChannel): RocketState {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

/**
 * A chart's volume shelves (shared zones.ts) from the Runners channel's latest frame, the web's
 * useZones. It subscribes itself, so a chart gets its bands and caption whatever else is mounted
 * (the channel is ref-counted), and its snapshot changes only when this symbol's bands or note do,
 * so a Runners frame does not re-render the chart.
 */
export function useZones(channel: RocketChannel, symbol: string): ZoneView {
  const [pick] = useState(zoneSelector);
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => pick(channel.get().panel, symbol), [channel, pick, symbol]));
}

/** Shares one authoritative channel between the dashboard, Ross links and chart modal. */
export function useDetection(channel: DetectionChannel): DetectionState {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

/** The server's Halt watcher board while mounted (the web's usePressureBoard). */
export function usePressureBoard(channel: PressureChannel): PressureBoard {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  const get = useCallback(() => channel.get(), [channel]);
  return useSyncExternalStore(subscribe, get);
}

/** Status changes notify independently of the retained board, just like the web panel. */
export function usePressureStatus(channel: PressureChannel): PressureStatus {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  const get = useCallback(() => channel.status(), [channel]);
  return useSyncExternalStore(subscribe, get);
}

export interface Candidates {
  symbols: string[];
  /** The server replays a fixture archive (not market data): the search may list mock rows. */
  fixture: boolean;
  /** Live: the trading day shown (the last session while the market is closed). */
  session: LiveSession | null;
}

/**
 * The server's price-band candidates (they change as prices move): fetched once, and at once when
 * the replay's trading day (`day`, "YYYY-MM-DD") changes, so after a day switch a symbol the new
 * day lacks is replaced right away instead of leaving the old day's chart up.
 *
 * Then, with `channel` (the feed's `symbols`) on a server that pushes the list (`symbols.v1`,
 * crates/server/src/symbols.rs), the pushed list is the answer and nothing polls; on an older
 * server it refetches every 10 s as before.
 */
export function useCandidates(token: string | null, day: string | null = null, source?: MarketSource, channel?: SymbolsChannel): Candidates {
  const [state, setState] = useState<Candidates>({ symbols: [], fixture: false, session: null });
  const subscribe = useCallback((cb: () => void) => (channel ? channel.subscribe(cb) : NOOP), [channel]);
  const get = useCallback((): SymbolsState => (channel ? channel.get() : EMPTY_SYMBOLS), [channel]);
  const pushed = useSyncExternalStore(subscribe, get);
  const live = pushed.available === true;
  // The answer, or null (offline, server down, a bad body: keep the last list; the socket status
  // says so). It sets no state itself: each effect below does, once the answer is in and only if
  // it is still mounted, so no state is ever set synchronously inside an effect.
  const load = useCallback(async (): Promise<Candidates | null> => {
    try {
      const res = await authenticatedFetch(`${SERVER_URL}${withMarketSource("/api/symbols", source)}`, token);
      if (!res.ok) return null;
      const d = (await res.json()) as { symbols?: unknown; fixture?: unknown; session?: unknown };
      return Array.isArray(d.symbols) ? { symbols: d.symbols.filter((x): x is string => typeof x === "string"), fixture: d.fixture === true, session: parseLiveSession(d.session) } : null;
    } catch {
      return null;
    }
  }, [token, source]);
  const refresh = useCallback(
    (alive: () => boolean) =>
      void load().then((c) => {
        if (c && alive()) setState(c);
      }),
    [load],
  );
  // The first fetch, and again on a day change: always, pushed or not.
  useEffect(() => {
    let alive = true;
    refresh(() => alive);
    return () => {
      alive = false;
    };
  }, [refresh, day]);
  // The poll, only while the list is not pushed.
  useEffect(() => {
    if (live) return;
    let alive = true;
    const id = setInterval(() => refresh(() => alive), 10_000);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [refresh, live]);
  const latest = live ? pushed.latest : null;
  const fromPush = useMemo<Candidates | null>(() => (latest ? { symbols: latest.symbols, fixture: latest.fixture === true, session: parseLiveSession(latest.session) } : null), [latest]);
  return fromPush ?? state;
}

/**
 * The replay day picker's data: GET /api/replay/state's `day` and `days` (the web's
 * useReplayDays). Fetched, not pushed (the list changes a few times a month): on start, when the
 * sheet opens (`refresh`), and when the clock's trading day changes, which is how a switch made
 * on another device reaches this one's label.
 */
export function useReplayDays(token: string | null, clockDay: string | null): { state: ReplayDayState | null; refresh: () => void } {
  const [state, setState] = useState<ReplayDayState | null>(null);
  // Only the latest request may set the state: answers can arrive out of order.
  const latest = useRef(0);
  const refresh = useCallback(() => {
    const id = ++latest.current;
    // The replay market's days: only the chart tab (the practice feature) has a day picker.
    void authenticatedFetch(`${SERVER_URL}/api/replay/state?source=replay`, token)
      .then((res) => (res.ok ? res.json() : null))
      .then((body: unknown) => {
        if (id === latest.current && body) setState(parseReplayDayState(body));
      })
      .catch(() => {
        // Offline: keep the last list; the socket status says so.
      });
  }, [token]);
  useEffect(() => refresh(), [refresh, clockDay]);
  return { state, refresh };
}

const NO_ALERTS: readonly ReplayAlert[] = [];

/**
 * The replay bar's alert dots: GET /api/replay/alerts?day= (the web's useReplayAlerts), every
 * Runners entry the live server logged that day, all tickers. Once per day: a past day's log is fixed.
 */
export function useReplayAlerts(token: string | null, day: string | null): readonly ReplayAlert[] {
  const [got, setGot] = useState<{ day: string; alerts: readonly ReplayAlert[] } | null>(null);
  useEffect(() => {
    if (!day) return;
    let live = true;
    void authenticatedFetch(`${SERVER_URL}/api/replay/alerts?day=${encodeURIComponent(day)}`, token)
      .then((res) => (res.ok ? res.json() : null))
      .then((body: unknown) => {
        const parsed = parseReplayAlerts(body);
        if (live && parsed) setGot(parsed);
      })
      .catch(() => {
        // Offline or an older server: no dots, the alert jumps disable.
      });
    return () => {
      live = false;
    };
  }, [token, day]);
  return got && got.day === day ? got.alerts : NO_ALERTS;
}
