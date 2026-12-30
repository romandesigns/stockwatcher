import {
  buildSlots,
  currentReplayDay,
  formatDayKey,
  formatEtDateKey,
  formatPrice,
  lastCandle,
  replayDayOptions,
  sessionBands,
  tradingDayOf,
  type ChartOptions,
  type ReplayDayOption,
  type ReplayScope,
} from "@stockwatcher/chart-core";
import { PROFILE_BINS } from "@stockwatcher/app-state";
import { type PanelDrop, TAPE_PANEL } from "@stockwatcher/shared";
import { Icon, ReplayPlayer, Tape, useReplayStopped } from "@stockwatcher/chart-web";
import { ScrollArea, Tip, ToggleGroup, ToggleGroupItem, cn } from "@stockwatcher/chart-web/ui";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ConnectionGate } from "./ConnectionGate.tsx";
import type { CellLook } from "./dashboard/ChartCell.tsx";
import { ChartGrid } from "./dashboard/ChartGrid.tsx";
import { DashboardPanels } from "./dashboard/DashboardPanels.tsx";
import { LinkChartsToggle } from "./dashboard/LinkChartsToggle.tsx";
import { MultiViewMenu } from "./dashboard/MultiViewMenu.tsx";
import { Reveal } from "./dashboard/Reveal.tsx";
import { selectionLabel as describeSelection, usePanel } from "./dashboard/usePanel.ts";
import { DEFAULT_SYMBOL, followCandidates, followServer, initialSymbol, type SourceChoice } from "./feed/source.ts";
import { useCandidates } from "./feed/useCandidates.ts";
import type { ChartFeed } from "./feed/types.ts";
import { useHod } from "./feed/useHod.ts";
import { usePending } from "./feed/usePending.ts";
import { NavToggle } from "./nav/NavToggle.tsx";
import { SettingsButton } from "./nav/settings.tsx";
import { OpportunityHost } from "./opportunity/OpportunityCard.tsx";
import { usePaperTrading } from "./feed/usePaperTrading.ts";
import { usePaperTrades } from "./feed/usePaperTrades.ts";
import { useReplayDays } from "./feed/useReplayDays.ts";
import { useReplayAlerts } from "./feed/useReplayAlerts.ts";
import { useReplayPlay } from "./feed/useReplayPlay.ts";
import { useMediaQuery } from "./lib/useMediaQuery.ts";
import { AssistantChip } from "./practice/AssistantChip.tsx";
import { offPanels } from "./practice/offPanels.ts";
import { PRACTICE_SIDE } from "./practice/layout.ts";
import { AboutPractice, NotInPractice, PaperSummary } from "./practice/PracticeMarker.tsx";
import { PracticeAccountOptions } from "./practice/PracticeAccountOptions.tsx";
import { TradePerformance } from "./practice/TradePerformance.tsx";
import { usePracticeTrading } from "./practice/usePracticeTrading.tsx";
import { usePracticeToasts } from "./practice/practiceToasts.ts";
import { createSelectedChart, useSelectedChart, type SelectedChart } from "./practice/selectedChart.ts";
import { SearchPill } from "./search/SearchPill.tsx";
import { TickerSearch } from "./search/TickerSearch.tsx";
import { getAppStore, useApp } from "./state/store.ts";

const PHONE_CHART: Partial<ChartOptions> = { priceAxisWidth: 42, volumeHeight: 36, timeAxisHeight: 18, paneGap: 4, fontSize: 9, showProfile: true, profileWidth: 0.2, timeLabelSpacing: 60 };
/** The session volume profile sits inside the chart (the phone's way): the panels took its side column. */
const DESKTOP_CHART: Partial<ChartOptions> = { showProfile: true, profileWidth: 0.18 };

/** One line saying where the chart's data comes from, and whether it is fixture data. */
function sourceText(choice: SourceChoice): string {
  return choice.fixtureData ? `${choice.label} · fixture archive — not market data` : `${choice.label} · ${choice.reason}`;
}

/**
 * The single practice chart's DEVICE-LOCAL saved state lives under this prefix (`sw-chart:toolbox`,
 * `sw-chart:panes`, `sw-chart:toolsVisible`: CandleChart keeps them); with one chart shown the
 * panel's chart keeps using it, so nobody's layout moves. Several charts keep theirs per cell
 * (`sw-practice:<n>`, ChartCell). The user's preferences and drawings are synced across devices
 * instead (settings/sync.ts).
 */
