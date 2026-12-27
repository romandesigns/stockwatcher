import type { DashboardSlot, PanelKind } from "@stockwatcher/app-state";
import { buildSlots, changeReference, formatChange, formatEtDateKey, formatPrice, indicatorDemand, lastCandle, tradingDayOf, type ChartLayers, type ChartOptions, type IndicatorSpec, type SelectedChartData, type Timeframe } from "@stockwatcher/chart-core";
import { CandleChart, Icon, type ChartTrading } from "@stockwatcher/chart-web";
import { cn, Tip, TOUCH_HIT } from "@stockwatcher/chart-web/ui";
import { TickerLabel } from "../lib/TickerLabel.tsx";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { ChartFeed } from "../feed/types.ts";
import { useChartFeed } from "../feed/useChartFeed.ts";
import { useChartAlerts, useChartDrawingAlerts } from "../alerts/useChartAlerts.ts";
import { useMediaQuery } from "../lib/useMediaQuery.ts";
import { getAppStore, useApp } from "../state/store.ts";
import { BREAKOUT_LABEL, bindNoticeContext, breakoutClockText, breakoutOverlays, breakoutSummary, detectionOverlays } from "@stockwatcher/shared";
import { formatEtTime12 } from "@stockwatcher/chart-core";
import { useDetection } from "../feed/useDetection.ts";
import { useZones } from "../feed/useZones.ts";
import { ZoneNote } from "./ZoneNote.tsx";
import { StarButton } from "../favorites/StarButton.tsx";
import type { WindowRect } from "./chartWindowOpen.ts";
import { useDragOut } from "./useDragOut.ts";

/** A compact chart for a panel of up to four. */
const CELL_CHART: Partial<ChartOptions> = { fontSize: 10, timeLabelSpacing: 64 };

/** What the selected cell shows, for the page around the panel (the practice page's replay bar and tape). */
export type CellData = SelectedChartData;

/**
 * The practice page's chart look where it differs from the dashboard's: with one chart it keeps the
 * single practice chart's options, saved layout and drawing tools; "Forming" marks the last bar.
 */
export interface CellLook {
  options?: Partial<ChartOptions>;
  persistKey?: string;
  defaultToolsVisible?: boolean;
  barSpacing?: number;
  formingLabel?: string;
}

export interface ChartCellProps {
  /** Which panel the cell belongs to (app-state PanelKind): the live dashboard's or the practice page's. */
  kind?: PanelKind;
  index: number;
  slot: DashboardSlot;
  /** What this cell shows: the slot's ticker, or a candidate while the slot has none (never written back). */
  symbol: string;
  feed: ChartFeed;
  trading: ChartTrading | null;
  selected: boolean;
  /** Mark the selection (only meaningful with more than one chart). */
  showSelection: boolean;
  /** The panel shows more than one chart (the timeframe becomes the compact wheel). */
  multi: boolean;
  fixture: boolean;
  /** A press on the chart: `extend` is Shift held (add to / remove from the multi-selection). */
  onSelect: (index: number, extend: boolean) => void;
  /** Focus reached the chart without a press (Tab): selects it unless it already is. */
  onFocusSelect: (index: number) => void;
  /** Opens the ticker search for this chart. */
  onPickTicker: (index: number) => void;
  /** Reports the trading day this cell's clock is on (the candidates follow it). */
  onDay: (day: string | null) => void;
  detectionSelection?: { episodeId: string; runEpoch: string };
  /** Practice: overrides of the chart's look (CellLook). */
  look?: CellLook;
  /** Called with what this cell shows while `publish` is on (the selected cell). */
  onData?: (data: CellData) => void;
  publish?: boolean;
  /**
   * The header's window control (owner, 2026-12-21: charts detachable to another monitor). `out` on
   * the dashboard: the pop-out button, and dragging the header out of the window; `in` in a
   * chart's own window: back to its page. Absent: neither.
   */
  windowControl?: { mode: "out"; onPopOut: (index: number, rect: WindowRect) => void } | { mode: "in"; onReturn: () => void };
  /** Extra classes for the cell (a chart in its own window fills it edge to edge). */
  className?: string;
}

