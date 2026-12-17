import type { PanelSlot } from "@stockwatcher/app-state";
import { PROFILE_BINS } from "@stockwatcher/app-state";
import { indicatorDemand, type ChartLayers, type DetectionOverlay, type IndicatorSpec, type SelectedChart } from "@stockwatcher/chart-core";
import { CandleChart, themed, useThemeVersion, type ChartTrading } from "@stockwatcher/chart-native";
import { memo, useLayoutEffect, useMemo, useSyncExternalStore } from "react";
import { StyleSheet, View } from "react-native";

import { useChartFeed, useZones } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { appActions, getLoadedStore, useApp } from "../state/store";
import { colors } from "../theme";

/** The chart's look on a phone (the single practice chart's, unchanged). */
const OPTIONS = { priceAxisWidth: 52, volumeHeight: 40, timeAxisHeight: 18, paneGap: 4, fontSize: 10, timeLabelSpacing: 60, indicatorPaneHeight: 56, showProfile: true, profileWidth: 0.2 };
const NO_DETECTION: readonly DetectionOverlay[] = [];

export interface PracticeChartProps {
  index: number;
  slot: PanelSlot;
  /** The slot's ticker, or the screen's fallback while it has none (never written back). */
  symbol: string;
  feed: MobileFeed;
  trading: ChartTrading;
  /** The selected chart: it tells the screen what it shows (header, replay bar, tape). */
  selected: boolean;
  /** Ring the selection (only with more than one chart on screen). */
  ring: boolean;
  /** "Forming" on the last bar while replaying. */
  formingLabel?: string;
  detection?: readonly DetectionOverlay[];
  store: SelectedChart;
  onSelect: (index: number) => void;
}

/**
 * One chart of the practice panel on the phone (owner, 2026-12-05; the web's ChartCell): its own
 * slot of the screen's one replay connection (`d0`…`d3`), its slot's ticker and timeframe, the
 * person's synced indicators (or this chart's own while studies are not linked), levels, settings
 * and this ticker's drawings, and the order ticket on the practice account. A touch anywhere in it
 * selects it; the selected chart is ringed with the accent (an inset shadow, never a border) when
 * two are on screen. Memoised: the screen re-renders for its header, not for every chart.
 */