const CHART_KEY = "sw-chart";
/** How long a picked replay day may read "Loading…" before the label gives up (a refused switch sends
 *  an error frame and never changes the day). A whole-market rebuild takes one to two minutes on the VPS. */
const PENDING_DAY_TIMEOUT_MS = 5 * 60_000;

/** Replay: a clock turned back. Live: a broadcast dot with its waves. */
const ReplayIcon = <Icon name="replay" />;
const LiveIcon = <Icon name="live" />;

/**
 * Where the data comes from, as an icon beside the logo (owner, 2026-10-17:
 * an icon instead of words): a turned-back clock for replay, a broadcast
 * mark for live. Fixture data keeps the warning tone so it can never pass
 * for market data; the full sentence is the tooltip and is read by screen
 * readers.
 */
function SourceChip({ choice, mode, className }: { choice: SourceChoice; mode: "replay" | "live"; className?: string }) {
  const fixture = choice.fixtureData;
  return (
    <Tip label={`${mode === "live" ? "Live market" : "Replay"}${fixture ? " · fixture data" : ""}: ${sourceText(choice)}`}>
      <span
        role="img"
        aria-label={`${mode === "live" ? "Live market" : "Replay"}: ${sourceText(choice)}`}
        className={cn(
          "inline-grid size-7 shrink-0 place-items-center rounded-full [&_svg]:size-3.5",
          fixture ? "bg-warning-bg text-warning" : mode === "live" ? "bg-good-bg text-good" : "bg-card text-muted-foreground",
          className,
        )}
      >
        {mode === "live" ? LiveIcon : ReplayIcon}
      </span>
    </Tip>
  );
}

/**
 * The practice page (the Chart nav item; replay parity plan Phase 1, owner 2026-11-23): the live
 * dashboard's panels around the charts, all read from the REPLAY market, with the replay's controls in the header, the
 * order ticket on the charts and the practice account. The only page that shows replay data; the
 * dashboard reads live only.
 *
 * Its charts are the dashboard's multi-chart panel (owner, 2026-12-05): 1–4 charts (the screen × n
 * menu), select one (or Shift+click several, or link them all), then a ticker picked anywhere (the
 * search, a panel row, a practice toast, a replay alert jump) loads there. The panel is its own
 * synced document (app-state `practice`), never the dashboard's, and every chart streams on this
 * page's one replay connection, so the one shared replay clock moves them all together: play,
 * pause, speed, a seek or a day switch rebuild every chart at once. The replay player and Time & sales
 * follow the selected chart; each chart's order ticket trades its own ticker on the practice
 * account, and a fill shows on every chart of that ticker.
 */
export default function App() {
  return <ConnectionGate source="replay">{(c) => <PracticeApp choice={c.choice} feed={c.feed} />}</ConnectionGate>;
}