/** The height a browser adds above the page (tabs, address bar) or a desktop window its title bar. */
const chromeHeight = () => Math.max(0, window.outerHeight - window.innerHeight);

/** Where a cell would open as a window over its own place on the screen (the pop-out button). */
function rectOverCell(el: Element): WindowRect {
  const r = el.getBoundingClientRect();
  return { x: window.screenX + r.left, y: window.screenY + chromeHeight() + r.top - 32, width: r.width, height: r.height + 32 };
}

/**
 * One chart of a multi-chart panel (the dashboard's, or the practice page's on its replay
 * connection: `kind`), in its own container. It streams on its own slot of the
 * page's one socket (`d0`…`d3`; up to 4 per connection, crates/server/src/ws.rs) and is the same
 * CandleChart as the chart page, with the person's synced indicators, levels, settings and this
 * symbol's drawings. Pressing anywhere in it selects it: the selected chart is ringed with the
 * accent (a 1px inset box shadow on an overlay, never a border: the no-borders rule) and is where a picked ticker loads.
 */
export function ChartCell({ kind = "dashboard", index, slot, symbol, feed, trading, selected, showSelection, multi, fixture, onSelect, onFocusSelect, onPickTicker, onDay, detectionSelection, look, onData, publish, windowControl, className }: ChartCellProps) {
  const [app] = useState(() => getAppStore().getState());
  const panel = app.panels[kind];
  const practice = kind === "practice";
  // A press also moves focus into the cell; that focus must not count as a second, plain select,
  // or Shift+click could never take a chart out of the multi-selection. Focus follows the press
  // within the same event dispatch, before this flag is cleared on the next task.
  const pressing = useRef(false);
  const bin = useApp((s) => s.bin);
  // A phone-width cell has no room for four touch-size segments beside the ticker either.
  const phone = useMediaQuery("(max-width: 600px)");
  const indicators = useApp((s) => s.indicators);
  const chartSettings = useApp((s) => s.chartSettings);
  // Settings → Chart → "Same indicators and levels on every chart" (owner, 2026-10-18): linked, every
  // chart shows and edits the shared set; unlinked, this chart has its own (app-state slot), which
  // starts as the shared one and is written back to the slot only.
  const linked = chartSettings.visibility.linkStudies;
  const ownIndicators = linked ? indicators : (slot.indicators ?? indicators);
  const layers = useApp((s) => s.layers);
  const ownLayers = linked ? layers : (slot.layers ?? layers);
  // This cell's effective list (and its zones layer) goes to the server, which computes them
  // (indicators.v1, zones.v1).
  const demand = useMemo(() => indicatorDemand(ownIndicators, chartSettings, ownLayers), [ownIndicators, chartSettings, ownLayers]);
  const { series, tape, clock, indicators: serverIndicators, levels: serverLevels, zones: serverZones, macdStyles } = useChartFeed(feed, symbol, slot.timeframe, bin, `d${index}`, demand);
  const discovery = useDetection(feed.detection);
  const noticeSelection = useApp((s) => s.noticeSelection);
  // A notice's frozen context is a live dashboard event: never drawn on a practice chart.
  const pickedContext = !practice && !fixture && noticeSelection?.index === index && noticeSelection.context.symbol === symbol && noticeSelection.source === "live" ? noticeSelection.context : undefined;
  const [bound, setBound] = useState(() => bindNoticeContext(null, feed, fixture ? "fixture" : "live", pickedContext));
  const currentBinding = bindNoticeContext(bound, feed, fixture ? "fixture" : "live", pickedContext);
  if (currentBinding !== bound) setBound(currentBinding);
  const noticeContext = !currentBinding.invalidated ? pickedContext : undefined;
  useEffect(() => {
    if (currentBinding.invalidated && pickedContext) app.selectNotice();
  }, [app, currentBinding.invalidated, pickedContext]);
  const annotations = useMemo(() => {
    if (noticeContext) return breakoutOverlays(noticeContext, symbol);
    // Only a picked Signals (or Ross) row's episode is drawn (design canvas, 2026-10-22): no row
    // selected, no marks, so deselecting the row clears the chart. A resolved episode yields none
    // (detectionOverlays), so the marks also leave the moment it resolves.
    const id = detectionSelection && detectionSelection.runEpoch === discovery.frame?.runEpoch ? detectionSelection.episodeId : undefined;
    if (!id) return [];
    return detectionOverlays(discovery.snapshot, symbol, id).map((x) => discovery.connected && !discovery.resyncing ? x : { ...x, stale: true, label: `Last known · ${x.label}` });
  }, [discovery, symbol, detectionSelection, noticeContext]);
  // Volume shelves for this symbol from the Runners channel (subscribed here too, so the bands and
  // the caption show with the Runners tab closed); one object per change, not per frame.
  const zones = useZones(feed.rocket, symbol);

  const fromRemote = useApp((s) => s.chartSettingsFromRemote);
  const onIndicatorsChange = linked ? app.setIndicators : (next: IndicatorSpec[]) => panel.setIndicators(index, next);
  const onLayersChange = linked ? app.setLayers : (next: ChartLayers) => panel.setLayers(index, next);
  const drawingSettings = useApp((s) => s.drawingSettings);
  const tradeQty = useApp((s) => s.tradeQty);
  // This symbol's drawings, synced per drawing like the chart page's.
  const drawingsHandle = useMemo(() => getAppStore().drawingsFor(symbol), [symbol]);
  const drawings = useSyncExternalStore(drawingsHandle.subscribe, drawingsHandle.get);

  // The inspected candle belongs to this cell; a new ticker or timeframe drops it (adjusted while rendering).
  const [inspectT, setInspectT] = useState<number | null>(null);
  const viewKey = `${symbol}/${slot.timeframe}`;
  const [lastView, setLastView] = useState(viewKey);
  if (viewKey !== lastView) {
    setLastView(viewKey);
    setInspectT(null);
  }

  const dayKey = clock ? formatEtDateKey(tradingDayOf(clock.now)) : "";
  // A block body: an effect must return nothing or a cleanup (React 19 throws on any other value).
  useEffect(() => {
    onDay(dayKey || null);
  }, [dayKey, onDay]);

  const slots = useMemo(() => (series ? buildSlots(series.candles, series.gaps) : []), [series]);
  const last = useMemo(() => lastCandle(slots), [slots]);
  const reference = useMemo(() => changeReference(series), [series]);
  const change = last && reference ? formatChange(reference.price, last.c) : "";
  // This symbol's price alerts: lines, the bell, hold to create, drag to move (alerts/useChartAlerts.ts).
  const chartAlerts = useChartAlerts(symbol, last?.c ?? null);
  // Its drawing alerts: the touching cue, fire markers, the toolbox's bell.
  const drawingAlerts = useChartDrawingAlerts(symbol, last?.c ?? null);
  const showRing = showSelection && selected;
  const sectionRef = useRef<HTMLElement>(null);
  // Not on a phone-width screen: a phone has no second monitor, and its browser would only open a tab.
  const popOut = windowControl?.mode === "out" && !phone ? windowControl.onPopOut : null;
  const control = windowControl?.mode === "in" || popOut ? windowControl : undefined;
  // Dropped outside the window: the window opens about there, the header under the pointer.
  const drag = useDragOut((sx, sy) => {
    const el = sectionRef.current;
    if (!popOut || !el) return;
    const r = el.getBoundingClientRect();
    popOut(index, { x: sx - r.width / 2, y: sy - 16, width: r.width, height: r.height + 32 });
  });
  // The selected cell tells the page what it shows (before paint, so the replay bar and the tape
  // never lag a frame behind the chart).
  useLayoutEffect(() => {
    if (publish && onData) onData({ symbol, series, tape, clock });
  }, [publish, onData, symbol, series, tape, clock]);

  return (
    <section
      ref={sectionRef}
      aria-label={`Chart ${index + 1}: ${symbol}${showRing ? ", selected" : ""}`}
      data-selected={selected || undefined}
      data-chart-cell=""
      onPointerDownCapture={(e) => {
        pressing.current = true;
        // With several charts, Shift+press is the multi-select gesture (owner, 2026-11-15). Inside a
        // chart Shift+drag also measures (chart-core gestures.ts), and a Shift+click there left a
        // zero-size measurement behind, so the press stops here and never reaches the chart.
        // Measuring stays on the toolbox's measure tool; a lone chart still Shift+drags to measure.
        if (e.shiftKey && multi) e.stopPropagation();
        onSelect(index, e.shiftKey && multi);
        setTimeout(() => {
          pressing.current = false;
        }, 0);
      }}
      onFocusCapture={() => {
        if (!pressing.current) onFocusSelect(index);
      }}
      className={cn(
        // The ring is an inset 1px shadow on an overlay above the canvas: an outer shadow was clipped
        // by the scrolling panel to just the corners (owner, 2026-10-18), and an inset one on the
        // cell itself is painted over by the chart.
        "relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-xl bg-card p-1.5",
        "after:pointer-events-none after:absolute after:inset-0 after:z-10 after:rounded-xl after:transition-shadow after:duration-150 after:ease-out motion-reduce:after:transition-none",
        showRing && "after:shadow-[inset_0_0_0_1px_var(--color-primary)]",
        className,
      )}
    >
      {/* A header drag in progress: where letting go will open the chart (a quiet veil, no accent). */}
      {popOut && (
        <div
          aria-hidden
          className={cn(
            "pointer-events-none absolute inset-0 z-20 grid place-items-center rounded-xl bg-background/70 text-xs text-muted-foreground opacity-0 transition-opacity duration-150 ease-out motion-reduce:transition-none",
            drag.state !== "idle" && "opacity-100",
          )}
        >
          <span className="flex items-center gap-2 rounded-lg bg-card px-3 py-2 [&_svg]:size-4">
            <Icon name="popOut" />
            {drag.state === "outside" ? "Let go to open it in its own window" : "Drag outside this window to open it there"}
          </span>
        </div>
      )}
      {noticeContext && <Tip label={`${noticeContext.event_id} · ${noticeContext.breakout.policy_id}`}><p role="status" className="m-0 truncate px-2 py-1 text-[10px] text-text-faint">
        {BREAKOUT_LABEL} · frozen event · {breakoutSummary(noticeContext.breakout)} · {breakoutClockText(noticeContext.breakout, (ms) => formatEtTime12(ms, true))}
      </p></Tip>}
      {!noticeContext && (detectionSelection && detectionSelection.runEpoch !== discovery.frame?.runEpoch ? <p role="status" className="m-0 px-2 py-1 text-[10px] text-warning">Selected detection belongs to an earlier run; its chart references are unavailable.</p> : annotations.length > 0 && <Tip label={annotations[0]!.episodeId}><p role="status" className="m-0 truncate px-2 py-1 text-[10px] text-text-faint">{annotations[0]!.label} · experimental · {discovery.frame?.source} / {discovery.snapshot?.fidelity}</p></Tip>)}
      {/* The shelf caption goes with the bands: both follow the "Volume shelves" layer (levels.ts). */}
      <ZoneNote note={ownLayers.shelves ? zones.note : null} className="px-2 py-1" />
      <CandleChart
        className="min-h-0 flex-1"
        toolbar
        inspector
        // The toolbar in its own row above the chart: inside a cell half a screen wide it would sit on the heading.
        toolbarInChart={false}
        // One row (owner, 2026-10-18): the ticker, price and change on the toolbar's left, the
        // timeframe and tools on its right; with several charts the timeframe is the compact wheel
        // (the phone's), since four segments would crowd a half-width cell; so on a phone too.
        headingInToolbar
        timeframeControl={multi || phone ? "wheel" : "segments"}
        heading={
          <div
            className={cn("flex items-center gap-1", popOut && "cursor-grab select-none active:cursor-grabbing")}
            onPointerDown={popOut ? drag.onPointerDown : undefined}
          >
            <div className="flex shrink-0 items-baseline gap-2">
              <Tip label="Change ticker · tap, then hold to copy">
                <TickerLabel symbol={symbol} onTap={() => onPickTicker(index)} aria-label={`${symbol}, change ticker`} className="text-sm" />
              </Tip>
              <span className="font-mono text-sm tabular-nums">{last ? formatPrice(last.c) : "—"}</span>
              <span className={cn("font-mono text-[11px]", change.startsWith("-") ? "text-critical" : "text-good")}>{change}</span>
            </div>
            {symbol && <StarButton symbol={symbol} className="pointer-events-auto" />}
            {control && (
              <Tip label={control.mode === "out" ? "Open in its own window · or drag the header out" : "Back to the dashboard"}>
                <button
                  type="button"
                  aria-label={control.mode === "out" ? `Open chart ${index + 1} in its own window` : `Return chart ${index + 1} to the dashboard`}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (control.mode === "in") control.onReturn();
                    else if (sectionRef.current) control.onPopOut(index, rectOverCell(sectionRef.current));
                  }}
                  className={cn(
                    "pointer-events-auto relative inline-grid size-7 shrink-0 place-items-center rounded-md text-text-faint outline-none transition-colors duration-150 hover:bg-bg-raised hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none [&_svg]:size-3.5",
                    TOUCH_HIT,
                  )}
                >
                  <Icon name={control.mode === "out" ? "popOut" : "popIn"} />
                </button>
              </Tip>
            )}
          </div>
        }
        symbol={symbol}
        // Each cell keeps its own screen layout (toolbox place, pane heights, tools shown) on this device.
        // The practice page's cells keep theirs apart from the dashboard's.
        persistKey={look?.persistKey ?? `${practice ? "sw-practice" : "sw-dash"}:${index}`}
        // A cell is small: the floating drawing tools would cover the ticker, so they start hidden (the pencil shows them).
        defaultToolsVisible={look?.defaultToolsVisible ?? false}
        formingLabel={look?.formingLabel}
        barSpacing={look?.barSpacing}
        indicators={ownIndicators}
        onIndicatorsChange={onIndicatorsChange}
        indicatorColorActions={app.indicatorColorActions}
        serverIndicators={serverIndicators}
        macdStyles={macdStyles}
        serverLevels={serverLevels}
        serverZones={serverZones}
        layers={ownLayers}
        onLayersChange={onLayersChange}
        settings={chartSettings}
        onSettingsChange={app.setChartSettings}
        settingsFromRemote={fromRemote}
        drawingSettings={drawingSettings}
        drawings={drawings}
        onDrawingsChange={drawingsHandle.set}
        tradeQty={tradeQty}
        onTradeQtyChange={app.setTradeQty}
        trading={trading}
        now={clock?.now ?? null}
        onTimeframeChange={(tf) => panel.setTimeframe(index, tf)}
        series={series}
        timeframe={slot.timeframe}
        inspectT={inspectT}
        onInspectChange={setInspectT}
        options={look?.options ?? CELL_CHART}
        // Price and drawing alerts watch the live market: the practice page never shows them (as before).
        alerts={practice ? undefined : chartAlerts}
        drawingAlerts={practice ? undefined : drawingAlerts}
        detection={annotations}
        volumeShelves={zones.bands}
        label={practice ? `Practice chart ${index + 1}: ${symbol} ${slot.timeframe} candles, ${fixture ? "fixture data" : "recorded market data"} on the replay clock` : `Chart ${index + 1}: ${symbol} ${slot.timeframe} candles${fixture ? ", fixture data" : ""}`}
      />
    </section>
  );
}

/**
 * What the selected chart shows while it is out in its own window: the practice page's replay bar
 * and Time & sales read the selected cell, and with that cell gone their clock and price would
 * stop at the moment it left. Same slot subscription as the cell, no indicators, nothing drawn.
 */
export function DetachedData({ index, symbol, timeframe, feed, onData, onDay }: { index: number; symbol: string; timeframe: Timeframe; feed: ChartFeed; onData: (data: CellData) => void; onDay: (day: string | null) => void }) {
  const bin = useApp((s) => s.bin);
  const { series, tape, clock } = useChartFeed(feed, symbol, timeframe, bin, `d${index}`);
  const dayKey = clock ? formatEtDateKey(tradingDayOf(clock.now)) : "";
  useEffect(() => {
    onDay(dayKey || null);
  }, [dayKey, onDay]);
  useLayoutEffect(() => {
    onData({ symbol, series, tape, clock });
  }, [onData, symbol, series, tape, clock]);
  return null;
}
