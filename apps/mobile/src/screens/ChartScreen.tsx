import {
  buildSlots,
  changeReference,
  createSelectedChart,
  formatDayKey,
  replayDayOptions,
  formatChange,
  formatPrice,
  lastCandle,
  formatEtDateKey,
  sessionBands,
  shownLayers,
  tradingDayOf,
  type Candle,
  type SelectedChart,
} from "@stockwatcher/chart-core";
import { visibleSlots } from "@stockwatcher/app-state";
import { Icon, ReplayDaySheet, ReplayPlayer, Sheet, TapeSheet, themed, useThemeVersion } from "@stockwatcher/chart-native";
import { detectionFamilyLabel, detectionOverlays, detectionStateLabel, groupDetections, rocketItemCount, type ConnectionStatus } from "@stockwatcher/shared";
import { useCallback, useEffect, useLayoutEffect, useMemo, useState, type ComponentProps } from "react";
import { Pressable, ScrollView, StyleSheet, Text, useWindowDimensions, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { DetectionEpisodeDetails } from "../dashboard/DetectionPanel";
import { PracticePanels } from "../dashboard/PracticePanels";
import { ZoneNote } from "../dashboard/ZoneNote";
import { useCandidates, useDetection, useRocket, usePaperTrading, useReplayAlerts, useReplayDays, useZones } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { useConnection } from "../feed/useConnection";
import { useReplayPlay } from "../feed/useReplayPlay";
import { useReducedMotion } from "../motion/useReducedMotion";
import { usePracticeToasts } from "../notifications/practiceToasts";
import { PracticeChart } from "../practice/PracticeChart";
import { usePracticeTrading } from "../practice/usePracticeTrading";
import { useReplayStopped } from "../practice/useReplayStopped";
import { useSelectedChart } from "../practice/selectedChart";
import { TickerSearchSheet } from "../search/TickerSearchSheet";
import { appActions, useApp } from "../state/store";
import { useTickerPress } from "../ui/useTickerPress";
import { SignInScreen } from "./SignInScreen";
import { colors, fonts } from "../theme";
import { StarToggle } from "../ui/StarToggle";

/** The screen's gap between its blocks, which a closed volume-shelf note cancels (Collapse). */
const SCREEN_GAP = 8;
/** The screen's side padding: the replay player's width is the window's less this on each side. */
const SCREEN_PAD = 6;
const NO_CANDLES: readonly Candle[] = [];
/** How long a picked day may read "Loading…" (a refused switch never changes the day). */
const PENDING_DAY_TIMEOUT_MS = 5 * 60_000;
/**
 * From this window width (a tablet on its side) the dashboard's cards sit beside the charts. Below
 * it the screen is chart first (owner, 2026-12-20, from his unfolded Fold): one chart at the full
 * width, the panel's tickers in the switcher row, and the cards in a sheet behind the "Runners"
 * button above the tab bar. It was 600 (sw600dp): unfolded (about 690 dp) that put two cramped
 * charts in the left half, their readouts colliding, beside a Runners column half empty.
 */
const PANELS_BESIDE_MIN = 1000;
/**
 * How many of the practice panel's charts fit on screen (owner, 2026-10-19 for the dashboard: one
 * folded, up to two unfolded, never the web's four; since 2026-12-20 one below PANELS_BESIDE_MIN, two beside the cards). The rest keep their tickers, a tap away in the
 * chart switcher.
 */
const ROOM_CHART_FIRST = 1;
const ROOM_BESIDE = 2;
/**
 * Under this window width the header is compact. Its full row (ticker, price, change, star, the
 * tape button, the charts count, the gear) needs about 420 dp, so on the Fold's cover screen (322 dp
 * at the emulator's 968 px) and a 390 dp phone it was cut off at the right edge (backlog B6,
 * 2026-11-30). Compact: the change sits under the price, the gaps tighten, and the gear goes (the
 * tab bar's Settings, right below, opens the same sheet).
 */
const HEADER_COMPACT_MAX = 440;
const COUNTS = [1, 2, 3, 4] as const;

/**
 * The practice screen (the Chart tab; replay parity plan Phase 1, owner 2026-11-23): the charts on
 * the REPLAY market with the replay player and the order ticket, plus the dashboard's cards on the
 * same replay connection (beside the charts on a wide screen, else in a sheet), and the
 * replay's own alerts as in-app "Practice" toasts. The only screen with replay data: the
 * dashboard reads live only. It connects once (useConnection: token, app store, its own socket).
 *
 * Its charts are the practice page's multi-chart panel (owner, 2026-12-05; app-state `practice`,
 * synced with the web and the desktop): one chart below PANELS_BESIDE_MIN, up to two beside the cards, the
 * selected one always shown. Every chart runs on the one shared replay clock. A ticker picked
 * anywhere (the search, a card, a toast, an alert jump) loads into the selected chart, or every
 * chart while linked.
 */
export function ChartScreen() {
  useThemeVersion();
  const { ready, status, signIn } = useConnection("mobile", "replay");
  if (!ready) return <View style={styles.screen} />;
  // The server refused the hello: no token yet, or not this one (production requires one).
  if (status === "unauthorized") return <SignInScreen rejected={ready.token !== null} onSubmit={signIn} />;
  return <ChartView feed={ready.feed} token={ready.token} status={status} />;
}

function ChartView({ feed, token, status }: { feed: MobileFeed; token: string | null; status: ConnectionStatus }) {
  useThemeVersion();
  const insets = useSafeAreaInsets();
  // App state lives in the one store (src/state/store.ts, @stockwatcher/app-state): the practice
  // panel, bin, trade size, search recents, chart and drawing settings, indicators, levels and
  // drawings sync live with every other client (desktop, web, other phones) and are kept on the
  // server; the toolbox place, pane heights and tools shown are this phone's own layout; the
  // selection, sheets and the inspected candle are this session's.
  // The store's actions (the same functions in every state, so read once; values come through useApp).
  const [app] = useState(appActions);
  const actions = app.panels.practice;
  const panel = useApp((s) => s.practice);
  const selected = useApp((s) => s.practiceSelected);
  // A ticker picked anywhere on this screen loads into the selected practice chart(s), never the
  // live dashboard's.
  const pick = actions.loadIntoSelected;
  // The replay's own alerts as "Practice" toasts, real live ones meanwhile as "Live" toasts.
  usePracticeToasts(feed, pick);
  // The dashboard's cards below the beside width: a sheet over the chart.
  const [panelsOpen, setPanelsOpen] = useState(false);
  // What the selected chart shows (chart-core selectedChart.ts), for the header, the bar and the tape.
  const [selectedChart] = useState(createSelectedChart);
  // The trading day the replay clock is on; it changes on a day switch (and once a night while playing).
  const dayKey = useSelectedChart(selectedChart, (d) => (d?.clock ? formatEtDateKey(tradingDayOf(d.clock.now)) : ""));
  const clockDay = dayKey || null;
  const live = useSelectedChart(selectedChart, (d) => d?.clock?.mode === "live");
  const hasClock = useSelectedChart(selectedChart, (d) => !!d?.clock);
  const scope = useSelectedChart(selectedChart, (d) => (d?.clock?.mode === "live" ? undefined : d?.clock?.scope));
  const [detectionDetail, setDetectionDetail] = useState<{ id: string; epoch: string } | null>(null);
  const detection = useDetection(feed.detection);
  const { symbols: candidates, fixture } = useCandidates(token, clockDay, "replay", feed.symbols);
  const replayDays = useReplayDays(token, clockDay);
  const dayOptions = useMemo(() => replayDayOptions(replayDays.state?.days ?? []), [replayDays.state]);
  const daysOpen = useApp((s) => s.daysOpen);
  const layers = useApp((s) => s.layers);
  const settingsOpen = useApp((s) => s.settingsOpen);

  // What each chart shows: its slot's ticker, or (empty slot) a different candidate per chart.
  // Follow the price band: a symbol that leaves it is no longer let through. The fallback is not
  // written back (a phone with a momentarily stale list must not move every other device's chart).
  const shown = panel.slots.slice(0, panel.count).map((slot, i) => {
    const s = slot.symbol ?? candidates[i] ?? candidates[0] ?? null;
    return s && (candidates.length === 0 || candidates.includes(s)) ? s : (candidates[0] ?? s ?? "");
  });
  const active = shown[selected] || null;
  const detectionEpisode = groupDetections(detection.snapshot).find((g) => g.symbol === active)?.selected;
  const detailedEpisode = detectionDetail && detectionDetail.epoch === detection.frame?.runEpoch ? detection.snapshot?.episodes.find((e) => e.episode_id === detectionDetail.id && e.symbol === active) : undefined;
  // Each shown chart's episode marks: the authoritative one for its ticker, or the one inspected on the selected chart.
  const annotationsFor = (symbol: string, isSelected: boolean) => {
    const episodeId = (isSelected ? detailedEpisode?.episode_id : undefined) ?? groupDetections(detection.snapshot).find((g) => g.symbol === symbol)?.selected?.episode_id;
    if (!episodeId || (isSelected && detectionDetail && !detailedEpisode)) return undefined;
    return detectionOverlays(detection.snapshot, symbol, episodeId).map((item) => (detection.connected && !detection.resyncing ? item : { ...item, stale: true, label: `Last known · ${item.label}` }));
  };
  // Drawings and the readout follow the selected chart's symbol; before paint.
  useLayoutEffect(() => app.showSymbol(active ?? ""), [app, active]);
  // Volume shelves' note for the selected ticker (each chart draws its own bands).
  const zones = useZones(feed.rocket, active ?? "");
  const searchOpen = useApp((s) => s.searchOpen);
  const recents = useApp((s) => s.searchRecents);
  const tapeOpen = useApp((s) => s.tapeOpen);
  const reducedMotion = useReducedMotion();
  const { trading, confirm } = usePracticeTrading(usePaperTrading(feed), reducedMotion);

  // The Fold's cover screen or unfolded: the replay sheet picks its artboard from this width.
  const { width: windowWidth } = useWindowDimensions();
  const panelsBeside = windowWidth >= PANELS_BESIDE_MIN;
  const compact = windowWidth < HEADER_COMPACT_MAX;
  const visible = visibleSlots(panel.count, selected, panelsBeside ? ROOM_BESIDE : ROOM_CHART_FIRST);
  const offline = status !== "open";
  const replayDay = replayDays.state?.day ?? clockDay;
  // The date is the day picker only when there is something to pick (replay mode, days offered).
  const canPickDay = !live && hasClock && !!replayDay && dayOptions.length > 0;
  // A picked day the server is still switching to: a whole-market rebuild takes a minute or two,
  // and without this the sheet closed on the old date as if the pick was ignored (owner,
  // 2026-10-23; the web's ReplayPlayer `pendingDay`). Cleared once the replay names it, or after
  // a timeout when the server refused it.
  const [pendingDay, setPendingDay] = useState<string | null>(null);
  if (pendingDay && replayDay === pendingDay) setPendingDay(null);
  useEffect(() => {
    if (!pendingDay) return;
    const id = setTimeout(() => setPendingDay(null), PENDING_DAY_TIMEOUT_MS);
    return () => clearTimeout(id);
  }, [pendingDay]);
  // The server's own word first: it covers a switch made from another device or by the MCP.
  const serverLoading = useSelectedChart(selectedChart, (d) => d?.clock?.loading?.day ?? null);
  const loadingDay = serverLoading ?? (pendingDay && pendingDay !== replayDay ? pendingDay : null);
  // The day's Runners entries: the scrubber's alert dots and the Prev/Next alert jumps.
  const replayAlerts = useReplayAlerts(token, replayDay ?? clockDay);
  const select = useCallback((i: number) => actions.select(i), [actions]);
  const cycleCount = () => actions.setCount(COUNTS[panel.count % COUNTS.length]!);
  // How many charts the panel holds, only where more than one fits on screen (owner, 2026-12-28: a
  // phone has no room for two, so there it only added tickers to the switcher). The panel is shared:
  // the charts set up on the web or the desktop stay, one tap away in the switcher.
  const countButton = panelsBeside && (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${panel.count} ${panel.count === 1 ? "chart" : "charts"} in the practice panel, change`}
      onPress={cycleCount}
      hitSlop={6}
      style={({ pressed }) => [styles.countButton, pressed && { backgroundColor: colors.bgRow }]}
    >
      <Icon name="screen" color={colors.textDim} size={15} />
      <Text style={styles.countText}>×{panel.count}</Text>
    </Pressable>
  );
  // The chart switcher: every chart of the panel by its ticker, when more charts are in it than
  // fit (owner's Fold, 2026-12-05): a tap selects that chart, which brings it on screen. The
  // selected one is the raised segment (no accent: the accent is the chart's ring).
  const switcher = panel.count > visible.length || (panelsBeside && panel.count > 1);

  return (
    // No bottom inset: the main nav's tab bar sits below this screen and takes the home-indicator inset.
    <View style={[styles.screen, { paddingTop: insets.top + 4, paddingBottom: 4 }]}>
      <View style={[styles.header, compact && styles.headerCompact]}>
        <SelectedQuote store={selectedChart} compact={compact} onSearch={() => app.setSearchOpen(true)} />
        {/* Time and sales. */}
        <Pressable accessibilityRole="button" accessibilityLabel="Time and sales" accessibilityState={{ expanded: tapeOpen }} onPress={() => app.setTapeOpen(true)} hitSlop={6} style={({ pressed }) => [styles.tapeButton, (pressed || tapeOpen) && { backgroundColor: colors.bgRow }]}>
          <Icon name="menu" color={colors.textDim} size={15} />
        </Pressable>
        {!compact && !switcher && countButton}
        {/* No "Practice" label (owner, 2026-12-28): the tab bar already says which page this is. The
            chip is for what it does not say: the connection is down, or this market is live. */}
        {(offline || live) && (
          <View
            style={[styles.chip, compact && styles.chipCompact, { backgroundColor: offline ? colors.criticalBg : colors.goodBg }]}
            accessible
            accessibilityRole="image"
            accessibilityLabel={offline ? `Connection ${status}` : "Live market, simulated trading"}
          >
            {offline ? <Text style={[styles.chipText, { color: colors.critical }]}>{status}</Text> : <Icon name="live" color={colors.good} size={15} />}
          </View>
        )}
        {/* Settings (owner request 2026-10-18), at the header's right edge as on the web: the search button's
            round 32 pt chip, neutral, raised while its sheet is open. Not in the compact header: the tab
            bar's Settings sits right below it. */}
        {!compact && (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Settings"
          accessibilityState={{ expanded: settingsOpen }}
          onPress={() => app.setSettingsOpen(true)}
          hitSlop={6}
          style={({ pressed }) => [styles.roundButton, (pressed || settingsOpen) && { backgroundColor: colors.bgRow }]}
        >
          <Icon name="settings" color={settingsOpen ? colors.accent : colors.textDim} size={15} />
        </Pressable>
        )}
      </View>

      {switcher && (
        <View style={styles.switcher} accessibilityRole="tablist" accessibilityLabel="Practice charts">
          {shown.map((s, i) => {
            const on = i === selected;
            return (
              <Pressable
                key={i}
                accessibilityRole="tab"
                accessibilityState={{ selected: on }}
                accessibilityLabel={`Chart ${i + 1}: ${s}`}
                onPress={() => select(i)}
                style={({ pressed }) => [styles.segment, (on || pressed) && styles.segmentOn]}
              >
                <Text numberOfLines={1} style={[styles.segmentText, on && styles.segmentTextOn]}>{s || `Chart ${i + 1}`}</Text>
              </Pressable>
            );
          })}
          {/* The paperclip: link every chart to the next ticker (the web's LinkChartsToggle). */}
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={panel.linked ? "Charts linked: a ticker loads into every chart" : "Link all charts to the next ticker"}
            accessibilityState={{ selected: panel.linked }}
            onPress={() => actions.setLinked(!panel.linked)}
            hitSlop={6}
            style={({ pressed }) => [styles.roundButton, (pressed || panel.linked) && { backgroundColor: colors.bgRow }]}
          >
            <Icon name="paperclip" color={panel.linked ? colors.accent : colors.textDim} size={15} />
          </Pressable>
          {countButton}
        </View>
      )}

      <ZoneNote note={shownLayers(layers).shelves ? zones.note : null} reducedMotion={reducedMotion} gap={SCREEN_GAP} style={styles.zone} />

      {/* Only with the detector on and an episode for this ticker (see TickerChartScreen). */}
      {detection.enabled === true && detectionEpisode ? (
      <View style={styles.detectionSummary}>
        <Text style={styles.detectionMeta}>Detection · experimental · {detection.frame?.source ?? "replay source pending"} · {detection.snapshot?.fidelity.replace(/_/g, " ") ?? "fidelity pending"} · canonical 15s{detection.connected ? "" : " · current assessment unavailable"}</Text>
        <Pressable accessibilityRole="button" accessibilityLabel="Inspect the chart's authoritative detection episode" onPress={() => setDetectionDetail({ id: detectionEpisode.episode_id, epoch: detection.frame!.runEpoch })} style={styles.detectionButton}><Text style={styles.detectionState}>{detectionFamilyLabel(detectionEpisode.family)} · {detectionStateLabel(detectionEpisode.state)} · details</Text></Pressable>
      </View>
      ) : null}

      <View style={styles.body}>
        <View style={styles.charts}>
          {visible.map((i) => (
            <PracticeChart
              key={i}
              index={i}
              slot={panel.slots[i]!}
              symbol={shown[i] ?? ""}
              feed={feed}
              trading={trading}
              selected={i === selected}
              ring={visible.length > 1}
              formingLabel={live ? undefined : "Forming"}
              detection={annotationsFor(shown[i] ?? "", i === selected)}
              store={selectedChart}
              onSelect={select}
            />
          ))}
        </View>
        {panelsBeside && <PracticePanels feed={feed} token={token} onPick={pick} reducedMotion={reducedMotion} style={styles.side} />}
      </View>

      {/* The replay's player, or its day button while stopped: the web's workflow (owner, 2026-12-28).
          One for every chart: they all run on the one replay clock. */}
      <PracticeReplay
        store={selectedChart}
        feed={feed}
        width={windowWidth - 2 * SCREEN_PAD}
        picking={searchOpen || daysOpen}
        // The ticker search sheet; its pick loads into the selected chart.
        onTickerPress={() => app.setSearchOpen(true)}
        day={replayDay}
        dayLabel={replayDay ? (dayOptions.find((d) => d.value === replayDay)?.label ?? formatDayKey(replayDay)) : null}
        loadingDay={loadingDay ? formatDayKey(loadingDay) : null}
        onDayPress={
          canPickDay
            ? () => {
                replayDays.refresh();
                app.setDaysOpen(true);
              }
            : undefined
        }
        alerts={replayAlerts}
        // An "any ticker" alert jump: that ticker loads into the selected chart, as a search pick would.
        onOpenTicker={pick}
        reducedMotion={reducedMotion}
      />
      {/* The dashboard's cards (beside the charts from PANELS_BESIDE_MIN): the owner's "Runners"
          button above the tab bar, in reach of the thumb, where the header's round panels button
          was. A tapped row loads its ticker and closes the sheet. */}
      {!panelsBeside && <RunnersButton channel={feed.rocket} open={panelsOpen} onPress={() => setPanelsOpen(true)} />}
      <TickerSearchSheet
        open={searchOpen}
        onClose={() => app.setSearchOpen(false)}
        symbols={candidates}
        search={feed.quoteSearch}
        mock={fixture}
        current={active ?? ""}
        recents={recents}
        onSelect={pick}
        reducedMotion={reducedMotion}
      />
      <SelectedTapeSheet store={selectedChart} open={tapeOpen} onClose={() => app.setTapeOpen(false)} />
      <ReplayDaySheet
        open={daysOpen}
        onClose={() => app.setDaysOpen(false)}
        days={dayOptions}
        day={replayDay}
        // The server rebuilds on that day and resends every snapshot; the clock's new trading day
        // then refetches the candidates and the day list.
        onSelect={(day) => {
          setPendingDay(day);
          feed.control({ action: "day", value: day });
        }}
        // Only the charts' stocks (quick) or the whole market; same day and time, the account stays.
        scope={scope}
        onScopeChange={(value) => feed.control({ action: "scope", value })}
        reducedMotion={reducedMotion}
      />
      {confirm}
      {!panelsBeside && (
        <Sheet open={panelsOpen} onClose={() => setPanelsOpen(false)} title={`Practice${replayDay ? ` · ${formatDayKey(replayDay)}` : ""}`} reducedMotion={reducedMotion} tall>
          <PracticePanels
            feed={feed}
            token={token}
            onPick={(symbol) => {
              setPanelsOpen(false);
              pick(symbol);
            }}
            reducedMotion={reducedMotion}
          />
        </Sheet>
      )}
      <Sheet open={detectionDetail !== null} onClose={() => setDetectionDetail(null)} title="Replay detection details" reducedMotion={reducedMotion} tall>
        <ScrollView showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
          {detailedEpisode && detection.snapshot ? <DetectionEpisodeDetails episode={detailedEpisode} snapshot={detection.snapshot} currentAvailable={detection.connected && !detection.resyncing} /> : <Text style={styles.detectionMeta}>The replay run changed or the selected episode left bounded history. Select a current detection to inspect.</Text>}
        </ScrollView>
      </Sheet>
    </View>
  );
}

/** The selected chart's ticker (tap: search; tap, then hold: copy), price, change and star. */
function SelectedQuote({ store, compact, onSearch }: { store: SelectedChart; compact: boolean; onSearch: () => void }) {
  const symbol = useSelectedChart(store, (d) => d?.symbol ?? "");
  const series = useSelectedChart(store, (d) => d?.series);
  const last = useMemo(() => lastCandle(series ? buildSlots(series.candles, series.gaps) : []), [series]);
  // Previous close when the server knows it, else the anchor session's first candle: the web
  // header's and the search rows' rule (changeReference in chart-core).
  const reference = useMemo(() => changeReference(series), [series]);
  const change = last && reference ? formatChange(reference.price, last.c) : "";
  const tickerPress = useTickerPress(symbol, onSearch);
  return (
    <>
      <Pressable accessibilityRole="button" accessibilityLabel={`${symbol || "No ticker"}, search tickers`} accessibilityHint="Tap, then press and hold to copy" {...tickerPress} hitSlop={8} style={({ pressed }) => [styles.tickerButton, pressed && { opacity: 0.6 }]}>
        <Text style={styles.symbol}>{symbol || "—"}</Text>
        <Icon name="chevronDown" color={colors.textDim} size={10} />
      </Pressable>
      <View style={compact ? styles.quoteStacked : styles.quote}>
        <Text style={styles.price}>{last ? formatPrice(last.c) : "—"}</Text>
        <Text style={[styles.change, { color: change.startsWith("-") ? colors.critical : colors.good }]}>{change}</Text>
      </View>
      {symbol ? <StarToggle symbol={symbol} /> : null}
    </>
  );
}

/**
 * "Runners (N)": opens the practice cards' sheet. N is the Runners card's own row count (shared
 * rocketItemCount); the count is left out while it has none (the sheet still holds the other cards).
 * Neutral, raised while its sheet is open: the screen's accent action is the replay player's play.
 */
function RunnersButton({ channel, open, onPress }: { channel: MobileFeed["rocket"]; open: boolean; onPress: () => void }) {
  const n = rocketItemCount(useRocket(channel));
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={n > 0 ? `Runners, ${n}, and the practice cards` : "Runners and the practice cards"}
      accessibilityState={{ expanded: open }}
      onPress={onPress}
      hitSlop={4}
      style={({ pressed }) => [styles.runners, (pressed || open) && { backgroundColor: colors.bgRow }]}
    >
      <Icon name="dashboard" color={open ? colors.accent : colors.textDim} size={15} />
      <Text style={styles.runnersText}>Runners</Text>
      {n > 0 && <Text style={styles.runnersCount}>{n}</Text>}
    </Pressable>
  );
}

/** Time and sales of the selected chart's ticker. */
function SelectedTapeSheet({ store, open, onClose }: { store: SelectedChart; open: boolean; onClose: () => void }) {
  const tape = useSelectedChart(store, (d) => d?.tape ?? NO_TAPE);
  const symbol = useSelectedChart(store, (d) => d?.symbol ?? "");
  return <TapeSheet open={open} onClose={onClose} trades={tape} note={symbol || undefined} />;
}
const NO_TAPE: never[] = [];

type PlayerProps = Omit<ComponentProps<typeof ReplayPlayer>, "clock" | "play" | "onPlayPause" | "onSpeedChange" | "onSeek" | "onStop" | "stopped" | "open" | "onOpenChange" | "bands" | "candles" | "symbol" | "price">;

/**
 * The replay's controls for every chart (the web's PracticeReplay): play, pause, speed and a seek
 * are the one shared replay's (the server rebuilds and resends every chart's snapshot); the ticker,
 * price, bands and volume are the selected chart's.
 */
function PracticeReplay({ store, feed, picking, onTickerPress, onDayPress, ...rest }: PlayerProps & { store: SelectedChart; feed: MobileFeed; /** The ticker search or the day sheet is open. */ picking: boolean }) {
  const clock = useSelectedChart(store, (d) => d?.clock ?? null);
  const series = useSelectedChart(store, (d) => d?.series);
  const symbol = useSelectedChart(store, (d) => d?.symbol ?? "");
  const last = useMemo(() => lastCandle(series ? buildSlots(series.candles, series.gaps) : []), [series]);
  // The day's session bands (they change only with the day).
  const dayKey = clock ? formatEtDateKey(tradingDayOf(clock.now)) : "";
  const bands = useMemo(() => {
    if (!dayKey) return [];
    const [year, month, day] = dayKey.split("-").map(Number) as [number, number, number];
    // The server's schedule for the day when the chart has one (an early close ends at 13:00).
    return sessionBands({ year, month, day }, series?.sessions);
  }, [dayKey, series?.sessions]);
  // Play/Pause shows a press at once and keeps it until the server's clock agrees.
  const playState = useReplayPlay(feed, clock);
  const [stopped, setStopped] = useReplayStopped(playState.playing);
  const [open, setOpen] = useState(false);
  // The ticker search and the day sheet take the replay sheet's place (one modal at a time) and give
  // way to it again afterwards, picked or not, so choosing one never loses the rest of the setup.
  const [away, setAway] = useState<"no" | "asked" | "picking">("no");
  if (away === "asked" && picking) setAway("picking");
  if (away === "picking" && !picking) {
    setAway("no");
    setOpen(true);
  }
  const handOff = (go: () => void) => () => {
    setOpen(false);
    setAway("asked");
    go();
  };
  return (
    <ReplayPlayer
      {...rest}
      clock={clock}
      play={playState}
      onPlayPause={() => {
        setStopped(false);
        playState.press();
      }}
      stopped={stopped}
      // Stop pauses where it is; the place in the day and the practice account stay.
      onStop={() => {
        if (playState.playing) playState.press();
        setStopped(true);
      }}
      open={open}
      onOpenChange={setOpen}
      onTickerPress={handOff(onTickerPress)}
      onDayPress={onDayPress && handOff(onDayPress)}
      onSpeedChange={(value) => feed.control({ action: "speed", value })}
      onSeek={(t) => feed.control({ action: "seek", value: t })}
      bands={bands}
      candles={series?.candles ?? NO_CANDLES}
      symbol={symbol}
      price={last ? formatPrice(last.c) : ""}
    />
  );
}

const styles = themed(() => StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.bg, paddingHorizontal: SCREEN_PAD, gap: SCREEN_GAP },
  zone: { paddingHorizontal: 2 },
  header: { flexDirection: "row", alignItems: "center", gap: 8 },
  headerCompact: { gap: 6 },
  quote: { flexDirection: "row", alignItems: "center", gap: 8 },
  quoteStacked: { gap: 0 },
  tickerButton: { flexDirection: "row", alignItems: "center", gap: 4 },
  tapeButton: { marginLeft: "auto", width: 32, height: 32, borderRadius: 16, alignItems: "center", justifyContent: "center", backgroundColor: colors.bgPanel },
  roundButton: { width: 32, height: 32, borderRadius: 16, alignItems: "center", justifyContent: "center", backgroundColor: colors.bgPanel },
  countButton: { flexDirection: "row", alignItems: "center", gap: 4, height: 32, borderRadius: 16, paddingHorizontal: 10, backgroundColor: colors.bgPanel },
  countText: { color: colors.textDim, fontSize: 12, fontVariant: ["tabular-nums"] },
  symbol: { color: colors.text, fontFamily: fonts.semibold, fontSize: 16 },
  price: { color: colors.text, fontSize: 16, fontVariant: ["tabular-nums"] },
  change: { fontSize: 11, fontVariant: ["tabular-nums"] },
  chip: { flexDirection: "row", alignItems: "center", gap: 6, backgroundColor: colors.bgPanel, borderRadius: 999, paddingHorizontal: 10, paddingVertical: 4, alignSelf: "center" },
  chipCompact: { paddingHorizontal: 8 },
  chipText: { color: colors.textDim, fontSize: 11, fontWeight: "500" },
  // The chart switcher: a segmented row (raised segment = selected), then the paperclip and the count.
  switcher: { flexDirection: "row", alignItems: "center", gap: 6 },
  segment: { flex: 1, minWidth: 0, height: 32, borderRadius: 16, alignItems: "center", justifyContent: "center", paddingHorizontal: 8, backgroundColor: colors.bgPanel },
  segmentOn: { backgroundColor: colors.bgRow },
  segmentText: { color: colors.textDim, fontFamily: fonts.semibold, fontSize: 12 },
  segmentTextOn: { color: colors.text },
  // The Runners button: a 40 pt segment across the screen (44 with its hit slop), the switcher's look.
  runners: { flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 6, height: 40, borderRadius: 20, backgroundColor: colors.bgPanel },
  runnersText: { color: colors.text, fontFamily: fonts.semibold, fontSize: 13 },
  runnersCount: { color: colors.textDim, fontSize: 12, fontVariant: ["tabular-nums"] },
  // The charts, and on a wide screen the cards beside them (about 40 % of the width, at most 380 pt).
  body: { flex: 1, flexDirection: "row", gap: SCREEN_GAP },
  charts: { flex: 1, gap: SCREEN_GAP },
  side: { flex: 0, width: "40%", maxWidth: 380 },
  detectionSummary: { gap: 2 },
  detectionMeta: { color: colors.textFaint, fontFamily: fonts.regular, fontSize: 10, lineHeight: 14 },
  detectionButton: { minHeight: 34, justifyContent: "center" },
  detectionState: { color: colors.accent, fontFamily: fonts.semibold, fontSize: 11 },
}));