function PracticeApp({ choice, feed }: { choice: SourceChoice; feed: ChartFeed }) {
  // App state lives in the one store (state/store.ts, @stockwatcher/app-state). The panel, bin,
  // trade size, search recents, indicators, levels, chart and drawing settings and drawings are
  // synced live with every other client (desktop, web, phone) and kept on the server; the
  // selection, dialogs and the inspected candles are this page's own.
  // The store's actions (the same functions in every state, so read once; values come through useApp).
  const [app] = useState(() => getAppStore().getState());
  const { panel, selected, selection, actions } = usePanel("practice");
  const bin = useApp((s) => s.bin);
  // The trading day the replay clock is on (the charts report it); it changes on a day switch (and
  // once a night while playing), and the candidates follow it.
  const [clockDay, setClockDay] = useState<string | null>(null);
  const onDay = useCallback((day: string | null) => {
    if (day) setClockDay(day);
  }, []);
  const candidates = useCandidates(choice, clockDay, feed.symbols);
  // What is playing now (the day can be switched under a running page): drives the source chip,
  // the tape note, the charts' labels and the search's mock rows. `choice` stays the startup
  // decision (server or fixture), which never changes.
  const current = useMemo(() => followServer(choice, candidates.server), [choice, candidates.server]);
  // What each chart shows: its slot's ticker, or (empty slot) a different candidate per chart; the
  // first chart starts on this source's first one, as the single practice chart did. A stock that
  // traded out of the price band falls back to the first candidate. Neither fallback is written
  // back: a device with a momentarily stale list must not move every other device's charts. A
  // ticker this device opened is never swapped for a candidate (app-state `picked`).
  const picked = useApp((s) => s.picked);
  const shown = panel.slots.slice(0, panel.count).map((slot, i) => {
    const start = initialSymbol(choice, DEFAULT_SYMBOL);
    const fallback = i === 0 ? start : (candidates.symbols[i] ?? candidates.symbols[0] ?? start);
    return followCandidates(slot.symbol ?? fallback, candidates.symbols, picked);
  });
  const symbol = shown[selected] ?? shown[0] ?? DEFAULT_SYMBOL;
  // The page's shown symbol is the selected chart's (app-state `shownSymbol`).
  useLayoutEffect(() => app.showSymbol(symbol), [app, symbol]);
  const { trading, confirm: confirmOrder } = usePracticeTrading(usePaperTrading(feed), true);
  const pastTrades = usePaperTrades(feed, "replay");
  const tradesOptions = useMemo(
    () =>
      feed.paper ? (
        <span className="flex shrink-0">
          <TradePerformance past={pastTrades.data} />
          <PracticeAccountOptions paper={feed.paper} past={pastTrades.data} />
        </span>
      ) : null,
    [feed.paper, pastTrades.data],
  );
  const hiddenPanels = useApp((s) => s.hiddenPanels.practice);
  const showTape = !hiddenPanels.includes(TAPE_PANEL);
  const panelOrder = useApp((s) => s.panelOrders.practice);
  const dropPanel = useCallback((id: string, drop: PanelDrop) => app.dropPanel("practice", id, drop), [app]);
  const replayDays = useReplayDays(clockDay);
  const dayOptions = useMemo(() => replayDayOptions(replayDays.state?.days ?? []), [replayDays.state]);
  // What the selected chart shows, for the replay bar and the tape (practice/selectedChart.ts).
  const [selectedChart] = useState(createSelectedChart);
  const dayKey = useSelectedChart(selectedChart, (d) => (d?.clock ? formatEtDateKey(tradingDayOf(d.clock.now)) : ""));
  const clockMode = useSelectedChart(selectedChart, (d) => d?.clock?.mode ?? null);

  // A ticker picked anywhere on this page loads into the selected practice chart(s), or every
  // chart while linked: the search, a panel row, a practice toast's "Chart", a replay alert jump.
  // Never the live dashboard's panel.
  const pick = useCallback((s: string) => actions.loadIntoSelected(s), [actions]);
  // A Signals (or Ross) row picked in the panels: its ticker loads into the selected chart and its
  // episode is drawn there (the dashboard's rule: only the picked row's episode, and only from the
  // current run).
  const [episode, setEpisode] = useState<{ index: number; symbol: string; episodeId: string; runEpoch: string } | null>(null);
  const pickEpisode = useCallback(
    (s: string, episodeId: string, runEpoch: string) => {
      setEpisode(runEpoch === feed.detection?.get().frame?.runEpoch ? { index: selected, symbol: s, episodeId, runEpoch } : null);
      actions.loadIntoSelected(s);
    },
    [actions, feed, selected],
  );
  const clearEpisode = useCallback(() => setEpisode(null), []);
  // The replay's own alerts as "Practice" toasts (their "Chart" loads the selected chart), real
  // live ones meanwhile as "Live" toasts (theirs opens the live dashboard).
  usePracticeToasts(feed, pick);
  // The dashboard panels that do not run on the replay clock yet, said once.
  const hodState = useHod(feed.hod);
  const pendingState = usePending(feed.pending);
  const off = offPanels(hodState, pendingState);

  const phone = useMediaQuery("(max-width: 600px)");
  // Where the panels stack under the charts (about the dashboard layout's @4xl/panel), the tape is
  // under the charts too and keeps to a few rows.
  const stacked = useMediaQuery("(max-width: 1099px)");
  // A finger (phones, tablets; owner 2026-10-19). The floating drawing tools start hidden there
  // (they covered a third of a phone's plot; the toolbar's pencil shows them, and that choice is
  // kept).
  const coarse = useMediaQuery("(pointer: coarse)");
  const formingLabel = clockMode === "live" ? undefined : "Forming";
  // One chart keeps the single practice chart's look and saved layout; several are the dashboard's cells.
  const look = useCallback(
    (multi: boolean): CellLook =>
      multi
        ? { formingLabel }
        : { options: phone ? PHONE_CHART : DESKTOP_CHART, persistKey: CHART_KEY, defaultToolsVisible: !coarse && !phone, barSpacing: phone ? 10 : undefined, formingLabel },
    [phone, coarse, formingLabel],
  );

  // Settings: one dialog for every page, rendered by the Shell (nav/settings.tsx). Wider screens
  // open it from the rail's footer; the phone layout (no rail) keeps a gear in this header.
  // Ticker quick-open, VS Code's Ctrl+P (Cmd+P on a Mac): the browser's print shortcut is taken
  // over on purpose while the app is focused. Its pick loads into the selected chart.
  const searchOpen = useApp((s) => s.searchOpen);
  const recents = useApp((s) => s.searchRecents);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (e.key === "p" || e.key === "P")) {
        e.preventDefault();
        app.setSearchOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [app]);
  const openSearch = useCallback(() => app.setSearchOpen(true), [app]);
  // The header pill the quick-open panel drops into (wider layouts).
  const pillRef = useRef<HTMLButtonElement>(null);
  const search = <TickerSearch open={searchOpen} onOpenChange={app.setSearchOpen} symbols={candidates.symbols} search={feed.quoteSearch} mock={current.fixtureData} current={symbol} recents={recents} onSelect={pick} />;

  // A day picked here that the server is still switching to (ReplayPlayer `pendingDay`). Cleared
  // during render once the replay names it (the clock's new trading day refetches the day state),
  // and after a timeout in case the server refused it (an error frame, no day change).
  const [pendingDay, setPendingDay] = useState<string | null>(null);
  const replayDay = replayDays.state?.day ?? (dayKey || null);
  if (pendingDay && replayDay === pendingDay) setPendingDay(null);
  useEffect(() => {
    if (!pendingDay) return;
    const id = setTimeout(() => setPendingDay(null), PENDING_DAY_TIMEOUT_MS);
    return () => clearTimeout(id);
  }, [pendingDay]);
  // The day's Runners entries: the scrubber's alert dots and the Prev/Next alert jumps.
  const replayAlerts = useReplayAlerts(replayDay ?? clockDay);
  const onDayChange = useCallback(
    (day: string) => {
      setPendingDay(day);
      feed.control({ action: "day", value: day });
    },
    [feed],
  );
  const shownDay = replayDay ?? clockDay;
  const dayLabel = shownDay ? (dayOptions.find((d) => d.value === shownDay)?.label ?? formatDayKey(shownDay)) : null;
  const tapeNote = current.fixtureData ? "Fixture data" : current.label;
  const mode = clockMode === "live" ? "live" : "replay";
  const multi = panel.count > 1;

  const binSelector = (
    <div className="flex items-center gap-1.5 text-[11px] text-text-faint">
      <span>Bin</span>
      <ToggleGroup aria-label="Profile bin width" size="sm" spacing={0.5} variant="segmented" value={[String(bin)]} onValueChange={(v) => v[0] && app.setBin(Number(v[0]))}>
        {PROFILE_BINS.map((b) => (
          <ToggleGroupItem key={b} value={String(b)} className="h-6 px-1.5 font-mono text-[11px]">
            {b.toFixed(2)}
          </ToggleGroupItem>
        ))}
      </ToggleGroup>
    </div>
  );
  // The panel's controls, as on the dashboard: the paperclip (link every chart to the next ticker)
  // and the screen × n menu. The paperclip only matters with several charts.
  const panelControls = (
    <>
      {multi && <LinkChartsToggle linked={panel.linked} onChange={actions.setLinked} />}
      <MultiViewMenu count={panel.count} onChange={actions.setCount} />
    </>
  );
  const selectionText = multi ? describeSelection(panel, selection, selected) : null;

  // The charts and the tape: the dashboard layout's main area (DashboardPanels' children). The tape
  // sits beside the charts where the panel is wide, under them otherwise (container queries: the
  // panel's own width, so the rail and the right column both count). Switched off in Settings →
  // Panels it closes towards the edge it sits on, taking its gap with it, and the charts grow.
  const main = (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2 @5xl/panel:flex-row">
      <ChartGrid kind="practice" detachable shown={shown} feed={feed} trading={trading} fixture={current.fixtureData} onSearch={openSearch} onDay={onDay} detectionSelection={episode} look={look} onSelectedData={selectedChart.set} />
      <Reveal
        show={showTape}
        className={cn("min-h-0 shrink-0 @5xl/panel:grid-rows-[1fr]", showTape ? "@5xl/panel:grid-cols-[1fr]" : "-mt-2 @5xl/panel:mt-0 @5xl/panel:-ml-2 @5xl/panel:grid-cols-[0fr]")}
        innerClassName="flex flex-col"
      >
        <section aria-label="Time and sales" className="flex min-h-0 flex-1 flex-col gap-1.5 rounded-xl bg-card p-3 @5xl/panel:w-60">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <h2 className="panel-title flex-1">Time &amp; sales{multi && <span className="ml-1.5 font-normal text-text-faint">{symbol}</span>}</h2>
            <span className="text-[10px] text-text-faint">{tapeNote}</span>
          </div>
          <SelectedTape store={selectedChart} compact={phone} maxRows={stacked ? 6 : 12} />
          {binSelector}
        </section>
      </Reveal>
    </div>
  );

  // The replay's player, or its "Practice" button while stopped, in the header (owner, 2026-12-27:
  // the bar under the charts took their height). One for every chart: they all run on one clock.
  const replay = (
    <PracticeReplay
      feed={feed}
      store={selectedChart}
      alerts={replayAlerts}
      days={dayOptions}
      day={replayDay}
      pendingDay={pendingDay}
      onDayChange={onDayChange}
      onDayMenuOpenChange={(open: boolean) => open && replayDays.refresh()}
      onTickerClick={openSearch}
      searching={searchOpen}
      onOpenTicker={pick}
      about={<AboutPractice day={dayLabel} off={off} />}
      phone={phone}
    />
  );

  return (
    <div className="flex h-full min-h-0 flex-col gap-2 p-3 text-foreground">
      {phone ? (
        // Phone layout (no rail): the replay on a line of its own, then the account, the panel's
        // controls and the Settings gear; each chart's ticker is in its own toolbar.
        <header className="flex min-w-0 flex-col gap-1.5">
          {replay}
          <div className="flex items-center gap-2">
            <PaperSummary state={trading?.state ?? null} className="mr-auto min-w-0" />
            {panelControls}
            <SourceChip choice={current} mode={mode} />
            <SettingsButton />
          </div>
          {selectionText && <span className="truncate text-xs text-text-faint">{selectionText}</span>}
          <AssistantChip onPick={pick} className="self-start" />
          <NotInPractice panels={off} />
          {search}
        </header>
      ) : (
        // Three parts, as on the dashboard: equal side parts put the search pill at the content's
        // exact centre, where the quick-open panel drops down. Here the sides never give way (the
        // Practice marker must always read in full); the pill gives up width first instead.
        <header className="flex items-center gap-4">
          <div className="flex min-w-max flex-1 basis-0 items-center gap-2">
            {/* The rail's collapse toggle at the far left. */}
            <NavToggle />
            {replay}
            <AssistantChip onPick={pick} />
            {selectionText && <span className="truncate text-xs text-text-faint">{selectionText}</span>}
            <NotInPractice panels={off} className="hidden min-[1800px]:inline" />
          </div>
          <SearchPill ref={pillRef} className="min-w-0 overflow-hidden" onOpen={openSearch} />
          <div className="flex min-w-max flex-1 basis-0 items-center justify-end gap-3">
            <PaperSummary state={trading?.state ?? null} />
            <div className="flex items-center gap-2">{panelControls}</div>
            <SourceChip choice={current} mode={mode} />
          </div>
          {search}
        </header>
      )}

      {/* The live dashboard's panels around the charts (DashboardPanels: the right column and the
          bottom row, each panel shown while it has items), every one on the replay market. */}
      <ScrollArea className="flex-1" viewportClassName="@container/panel flex flex-col">
        <DashboardPanels ross={feed.ross} rocket={feed.rocket} detection={feed.detection} favorites={feed.favorites} pressure={feed.pressure} movers={feed.movers} hod={feed.hod} pending={feed.pending} opportunities={feed.opportunities} trades={pastTrades} tradesOptions={tradesOptions} hidden={hiddenPanels} order={panelOrder} onMove={dropPanel} onPick={pick} onEpisodePick={pickEpisode} onEpisodeClear={clearEpisode} sideColumn={PRACTICE_SIDE}>
          {main}
        </DashboardPanels>
      </ScrollArea>

      <OpportunityHost feed={feed} source="replay" />
      {confirmOrder}
    </div>
  );
}