export const PracticeChart = memo(function PracticeChart({ index, slot, symbol, feed, trading, selected, ring, formingLabel, detection, store, onSelect }: PracticeChartProps) {
  // A memo: re-render on a theme switch so the ring and the chart pick up the new palette.
  useThemeVersion();
  const app = appActions();
  const panel = app.panels.practice;
  const bin = useApp((s) => s.bin);
  const chartSettings = useApp((s) => s.chartSettings);
  const chartSettingsFromRemote = useApp((s) => s.chartSettingsFromRemote);
  const drawingSettings = useApp((s) => s.drawingSettings);
  const sharedIndicators = useApp((s) => s.indicators);
  const sharedLayers = useApp((s) => s.layers);
  const tradeQty = useApp((s) => s.tradeQty);
  const inspectT = useApp((s) => (selected ? s.inspectT : null));
  // The store on the phone always has a device slice (loadAppStore); the fallbacks only satisfy the type.
  const toolbox = useApp((s) => s.device?.toolbox);
  const paneHeights = useApp((s) => s.device?.paneHeights);
  const toolsVisible = useApp((s) => s.device?.toolsVisible ?? true);
  // Settings → Chart → "Same indicators and levels on every chart": linked, every chart shows and
  // edits the shared set; unlinked, this chart has its own (the panel slot), as on the web.
  const linked = chartSettings.visibility.linkStudies;
  const indicators = linked ? sharedIndicators : (slot.indicators ?? sharedIndicators);
  const layers = linked ? sharedLayers : (slot.layers ?? sharedLayers);
  const onIndicatorsChange = linked ? app.setIndicators : (next: IndicatorSpec[]) => panel.setIndicators(index, next);
  const onLayersChange = linked ? app.setLayers : (next: ChartLayers) => panel.setLayers(index, next);
  // What the chart shows of its indicators (and whether its zones layer is on), for the server to
  // compute (indicators.v1, zones.v1).
  const demand = useMemo(() => indicatorDemand(indicators, chartSettings, layers), [indicators, chartSettings, layers]);
  // The one trade list on this screen (Time and sales) is the selected chart's.
  const tapeOpen = useApp((s) => selected && s.tapeOpen);
  const { series, clock, tape, indicators: serverIndicators, loadIndicatorHistory, levels: serverLevels, zones: serverZones, macdStyles } = useChartFeed(feed, symbol, slot.timeframe, bin, `d${index}`, demand, tapeOpen);
  // This ticker's drawings, synced per drawing (another device's edit of a different drawing is never overwritten).
  const drawingsHandle = useMemo(() => getLoadedStore().drawingsFor(symbol), [symbol]);
  const drawings = useSyncExternalStore(drawingsHandle.subscribe, drawingsHandle.get);
  // Volume shelves for this ticker from the connection's Runners channel (zones.ts).
  const zones = useZones(feed.rocket, symbol);

  // The selected chart tells the screen what it shows, before paint.
  useLayoutEffect(() => {
    if (selected) store.set({ symbol, series, tape, clock });
  }, [selected, store, symbol, series, tape, clock]);

  return (
    <View
      style={styles.cell}
      // A touch anywhere selects the chart, without taking the touch from the chart's own gestures.
      onStartShouldSetResponderCapture={() => {
        onSelect(index);
        return false;
      }}
      accessibilityLabel={`Practice chart ${index + 1}: ${symbol}${ring && selected ? ", selected" : ""}`}
    >
      <CandleChart
        style={styles.chart}
        toolbar
        inspector
        formingLabel={formingLabel}
        symbol={symbol}
        series={series}
        timeframe={slot.timeframe}
        // The inspected candle is the selected chart's (one readout on a phone).
        inspectT={inspectT}
        onInspectChange={selected ? app.setInspectT : undefined}
        settings={chartSettings}
        onSettingsChange={app.setChartSettings}
        settingsFromRemote={chartSettingsFromRemote}
        drawingSettings={drawingSettings}
        indicators={indicators}
        onIndicatorsChange={onIndicatorsChange}
        indicatorColorActions={app.indicatorColorActions}
        serverIndicators={serverIndicators}
        macdStyles={macdStyles}
        onIndicatorHistory={loadIndicatorHistory}
        serverLevels={serverLevels}
        serverZones={serverZones}
        drawings={drawings}
        onDrawingsChange={drawingsHandle.set}
        trading={trading}
        tradeQty={tradeQty}
        onTradeQtyChange={app.setTradeQty}
        toolboxPlacement={toolbox}
        onTimeframeChange={(tf) => panel.setTimeframe(index, tf)}
        toolsVisible={toolsVisible}
        onToolsVisibleChange={app.setToolsVisible}
        layers={layers}
        onLayersChange={onLayersChange}
        now={clock?.now ?? null}
        onToolboxPlacementChange={app.setToolbox}
        paneHeights={paneHeights}
        onPaneHeightsChange={app.setPaneHeights}
        profileBins={PROFILE_BINS}
        profileBin={bin}
        onProfileBinChange={app.setBin}
        // The session volume profile sits inside the chart on a phone (no room for a side panel), as on the web's phone layout.
        options={OPTIONS}
        barSpacing={8}
        label={`Practice chart ${index + 1}: ${symbol} ${slot.timeframe} candles`}
        detection={detection ?? NO_DETECTION}
        volumeShelves={zones.bands}
      />
      {/* Over the chart (an inset shadow on the cell itself would be painted over by it). */}
      {ring && selected && <View pointerEvents="none" style={[StyleSheet.absoluteFill, styles.ring]} />}
    </View>
  );
});

// Live with the theme (chart-native liveTheme): the accent ring follows a Light/Dark switch.
const styles = themed(() => StyleSheet.create({
  cell: { flex: 1, borderRadius: 12 },
  // The selection ring: a 1 pt inset shadow in the accent (no-borders rule; the web's ChartCell ring).
  ring: { borderRadius: 12, boxShadow: `inset 0 0 0 1px ${colors.accent}` },
  chart: { flex: 1 },
}));