/** Time & sales of the selected chart's ticker (re-renders on its prints only, not the page). */
function SelectedTape({ store, compact, maxRows }: { store: SelectedChart; compact: boolean; maxRows: number }) {
  const tape = useSelectedChart(store, (d) => d?.tape ?? NO_TAPE);
  return <Tape trades={tape} variant={compact ? "compact" : undefined} maxRows={maxRows} />;
}
const NO_TAPE: never[] = [];

interface PracticeReplayProps {
  feed: ChartFeed;
  store: SelectedChart;
  alerts: ReturnType<typeof useReplayAlerts>;
  days: ReplayDayOption[];
  day: string | null;
  pendingDay: string | null;
  onDayChange: (day: string) => void;
  onDayMenuOpenChange: (open: boolean) => void;
  onTickerClick: () => void;
  /** The ticker search is open. */
  searching: boolean;
  onOpenTicker: (symbol: string) => void;
  about: ReactNode;
  phone: boolean;
}

/**
 * The replay's controls for the whole panel. Play, pause, speed, a seek and a day switch are the one
 * shared replay's (the server rebuilds and resends every chart's snapshot); the ticker, its price
 * and the volume histogram are the selected chart's.
 */
function PracticeReplay({ feed, store, alerts, days, day, pendingDay, onDayChange, onDayMenuOpenChange, onTickerClick, searching, onOpenTicker, about, phone }: PracticeReplayProps) {
  const clock = useSelectedChart(store, (d) => d?.clock ?? null);
  const series = useSelectedChart(store, (d) => d?.series);
  const symbol = useSelectedChart(store, (d) => d?.symbol ?? "");
  const last = useMemo(() => lastCandle(series ? buildSlots(series.candles, series.gaps) : []), [series]);
  // Bands change only when the trading day does, not on every clock tick.
  const dayKey = clock ? formatEtDateKey(tradingDayOf(clock.now)) : "";
  const bands = useMemo(() => {
    if (!dayKey) return [];
    const [year, month, d] = dayKey.split("-").map(Number) as [number, number, number];
    // The server's schedule for the day when the chart has one (an early close ends at 13:00).
    return sessionBands({ year, month, day: d }, series?.sessions);
  }, [dayKey, series?.sessions]);
  // The speed segments are 1× to 30× (chart-core REPLAY_SPEEDS): the server's Max is never offered
  // here (owner, 2026-11-23), since above about 30× the Runners board skips seconds.
  // Play/Pause shows a press at once and keeps it until the server's clock agrees, so a missed
  // clock frame can never leave the button sending the same command again (feed/useReplayPlay.ts).
  const playState = useReplayPlay(feed, clock);
  const [stopped, setStopped] = useReplayStopped(playState.playing);
  const [open, setOpen] = useState(false);
  // The ticker search replaces the dialog while it is open and gives way to it again afterwards,
  // picked or not, so choosing a stock never loses the rest of the setup.
  const [away, setAway] = useState<"no" | "asked" | "searching">("no");
  if (away === "asked" && searching) setAway("searching");
  if (away === "searching" && !searching) {
    setAway("no");
    setOpen(true);
  }
  return (
    <ReplayPlayer
      stopped={stopped}
      // Stop pauses where it is; the place in the day and the practice account stay.
      onStop={() => {
        if (playState.playing) playState.press();
        setStopped(true);
      }}
      open={open}
      onOpenChange={setOpen}
      about={about}
      narrow={phone}
      wide={phone}
      clock={clock}
      play={{ playing: playState.playing, pending: playState.pending }}
      onPlayPause={() => {
        setStopped(false);
        playState.press();
      }}
      onSpeedChange={(speed: number) => feed.control({ action: "speed", value: speed })}
      // Jump the replay; the server rebuilds from the session start and resends every chart's snapshot.
      onSeek={(t: number) => feed.control({ action: "seek", value: t })}
      bands={bands}
      // The histogram re-sums the selected chart's candle volume.
      candles={series?.candles ?? []}
      symbol={symbol}
      price={last ? formatPrice(last.c) : ""}
      // The ticker search; its pick loads into the selected chart.
      onTickerClick={() => {
        setOpen(false);
        setAway("asked");
        onTickerClick();
      }}
      alerts={alerts}
      // An "any ticker" alert jump: that ticker loads into the selected chart, as a search pick would.
      onOpenTicker={onOpenTicker}
      days={days}
      day={day ?? currentReplayDay(null, clock)}
      pendingDay={pendingDay}
      // The server rebuilds on the new day and resends every snapshot; the clock's new trading day
      // then refetches the candidates and this list.
      onDayChange={onDayChange}
      onDayMenuOpenChange={onDayMenuOpenChange}
      // Only the charts' stocks (quick) or the whole market; same day and time, the account stays.
      onScopeChange={(scope: ReplayScope) => feed.control({ action: "scope", value: scope })}
    />
  );
}
