import { Icon } from "@stockwatcher/chart-web";
import { cn, TOUCH_HIT_Y } from "@stockwatcher/chart-web/ui";
import {
  BOTTOM_PANELS,
  DEFAULT_PANEL_ORDER,
  detectionItemCount,
  hodItemCount,
  knownPanels,
  pendingItemCount,
  prewatchItemCount,
  moversCount,
  PANEL_GROUP_LABEL,
  PANEL_LABEL,
  panelsSettled,
  rocketItemCount,
  rossItemCount,
  SIDE_PANELS,
  spansPair,
  visiblePanels,
  type DashboardPanel,
  dropPanel,
  type PanelDrop,
  type PanelOrder,
  type DetectionChannel,
  type FavoritesChannel,
  type HodChannel,
  type PendingChannel,
  type PrewatchChannel,
  type OpportunitiesChannel,
  opportunityItemCount,
  type PressureChannel,
  type MoversChannel,
  type RocketChannel,
  type RossChannel,
  type AiChannel,
} from "@stockwatcher/shared";
import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { AiPicksPanelView as AiPicksPanelViewRaw, aiItemCount } from "./AiPicksPanel.tsx";
import { useAi } from "../feed/useAi.ts";
import { FavoritesPanelView as FavoritesPanelViewRaw } from "../favorites/FavoritesPanel.tsx";
import { useFavoriteList } from "../favorites/useFavoriteList.ts";
import { useDetection } from "../feed/useDetection.ts";
import { useFavorites } from "../feed/useFavorites.ts";
import { useHod } from "../feed/useHod.ts";
import { usePending } from "../feed/usePending.ts";
import { usePrewatch } from "../feed/usePrewatch.ts";
import { useOpportunities } from "../feed/useOpportunities.ts";
import {
  usePressureBoard,
  usePressureStatus,
} from "../feed/usePressureBoard.ts";
import { useMovers } from "../feed/useMovers.ts";
import { useRocket } from "../feed/useRocket.ts";
import { useRossState } from "../feed/useRossState.ts";
import type { PastTrades } from "../feed/usePaperTrades.ts";
import { useHeld } from "../lib/useHeld.ts";
import { TradesPanelView } from "../practice/TradesPanel.tsx";
import { DetectionPanelView as DetectionPanelViewRaw } from "./DetectionPanel.tsx";
import { HaltWatcherView as HaltWatcherViewRaw } from "./HaltWatcher.tsx";
import { HodPanelView as HodPanelViewRaw } from "./HodPanel.tsx";
import { dropSentence, dropWords, PanelMemoryContext, PanelMoveContext, placeOf, useMovingOrder, usePanelDrag, type GroupDrop, type PanelMove } from "./panelMove.ts";
import { PendingPanelView as PendingPanelViewRaw } from "./PendingPanel.tsx";
import { WatchPanelView as WatchPanelViewRaw } from "./WatchPanel.tsx";
import { OpportunitiesPanelView } from "./OpportunitiesPanel.tsx";
import { MoversPanelView as MoversPanelViewRaw } from "./MoversPanel.tsx";
import { RocketPanelView as RocketPanelViewRaw } from "./RocketPanel.tsx";
import { RossPanelView as RossPanelViewRaw } from "./RossPanel.tsx";

// Each panel re-renders only when its own props change (the Practice-page freeze, 2026-11-26):
// this layout re-renders on every channel's frame and, on the practice page, on every chart
// tick, and before this every panel's rows were rebuilt each time. Their props are channel
// states (a new object only when that channel changed) and the page's stable callbacks.
const AiPicksPanelM = memo(AiPicksPanelViewRaw);
const FavoritesPanelView = memo(FavoritesPanelViewRaw);
const DetectionPanelView = memo(DetectionPanelViewRaw);
const HaltWatcherView = memo(HaltWatcherViewRaw);
const HodPanelView = memo(HodPanelViewRaw);
const PendingPanelView = memo(PendingPanelViewRaw);
const WatchPanelView = memo(WatchPanelViewRaw);
const MoversPanelView = memo(MoversPanelViewRaw);
const RocketPanelView = memo(RocketPanelViewRaw);
const RossPanelView = memo(RossPanelViewRaw);

// The panel views, memoized. Their props are store snapshots (useSyncExternalStore: the same
// object until the channel changes) and the page's stable callbacks, so a re-render of the page
// around them (the Practice page renders on every chart clock, tape print and candle frame, and
// passes the chart in as `children`) no longer re-renders every panel and its rows; a panel still
// renders when its own channel changes.
const FavoritesPanelM = memo(FavoritesPanelView);
const DetectionPanelM = memo(DetectionPanelView);
const MoversPanelM = memo(MoversPanelView);
const RossPanelM = memo(RossPanelView);
const PendingPanelM = memo(PendingPanelView);
const WatchPanelM = memo(WatchPanelView);
const OpportunitiesPanelM = memo(OpportunitiesPanelView);
const HodPanelM = memo(HodPanelView);
const RocketPanelM = memo(RocketPanelView);
const HaltWatcherM = memo(HaltWatcherView);
const TradesPanelM = memo(TradesPanelView);

/** How long the layout waits for every channel's first word before deciding anyway. */
export const SETTLE_MS = 1500;
/** How long a panel or group takes to open or close (the transitions below). */
const MOTION_MS = 300;
/** The bottom row's height until the owner drags it: about a third of a laptop screen. */
const BOTTOM_DEFAULT = "clamp(15rem, 32vh, 24rem)";
const BOTTOM_KEY = "stockwatcher.bottomRowHeight";
/** Drag limits: the row keeps a few rows visible, and never takes more than 65% from the charts. */
const BOTTOM_MIN = 160;
const BOTTOM_MAX_SHARE = 0.65;

/**
 * The panels to draw: the live set once every channel has said whether it is on (or after
 * {@link SETTLE_MS}), the last decided set until then. So the layout neither grows a panel per
 * channel as the first snapshots land nor collapses and reopens when a feed switch resets them.
 */
function useSettled<P extends DashboardPanel>(
  live: P[],
  settled: boolean,
  timedOut: boolean,
): P[] {
  // One array per distinct set, so holding it does not re-run the layout on every frame.
  const key = live.join(",");
  const stable = useMemo(() => (key ? (key.split(",") as P[]) : []), [key]);
  return useHeld(stable, settled || timedOut, NONE as P[]);
}
const NONE: DashboardPanel[] = [];
const ALL_PANELS: readonly DashboardPanel[] = [...SIDE_PANELS, ...BOTTOM_PANELS];

function useSettleTimeout(settled: boolean): boolean {
  const [timedOut, setTimedOut] = useState(false);
  useEffect(() => {
    if (settled) return;
    const id = setTimeout(() => setTimedOut(true), SETTLE_MS);
    return () => {
      clearTimeout(id);
      setTimedOut(false);
    };
  }, [settled]);
  return timedOut;
}

/**
 * The group's panels to keep drawn: the shown ones, plus the ones that just left for as long as
 * they take to animate away (`show: false`), in the group's order. One swapped into the other group
 * is not in this order any more: it does not leave, it travels (panelMove.ts).
 */
function usePresence<P extends DashboardPanel>(
  order: readonly P[],
  shown: P[],
): { id: P; show: boolean }[] {
  const [prev, setPrev] = useState(shown);
  const [leaving, setLeaving] = useState<P[]>([]);
  if (prev !== shown) {
    const gone = prev.filter((p) => !shown.includes(p));
    setLeaving((l) => [...l.filter((p) => !shown.includes(p)), ...gone]);
    setPrev(shown);
  }
  useEffect(() => {
    if (leaving.length === 0) return;
    const id = setTimeout(() => setLeaving([]), MOTION_MS);
    return () => clearTimeout(id);
  }, [leaving]);
  return order
    .filter((p) => shown.includes(p) || leaving.includes(p))
    .map((p) => ({ id: p, show: shown.includes(p) }));
}

export interface DashboardPanelsProps {
  ross: RossChannel | undefined;
  rocket: RocketChannel | undefined;
  detection: DetectionChannel | undefined;
  favorites?: FavoritesChannel;
  pressure?: PressureChannel;
  movers?: MoversChannel;
  /** The HOD Momentum scanner (bottom row, beside the Ross Panel). */
  hod?: HodChannel;
  /** AI picks (right column, first): live market only, so the page passes it only there. */
  ai?: AiChannel;
  /** The News pending card (bottom row, first: a halt for news is the most time-sensitive item). */
  pending?: PendingChannel;
  /** The pre-open Watch card (bottom row, after News pending; only 04:00–09:45 ET with a match). */
  prewatch?: PrewatchChannel;
  /** The Opportunities list (right column, first). */
  opportunities?: OpportunitiesChannel;
  /** The past practice trades (bottom row, last): the practice page only. */
  trades?: PastTrades;
  /** The Trades panel's own options, at the end of its header (memoize it: the panel is memoized). */
  tradesOptions?: ReactNode;
  /** The panels the owner switched off on this page (Settings → Panels, app-state `hiddenPanels`). */
  hidden?: readonly string[];
  /** Where the panels sit on this page (app-state `panelOrders`); the default arrangement without it. */
  order?: PanelOrder;
  /** A panel was dropped somewhere else. Without it the panels cannot be moved. */
  onMove?: (id: DashboardPanel, drop: PanelDrop) => void;
  onPick: (symbol: string) => void;
  onEpisodePick: (symbol: string, episodeId: string, runEpoch: string) => void;
  onEpisodeClear?: () => void;
  /** The charts grid (or the live market's empty note): the layout's main area. */
  children: ReactNode;
  /** The right column's starting width and where its dragged width is kept (default: the dashboard's, {@link DASHBOARD_SIDE}). */
  sideColumn?: SideColumn;
}

/** A layout's right column: its content width until dragged (px), and the device key its dragged width is kept under. */
export interface SideColumn {
  defaultWidth: number;
  key: string;
}

/**
 * The dashboard's layout around the charts (owner, 2026-10-30 wireframe; web and desktop, the
 * phone app keeps its own). Laid out by the dashboard panel's own width (`@container/panel`):
 *
 * - **Wide (≥ @4xl/panel):** the charts in the middle; a **right column** (400px by default)
 *   with Favorites, Signals and Top Gainers stacked, all visible at once, sharing its height; and
 *   a **bottom row** under both, full width, with Ross Panel, Runners, Halt watcher and Hot stocks
 *   side by side at equal widths. Every panel scrolls inside its own area. Three kinds of boundary
 *   can be dragged (or moved with the arrow keys; double-click resets), each remembered on this
 *   device, never synced (owner, 2026-10-30): the bottom row's top edge (its height), the right
 *   column's left edge (its width, 280–640px, the charts keeping their 18rem), and the boundaries
 *   between the column's panels and between the bottom row's (their share of its height or width;
 *   a hidden panel's share goes to the others and comes back with it).
 * - **Narrower:** one column: the charts, then the right column's panels, then the bottom row's,
 *   each group two to a row where they fit (one on a phone), the lone last panel of an odd group
 *   spanning the pair so no group ends on a gap.
 *
 * A panel is moved by dragging its header (panelMove.ts), or from the list its grip opens: onto
 * another of its own group the two swap places (owner, 2026-12-26); into the other group it goes in
 * where the line shows and nothing leaves in return (owner, 2026-12-30). A group with nothing in it
 * offers a strip at its edge while a panel is held. The arrangement is synced per page. **A dragged
 * size belongs to the place, not to the panel**: two swapped panels take each other's size and
 * nothing else moves; a panel that joins or leaves a group brings or takes a place with it. A share of the column's height means nothing as a share of
 * the row's width, and the sizes are this device's while the arrangement is every device's, so a
 * swap made on another screen must not have to rewrite them here.
 *
 * A panel with 0 items is hidden (owner, 2026-10-22; panels.ts): off, not yet known and empty all
 * count as 0. So is one the owner switched off for this page (Settings → Panels, 2026-12-26), whose
 * channel stays subscribed like any other's, so switching it on shows it at once. The rest share the space evenly; a group with none closes (the charts take its
 * width or height). Each change animates by real size (flex-grow, grid tracks), and reduced motion
 * makes it instant. Nothing is decided until every channel has said whether it is on (or
 * {@link SETTLE_MS} passed), so the first snapshots do not open the layout a panel at a time. A
 * reconnect hides nothing: the channels keep their last rows, dimmed by each panel.
 *
 * Every channel stays subscribed while the dashboard is open, so a panel can appear the moment it
 * has rows. Top Gainers and Hot stocks come ranked from the server's movers channel; the whole
 * quote board is back to the ticker search alone (subscribed only while it is open).
 */
export function DashboardPanels({
  ross,
  rocket,
  detection,
  favorites,
  pressure,
  movers,
  hod,
  ai,
  pending,
  prewatch,
  opportunities,
  trades,
  tradesOptions,
  hidden,
  order: wantedOrder = DEFAULT_PANEL_ORDER,
  onMove,
  onPick,
  onEpisodePick,
  onEpisodeClear,
  children,
  sideColumn = DASHBOARD_SIDE,
}: DashboardPanelsProps) {
  const rossState = useRossState(ross);
  const rocketState = useRocket(rocket);
  const detected = useDetection(detection);
  const favoritesState = useFavorites(favorites);
  // The owner's list counts from the synced setting, before any row arrives (panels.ts).
  const favoriteList = useFavoriteList();
  const pressureBoard = usePressureBoard(pressure);
  const pressureStatus = usePressureStatus(pressure);
  const moversState = useMovers(movers);
  const hodState = useHod(hod);
  const aiState = useAi(ai);
  const pendingState = usePending(pending);
  const prewatchState = usePrewatch(prewatch);
  const opportunitiesState = useOpportunities(opportunities);
  // No wall-clock tick: the ages are market ages, and useRocket re-renders on each of the
  // server's clock frames (clock.v1, rocket.ts CLOCK_RENDER_STEP_MS), which the panels read.
  const runners = rocket ? rocketState : undefined;

  const counts: Record<DashboardPanel, number> = {
    opportunities: opportunities ? opportunityItemCount(opportunitiesState) : 0,
    ai: ai ? aiItemCount(aiState) : 0,
    favorites: favorites ? favoriteList.length : 0,
    signals: detection ? detectionItemCount(detected) : 0,
    gainers: movers ? moversCount(moversState, "gainers") : 0,
    ross: ross ? rossItemCount(rossState) : 0,
    rocket: rocket ? rocketItemCount(rocketState) : 0,
    halt: pressure ? pressureBoard.length : 0,
    hot: movers ? moversCount(moversState, "hot") : 0,
    hod: hod ? hodItemCount(hodState) : 0,
    pending: pending ? pendingItemCount(pendingState) : 0,
    watch: prewatch ? prewatchItemCount(prewatchState) : 0,
    // With its options the panel shows empty too: they are where the buying power is set, so they
    // cannot leave with the last trade.
    trades: trades?.data?.trades.length || (tradesOptions && trades?.ready ? 1 : 0),
  };
  // The movers and the Halt watcher have no on/off: they have answered once their first frame
  // landed (the movers hold rows; the pressure status records a frame).
  const settled = panelsSettled([
    ross && rossState.enabled,
    rocket && rocketState.enabled,
    detection && detected.enabled,
    pressure &&
      (pressureStatus.connected || pressureStatus.asOf !== null ? true : null),
    movers && (moversState.rows !== null ? true : null),
    // An older server without the scanner never answers: it is off, not pending.
    hod && (!hodState.available ? true : hodState.policy !== null ? true : null),
    ai && (!aiState.available ? true : aiState.panel ? true : null),
    pending && (!pendingState.available ? true : pendingState.snapshot ? true : null),
    prewatch && (!prewatchState.available ? true : prewatchState.snapshot ? true : null),
    opportunities && (!opportunitiesState.available || opportunitiesState.snapshot ? true : null),
    trades && (trades.ready ? true : null),
  ]);
  const timedOut = useSettleTimeout(settled);
  // Which panels show is settled on its own, then laid out in the arrangement: a swap while the
  // channels are still answering moves panels, it never drops one.
  const visible = useSettled(visiblePanels(ALL_PANELS, counts, hidden), settled, timedOut);
  const layoutRef = useRef<HTMLDivElement>(null);
  const { order, focusAfter, along } = useMovingOrder(wantedOrder, layoutRef);
  const sideOrder = useMemo(() => knownPanels(order.side), [order]);
  const bottomOrder = useMemo(() => knownPanels(order.bottom), [order]);
  const side = useMemo(() => sideOrder.filter((p) => visible.includes(p)), [sideOrder, visible]);
  const bottom = useMemo(() => bottomOrder.filter((p) => visible.includes(p)), [bottomOrder, visible]);
  const sideSlots = usePresence(sideOrder, side);
  const bottomSlots = usePresence(bottomOrder, bottom);
  const sideOpen = side.length > 0;
  const bottomOpen = bottom.length > 0;

  const content = (p: DashboardPanel): ReactNode =>
    p === "opportunities" ? (
      <OpportunitiesPanelM state={opportunitiesState} onPick={onPick} />
    ) : p === "ai" ? (
      <AiPicksPanelM state={aiState} onPick={onPick} />
    ) : p === "favorites" ? (
      <FavoritesPanelM
        list={favoriteList}
        state={favoritesState}
        onPick={onPick}
        runners={runners}
      />
    ) : p === "signals" ? (
      <DetectionPanelM
        state={detected}
        onPick={onEpisodePick}
        onClear={onEpisodeClear}
      />
    ) : p === "gainers" ? (
      <MoversPanelM
        kind="gainers"
        state={moversState}
        runners={runners}
        onPick={onPick}
        onSession={movers?.setSession}
      />
    ) : p === "ross" ? (
      <RossPanelM
        state={rossState}
        detection={detection}
        onPick={onPick}
        onEpisodePick={onEpisodePick}
        runners={runners}
      />
    ) : p === "pending" ? (
      <PendingPanelM state={pendingState} onPick={onPick} />
    ) : p === "watch" ? (
      <WatchPanelM state={prewatchState} onPick={onPick} />
    ) : p === "trades" ? (
      <TradesPanelM data={trades?.data ?? null} onPick={onPick} options={tradesOptions} />
    ) : p === "hod" ? (
      <HodPanelM state={hodState} onPick={onPick} />
    ) : p === "rocket" ? (
      <RocketPanelM state={rocketState} onPick={onPick} />
    ) : p === "halt" ? (
      <HaltWatcherM
        board={pressureBoard}
        status={pressureStatus}
        onPick={onPick}
      />
    ) : (
      <MoversPanelM
        kind="hot"
        state={moversState}
        runners={runners}
        onPick={onPick}
      />
    );

  // Moving a panel: the drag, the list behind its header's grip, and what a screen reader hears.
  const [memory] = useState(() => new Map<string, unknown>());
  const [said, setSaid] = useState("");
  const shown = useMemo(() => [...side, ...bottom], [side, bottom]);
  const canMove = onMove !== undefined;
  const follow = useRef<(next: PanelOrder) => void>(() => {});
  useEffect(() => {
    follow.current = (next) => {
      splits.follow(knownPanels(next.side));
      bottomSplits.follow(knownPanels(next.bottom));
    };
  });
  const drop = useCallback(
    (id: DashboardPanel, to: PanelDrop) => {
      const next = dropPanel(order, id, to);
      along(() => follow.current(next));
      setSaid(`${dropSentence(id, to)}: ${placeOf(id, dropPanel({ side, bottom }, id, to) as Record<"side" | "bottom", DashboardPanel[]>)}`);
      onMove?.(id, to);
    },
    [side, bottom, order, along, onMove],
  );
  const onPhase = useCallback(
    (p: DashboardPanel, phase: "lifted" | "cancelled") =>
      setSaid(phase === "lifted" ? `Moving ${PANEL_LABEL[p]}. Drop it on another panel, Escape to cancel` : `${PANEL_LABEL[p]} stays where it was`),
    [],
  );
  const { from: liftedPanel, to: aimed, onPointerDown: onPanelPress, ghostRef, aim, dragging: isDragging } = usePanelDrag(layoutRef, shown, drop, onPhase);
  const moves = useMemo(() => {
    if (!canMove) return null;
    const of = (group: "side" | "bottom", own: readonly DashboardPanel[], others: readonly DashboardPanel[]) =>
      own.map((id): [DashboardPanel, PanelMove] => {
        const last = others.at(-1);
        const other: GroupDrop = { group, ...(last && { anchor: last, after: true }) };
        const fromList = (to: PanelDrop) => {
          aim(null);
          // The panel's node moves, which drops focus: its grip gets it back.
          focusAfter(id);
          drop(id, to);
        };
        return [id, { id, other, targets: own.filter((p) => p !== id), drop: fromList, aim, dragging: isDragging }];
      });
    return new Map([...of("bottom", side, bottom), ...of("side", bottom, side)]);
  }, [canMove, side, bottom, drop, aim, isDragging, focusAfter]);
  const moving = (id: DashboardPanel) => ({
    move: moves?.get(id) ?? null,
    lifted: liftedPanel === id,
    aimed: aimed && ("swap" in aimed ? (aimed.swap === id ? ("swap" as const) : null) : aimed.anchor === id ? (aimed.after ? ("after" as const) : ("before" as const)) : null),
    onPointerDown: onPanelPress,
  });
  // The label under the pointer keeps its words while it fades out.
  const ghost = useHeld(liftedPanel, liftedPanel !== null, null);

  const resize = useBottomResize(layoutRef);
  const sideResize = useSideResize(layoutRef, sideColumn);
  const splits = useSplits(layoutRef, SPLITS_KEY, SIDE_PANELS, sideOrder, "y");
  const bottomSplits = useSplits(layoutRef, BOTTOM_SPLITS_KEY, BOTTOM_PANELS, bottomOrder, "x");
  const sideW = sideResize.width ?? sideColumn.defaultWidth;
  const style = {
    // The column's track is its content plus the 8px gap to the charts; its content keeps that
    // width while the track animates to 0, so the panels are clipped rather than reflowed.
    "--side-w": sideOpen ? `${sideW + SIDE_GAP}px` : "0px",
    "--side-content": `${sideW}px`,
    "--bottom-h": bottomOpen
      ? resize.height === null
        ? BOTTOM_DEFAULT
        : `${resize.height}px`
      : "0px",
  } as CSSProperties;
  // The first visible side panel has no boundary above it to drag.
  const firstSide = sideSlots.find((s) => s.show)?.id;
  const firstBottom = bottomSlots.find((s) => s.show)?.id;

  return (
    <PanelMemoryContext value={memory}>
    <div
      ref={layoutRef}
      data-dashboard-layout
      data-resizing={
        resize.dragging || sideResize.dragging || splits.dragging || bottomSplits.dragging || undefined
      }
      style={style}
      className={cn(
        // Narrow: one column, the charts first. Wide: charts | right column over the bottom row.
        "relative flex flex-1 flex-col",
        "@4xl/panel:grid @4xl/panel:grid-cols-[minmax(0,1fr)_var(--side-w)] @4xl/panel:grid-rows-[minmax(0,1fr)_var(--bottom-h)]",
        // The open/close of each group moves its track; while the owner drags a boundary, nothing lags.
        "transition-[grid-template-columns,grid-template-rows] duration-300 ease-out motion-reduce:transition-none data-resizing:transition-none",
      )}
    >
      {onMove && (
        <p role="status" className="sr-only">
          {said}
        </p>
      )}
      {ghost &&
        createPortal(
          <div
            ref={ghostRef}
            aria-hidden
            data-panel-ghost
            className={cn(
              "pointer-events-none fixed top-0 left-0 z-50 flex items-center gap-2 rounded-lg bg-bg-raised px-3 py-2 text-[13px] font-medium whitespace-nowrap text-foreground shadow-lg transition-opacity duration-150 motion-reduce:transition-none",
              liftedPanel ? "opacity-100 starting:opacity-0" : "opacity-0",
            )}
          >
            <Icon name="grip" className="size-3.5 text-muted-foreground" />
            {PANEL_LABEL[ghost]}
            {aimed && <span className="font-normal text-muted-foreground">{dropWords(aimed)}</span>}
          </div>,
          document.body,
        )}
      {/* Narrow: the charts take most of the screen (18rem a row at least) and the panels follow
          below, so the panel scrolls. Wide: the chart rows shrink to fit (Dashboard's GRID), so
          nothing scrolls but each panel's own list. */}
      <div className="flex min-h-[max(18rem,70svh)] min-w-0 flex-1 flex-col @4xl/panel:col-start-1 @4xl/panel:row-start-1 @4xl/panel:min-h-auto">
        {children}
      </div>

      {onMove && !sideOpen && <EmptyGroup group="side" held={liftedPanel !== null} aimed={!!aimed && "group" in aimed && aimed.group === "side"} />}
      {onMove && !bottomOpen && <EmptyGroup group="bottom" held={liftedPanel !== null} aimed={!!aimed && "group" in aimed && aimed.group === "bottom"} />}

      {sideOpen && (
        // The right column's left edge (the gap to the charts): drag to resize its width (wide
        // only), arrow keys too, double-click resets. Remembered on this device.
        <Separator
          orientation="vertical"
          label="Resize the right column"
          value={Math.round(sideW)}
          min={SIDE_MIN}
          max={SIDE_MAX}
          handlers={sideResize}
          className="@4xl/panel:col-start-2 @4xl/panel:row-start-1 @4xl/panel:w-2 @4xl/panel:justify-self-start @4xl/panel:self-stretch"
        />
      )}

      <PanelGroup group="side" open={sideOpen}>
        {sideSlots.map(({ id, show }, i) => (
          <PanelSlot
            key={id}
            panel={id}
            axis="side"
            show={show || !sideOpen}
            span={spansPair(i, sideSlots.length)}
            grow={splits.weight(id)}
            {...moving(id)}
            handle={
              show &&
              sideOpen &&
              id !== firstSide && (
                <Separator
                  orientation="horizontal"
                  label={`Resize ${PANEL_LABEL[id]} against the panel above`}
                  value={splits.share(sideSlots, id)}
                  min={0}
                  max={100}
                  handlers={splits.handlers(id, sideSlots)}
                  // In the slot's leading 8px gap, over its full width.
                  className="@4xl/panel:absolute @4xl/panel:inset-x-0 @4xl/panel:top-0"
                />
              )
            }
          >
            {content(id)}
          </PanelSlot>
        ))}
      </PanelGroup>

      {bottomOpen && (
        // The bottom row's top edge: drag to resize (wide only). A separator, so the keyboard and
        // assistive tech can reach it; its hit area grows to 44px on touch.
        <Separator
          orientation="horizontal"
          label="Resize the bottom panels"
          value={resize.height === null ? undefined : Math.round(resize.height)}
          min={BOTTOM_MIN}
          handlers={resize}
          className="@4xl/panel:col-[1/-1] @4xl/panel:row-start-2 @4xl/panel:self-start"
        />
      )}

      <PanelGroup group="bottom" open={bottomOpen}>
        {bottomSlots.map(({ id, show }, i) => (
          <PanelSlot
            key={id}
            panel={id}
            axis="bottom"
            show={show || !bottomOpen}
            span={spansPair(i, bottomSlots.length)}
            grow={bottomSplits.weight(id)}
            {...moving(id)}
            handle={
              show &&
              bottomOpen &&
              id !== firstBottom && (
                <Separator
                  orientation="vertical"
                  label={`Resize ${PANEL_LABEL[id]} against the panel on its left`}
                  value={bottomSplits.share(bottomSlots, id)}
                  min={0}
                  max={100}
                  handlers={bottomSplits.handlers(id, bottomSlots)}
                  // In the slot's leading 8px gap, over its full height.
                  className="@4xl/panel:absolute @4xl/panel:inset-y-0 @4xl/panel:left-0"
                />
              )
            }
          >
            {content(id)}
          </PanelSlot>
        ))}
      </PanelGroup>
    </div>
    </PanelMemoryContext>
  );
}

/** What a drag hook hands its separator. */
interface DragHandlers {
  dragging: boolean;
  onPointerDown: (e: PointerEvent<HTMLDivElement>) => void;
  onPointerMove: (e: PointerEvent<HTMLDivElement>) => void;
  onPointerUp: (e: PointerEvent<HTMLDivElement>) => void;
  onKeyDown: (e: KeyboardEvent<HTMLDivElement>) => void;
  reset: () => void;
}

/**
 * A layout boundary the owner can drag (wide layout only; hidden when the panels stack). An
 * invisible 8px hit area in the gap between two regions, never a border or divider: a short pill
 * fills in on hover, focus or drag. Its hit area grows to 44px on touch. `orientation` is the
 * boundary line's (ARIA): `horizontal` resizes heights, `vertical` widths.
 */
function Separator({
  orientation,
  label,
  value,
  min,
  max,
  handlers: h,
  className,
}: {
  orientation: "horizontal" | "vertical";
  label: string;
  value?: number;
  min?: number;
  max?: number;
  handlers: DragHandlers;
  className?: string;
}) {
  const across = orientation === "vertical";
  return (
    <div
      role="separator"
      aria-orientation={orientation}
      aria-label={label}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      onPointerDown={h.onPointerDown}
      onPointerMove={h.onPointerMove}
      onPointerUp={h.onPointerUp}
      onPointerCancel={h.onPointerUp}
      onKeyDown={h.onKeyDown}
      onDoubleClick={h.reset}
      data-dragging={h.dragging || undefined}
      className={cn(
        "group relative z-10 hidden touch-none outline-none @4xl/panel:flex @4xl/panel:items-center @4xl/panel:justify-center",
        across
          ? cn("w-2 cursor-col-resize", TOUCH_HIT_X)
          : cn("h-2 cursor-row-resize", TOUCH_HIT_Y),
        className,
      )}
    >
      <span
        className={cn(
          "rounded-full bg-transparent transition-colors duration-150 group-hover:bg-bg-raised group-focus-visible:bg-ring group-data-dragging:bg-bg-raised motion-reduce:transition-none",
          across ? "h-10 w-1" : "h-1 w-10",
        )}
        aria-hidden
      />
    </div>
  );
}

/** TOUCH_HIT_Y's twin for a vertical boundary: the tap area grows sideways to 44px on touch. */
const TOUCH_HIT_X =
  "pointer-coarse:after:absolute pointer-coarse:after:inset-y-0 pointer-coarse:after:inset-x-[min(0px,calc((100%_-_44px)/2))]";

/**
 * One group of panels: the right column or the bottom row. Wide, it fills its grid track (which
 * animates to 0 when the group closes, the charts growing into it) and keeps its content's size
 * while it moves, so the panels are clipped rather than reflowed. Narrow, it opens and closes by
 * its real height, and lays its panels out two to a row where they fit.
 */
function PanelGroup({
  group,
  open,
  children,
}: {
  group: "side" | "bottom";
  open: boolean;
  children: ReactNode;
}) {
  const side = group === "side";
  return (
    <div
      data-panel-group={group}
      data-open={open ? "open" : "closed"}
      aria-hidden={open ? undefined : true}
      inert={!open}
      className={cn(
        "grid min-h-0 min-w-0 transition-[grid-template-rows,opacity] duration-300 ease-out motion-reduce:transition-none",
        open ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
        "@4xl/panel:grid-rows-[1fr]",
        side
          ? "@4xl/panel:col-start-2 @4xl/panel:row-start-1"
          : "@4xl/panel:col-[1/-1] @4xl/panel:row-start-2",
      )}
    >
      <div
        className={cn(
          "min-h-0 min-w-0 overflow-clip [overflow-clip-margin:4px]",
          // Two panels trading groups cross between them.
          "in-data-swapping:overflow-visible",
          "pt-2",
          side ? "@4xl/panel:pt-0 @4xl/panel:pl-2" : "@4xl/panel:pt-2",
        )}
      >
        <div
          className={cn(
            // Narrow: a grid of up to two columns by the panel's width; one on a phone.
            "grid grid-cols-1 gap-2 @2xl/panel:grid-cols-2",
            // Wide: a flex line whose items share it by their weights; each brings its own leading
            // gap (so a closing panel takes its gap with it), cancelled once here.
            side
              ? "@4xl/panel:-mt-2 @4xl/panel:flex @4xl/panel:h-[calc(100%+0.5rem)] @4xl/panel:w-(--side-content) @4xl/panel:flex-col @4xl/panel:gap-0"
              : "@4xl/panel:-ml-2 @4xl/panel:flex @4xl/panel:h-full @4xl/panel:w-[calc(100%+0.5rem)] @4xl/panel:flex-row @4xl/panel:gap-0",
          )}
        >
          {children}
        </div>
      </div>
    </div>
  );
}

/** Where a panel can be dropped into a group that has none: a strip at the group's edge of the layout, over the charts, while a panel is held (wide only). */
function EmptyGroup({ group, held, aimed }: { group: "side" | "bottom"; held: boolean; aimed: boolean }) {
  return (
    <div
      aria-hidden
      data-empty-group={group}
      className={cn(
        "pointer-events-none absolute z-20 hidden place-items-center overflow-hidden rounded-xl bg-popover text-[13px] font-medium transition-opacity duration-150 motion-reduce:transition-none @4xl/panel:grid",
        group === "side" ? "top-0 right-0 bottom-(--bottom-h) w-28" : "inset-x-0 bottom-0 h-28",
        aimed ? "text-foreground" : "text-muted-foreground",
        held ? "opacity-100" : "opacity-0",
      )}
    >
      {aimed && <span className="absolute inset-0 bg-primary/20" />}
      {PANEL_GROUP_LABEL[group]}
    </div>
  );
}

/** Flex only hands out all the free space when the grows sum to 1 or more, and one shrunken panel left alone in its group is below that. */
const GROW_UNIT = 100;

/**
 * One panel in its group. It enters from nothing and leaves to nothing by its real size: wide by
 * flex-grow (its neighbours sliding to share the space), narrow by its height. While leaving it
 * keeps drawing its last rows. Narrow, a panel is capped in height and scrolls inside.
 *
 * `grow` is its share of its group (the owner's dragged splits): a hidden panel grows to 0
 * and the others share its space by their own weights, and its weight applies again when it
 * returns. Flex-grow means nothing in the narrow grid, so it only acts wide. `handle` is the
 * draggable boundary before it (in its leading gap: above it in the column, on its left in the
 * bottom row), drawn only while it is shown.
 */
function PanelSlot({
  panel,
  axis,
  show,
  span,
  grow,
  handle,
  move,
  lifted,
  aimed,
  onPointerDown,
  children,
}: {
  panel: DashboardPanel;
  axis: "side" | "bottom";
  show: boolean;
  span: boolean;
  grow?: number;
  handle?: ReactNode;
  /** What its header needs to offer moving it (null: nothing to swap with, or not offered here). */
  move: PanelMove | null;
  /** It is the panel being dragged. */
  lifted: boolean;
  /** A drop now would swap with it, or go in beside it. */
  aimed: "swap" | "before" | "after" | null;
  onPointerDown: (id: DashboardPanel, e: PointerEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  const shown = useHeld<ReactNode>(children, show, null);
  return (
    <div
      data-slot-panel={panel}
      data-show={show ? "open" : "closed"}
      aria-hidden={show ? undefined : true}
      inert={!show}
      onPointerDown={move ? (e) => onPointerDown(panel, e) : undefined}
      style={grow !== undefined ? { flexGrow: show ? grow * GROW_UNIT : 0 } : undefined}
      className={cn(
        "group/slot relative grid min-h-0 min-w-0 transition-[grid-template-rows,flex-grow,opacity,padding] duration-300 ease-out motion-reduce:transition-none",
        show ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
        "starting:grid-rows-[0fr] starting:opacity-0",
        span && "@2xl/panel:col-span-2",
        "@4xl/panel:basis-0 @4xl/panel:grid-rows-[1fr] @4xl/panel:starting:grow-0",
        show ? "@4xl/panel:grow" : "@4xl/panel:grow-0",
        axis === "side"
          ? show
            ? "@4xl/panel:pt-2"
            : "@4xl/panel:pt-0"
          : show
            ? "@4xl/panel:pl-2"
            : "@4xl/panel:pl-0",
        axis === "side"
          ? "@4xl/panel:starting:pt-0"
          : "@4xl/panel:starting:pl-0",
        // While the owner drags a split the panels follow the pointer without easing.
        "in-data-resizing:transition-none",
        // A swap moves what is in the slots, never the slots (panelMove.ts useMovingOrder).
        "in-data-swapping:transition-none",
        move && "[&_[data-panel-header]]:cursor-grab [&_[data-panel-header]]:select-none",
        lifted && "cursor-grabbing [&_[data-panel-header]]:cursor-grabbing",
      )}
    >
      {handle}
      <div data-panel-body className="relative flex max-h-[26rem] min-h-0 min-w-0 flex-col overflow-clip [overflow-clip-margin:4px] *:min-h-0 *:flex-1 @4xl/panel:max-h-none">
        <PanelMoveContext value={move}>
          <div className={cn("flex min-w-0 flex-col transition-opacity duration-150 *:min-h-0 *:flex-1 motion-reduce:transition-none", lifted && "opacity-40")}>{shown}</div>
        </PanelMoveContext>
        {/* The panel a drop would swap with: the drag's one spend of accent. */}
        <span aria-hidden data-aimed={aimed === "swap" || undefined} className="pointer-events-none absolute inset-0 rounded-xl bg-primary/20 opacity-0 transition-opacity duration-150 data-aimed:opacity-100 motion-reduce:transition-none" />
      </div>
      {(aimed === "before" || aimed === "after") && (
        // Where the panel would go in: a line in the gap (stacked two to a row, at the panel's side).
        <span
          aria-hidden
          data-insert={aimed}
          className={cn(
            "pointer-events-none absolute z-20 rounded-full bg-primary transition-opacity duration-150 starting:opacity-0 motion-reduce:transition-none",
            span ? "inset-x-0 h-1" : "inset-x-0 h-1 @2xl/panel:inset-x-auto @2xl/panel:inset-y-0 @2xl/panel:h-auto @2xl/panel:w-1",
            aimed === "before" ? (span ? "-top-1.5" : "-top-1.5 @2xl/panel:top-0 @2xl/panel:-left-1.5") : span ? "-bottom-1.5" : "-bottom-1.5 @2xl/panel:bottom-0 @2xl/panel:-right-1.5",
            // Wide, each panel brings its own leading gap; the last one's end is the group's edge.
            axis === "side"
              ? cn("@4xl/panel:inset-x-0 @4xl/panel:h-1 @4xl/panel:w-auto", aimed === "before" ? "@4xl/panel:top-0.5 @4xl/panel:bottom-auto @4xl/panel:left-0" : "@4xl/panel:top-auto @4xl/panel:bottom-0")
              : cn("@4xl/panel:top-2 @4xl/panel:bottom-0 @4xl/panel:h-auto @4xl/panel:w-1", aimed === "before" ? "@4xl/panel:right-auto @4xl/panel:left-0.5" : "@4xl/panel:right-0 @4xl/panel:left-auto"),
          )}
        />
      )}
    </div>
  );
}

// ---- Remembered sizes (per device: screen layout is never synced across devices) -------------

/** The right column's content width until the owner drags it (the old side tabs' 400px). */
const SIDE_DEFAULT = 400;
/** The gap between the charts and the column (its track holds both). */
const SIDE_GAP = 8;
/** Drag limits: a panel row stays readable at 280px; past 640px the charts lose too much. */
const SIDE_MIN = 280;
const SIDE_MAX = 640;
/** The charts keep at least their 18rem minimum beside the column. */
const CHARTS_MIN = 288;
const SIDE_KEY = "stockwatcher.sideColumnWidth";
/** The live dashboard's right column. */
export const DASHBOARD_SIDE: SideColumn = { defaultWidth: SIDE_DEFAULT, key: SIDE_KEY };
/** The right column's panels' weights (`{favorites: 1.4, …}`); absent = equal. */
const SPLITS_KEY = "stockwatcher.sideColumnSplits";
/** The bottom row's panels' weights, the same way. */
const BOTTOM_SPLITS_KEY = "stockwatcher.bottomRowSplits";
/** A panel keeps at least this much of its group's axis (its title and a couple of rows) when dragged. */
const SPLIT_MIN = 96;

/** A remembered number (px), or null when absent, unreadable or under `min`. */
function readNumber(key: string, min: number): number | null {
  try {
    const raw = window.localStorage.getItem(key);
    const v = raw === null ? Number.NaN : Number(raw);
    return Number.isFinite(v) && v >= min ? v : null;
  } catch {
    return null;
  }
}

function writeNumber(key: string, v: number | null): void {
  try {
    if (v === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, String(Math.round(v)));
  } catch {
    // A private window: the size lasts this session.
  }
}

/**
 * One draggable length along an axis, shared by the bottom row's height and the right column's
 * width: it follows the pointer (one layout per frame, transitions off while dragging), clamped by
 * `clamp`, and is remembered under `key` on this device. Arrow keys move it 16px; double-click goes
 * back to the default (null). `grow` turns a pointer delta into growth (dragging up makes the
 * bottom row taller; dragging left makes the column wider).
 */
function useLength(
  key: string,
  min: number,
  clamp: (v: number) => number,
  current: () => number,
  grow: (
    start: { x: number; y: number },
    e: { clientX: number; clientY: number },
  ) => number,
  keys: { more: string; less: string },
) {
  const [length, setLength] = useState<number | null>(() =>
    typeof window === "undefined" ? null : readNumber(key, min),
  );
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{
    x: number;
    y: number;
    start: number;
    frame: number;
    next: number;
  } | null>(null);
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const start = current();
    drag.current = { x: e.clientX, y: e.clientY, start, frame: 0, next: start };
    setDragging(true);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    d.next = clamp(d.start + grow(d, e));
    if (d.frame) return;
    d.frame = requestAnimationFrame(() => {
      d.frame = 0;
      setLength(d.next);
    });
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    if (d.frame) cancelAnimationFrame(d.frame);
    drag.current = null;
    e.currentTarget.releasePointerCapture?.(e.pointerId);
    setLength(d.next);
    writeNumber(key, d.next);
    setDragging(false);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== keys.more && e.key !== keys.less) return;
    e.preventDefault();
    const next = clamp(
      (length ?? current()) + (e.key === keys.more ? 16 : -16),
    );
    setLength(next);
    writeNumber(key, next);
  };
  const reset = () => {
    setLength(null);
    writeNumber(key, null);
  };
  return {
    length,
    dragging,
    onPointerDown,
    onPointerMove,
    onPointerUp,
    onKeyDown,
    reset,
  };
}

/** The bottom row's dragged height (px; null = the default clamp), kept on this device. */
function useBottomResize(layoutRef: RefObject<HTMLDivElement | null>) {
  const clamp = useCallback(
    (h: number) => {
      const total = layoutRef.current?.getBoundingClientRect().height ?? 0;
      const max = Math.max(BOTTOM_MIN, total * BOTTOM_MAX_SHARE);
      return Math.round(Math.min(max, Math.max(BOTTOM_MIN, h)));
    },
    [layoutRef],
  );
  const current = () =>
    layoutRef.current
      ?.querySelector<HTMLElement>('[data-panel-group="bottom"]')
      ?.getBoundingClientRect().height ?? BOTTOM_MIN;
  const l = useLength(
    BOTTOM_KEY,
    BOTTOM_MIN,
    clamp,
    current,
    (s, e) => s.y - e.clientY,
    { more: "ArrowUp", less: "ArrowDown" },
  );
  return { ...l, height: l.length };
}

/** The right column's dragged content width (px; null = the layout's default), kept on this device. */
function useSideResize(layoutRef: RefObject<HTMLDivElement | null>, side: SideColumn) {
  const clamp = useCallback(
    (w: number) => {
      const total = layoutRef.current?.getBoundingClientRect().width ?? 0;
      const max =
        total > 0
          ? Math.max(
              SIDE_MIN,
              Math.min(SIDE_MAX, total - CHARTS_MIN - SIDE_GAP),
            )
          : SIDE_MAX;
      return Math.round(Math.min(max, Math.max(SIDE_MIN, w)));
    },
    [layoutRef],
  );
  const current = () => {
    const el = layoutRef.current?.querySelector<HTMLElement>(
      '[data-panel-group="side"]',
    );
    return el ? el.getBoundingClientRect().width - SIDE_GAP : side.defaultWidth;
  };
  const l = useLength(
    side.key,
    SIDE_MIN,
    clamp,
    current,
    (s, e) => s.x - e.clientX,
    { more: "ArrowLeft", less: "ArrowRight" },
  );
  // A remembered width from a wider screen is clamped to this one's room when drawn.
  const width = l.length === null ? null : Math.min(l.length, SIDE_MAX);
  return { ...l, width };
}

/** Weights by place: a place is named after the panel that sits there by default. */
type Weights = Partial<Record<string, number>>;

function readWeights(key: string, places: readonly string[]): Weights {
  try {
    const raw = JSON.parse(
      window.localStorage.getItem(key) ?? "{}",
    ) as Record<string, unknown>;
    const out: Weights = {};
    for (const p of [...places, ...Object.keys(raw).filter((k) => /^place\d{1,2}$/.test(k))]) {
      const v = raw[p];
      if (typeof v === "number" && Number.isFinite(v) && v > 0.05 && v < 20)
        out[p] = v;
    }
    return out;
  } catch {
    return {};
  }
}

function writeWeights(key: string, w: Weights): void {
  try {
    if (Object.keys(w).length === 0) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, JSON.stringify(w));
  } catch {
    // A private window: the splits last this session.
  }
}

/**
 * The splits between the panels of one group: the right column's stacked panels (`axis: "y"`,
 * heights) or the bottom row's side-by-side ones (`axis: "x"`, widths; owner, 2026-10-31: "allow
 * resizing between the panels sharing the same parent container"). Each place in the group has a
 * weight (its flex-grow; 1 by default) that whichever panel sits there takes, so a swap changes no
 * weight; a place keeps the name of its default panel, so sizes stored before panels could move
 * still apply: dragging the boundary before a panel moves space between it and the
 * visible panel before it, keeping their combined weight, so the others never move. Hidden panels
 * keep their weights, so the stored proportions return with them. Arrow keys move 16px;
 * double-click makes every panel equal again. Kept on this device under `key`.
 */
function useSplits<P extends string>(
  layoutRef: RefObject<HTMLDivElement | null>,
  key: string,
  places: readonly string[],
  order: readonly P[],
  axis: "x" | "y",
) {
  const [weights, setWeights] = useState<Weights>(() =>
    typeof window === "undefined" ? {} : readWeights(key, places),
  );
  // A group can hold more panels than it does by default: the extra places have a name of their own.
  const nameAt = (i: number) => places[i] ?? `place${i}`;
  const placeName = (p: P) => nameAt(order.indexOf(p));
  /**
   * A panel moved here joins or leaves the group and brings or takes a place with it: the others keep
   * their sizes, and a new one starts at their average. (A swap changes no place.) Told by the move
   * itself, not by watching the order: a saved arrangement arriving after the page opens already
   * matches the saved sizes.
   */
  const follow = (next: readonly P[]) => {
    if (next.length === order.length || Object.keys(weights).length === 0) return;
    const kept = next.filter((p) => order.includes(p));
    const mean = kept.length ? kept.reduce((sum, p) => sum + weight(p), 0) / kept.length : 1;
    const w = Object.fromEntries(next.map((p, i) => [nameAt(i), order.includes(p) ? weight(p) : mean]));
    setWeights(w);
    writeWeights(key, w);
  };
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{
    at: number;
    before: P;
    after: P;
    sA: number;
    sB: number;
    sum: number;
    frame: number;
    next: Weights;
  } | null>(null);
  const pos = (e: { clientX: number; clientY: number }) =>
    axis === "x" ? e.clientX : e.clientY;
  const [more, less] =
    axis === "x" ? ["ArrowRight", "ArrowLeft"] : ["ArrowDown", "ArrowUp"];
  const weight = (p: P) => weights[placeName(p)] ?? 1;
  const slotContent = (p: P) => {
    // The panel itself, not its slot: the slot's leading gap is not the panel's size.
    const r = layoutRef.current
      ?.querySelector<HTMLElement>(`[data-slot-panel="${p}"] > [data-panel-body]`)
      ?.getBoundingClientRect();
    return (axis === "x" ? r?.width : r?.height) ?? 0;
  };
  const beforeOf = (p: P, slots: readonly { id: P; show: boolean }[]) => {
    const shown = slots.filter((s) => s.show).map((s) => s.id);
    const i = shown.indexOf(p);
    return i > 0 ? shown[i - 1]! : null;
  };
  /** The weights after moving `d` px from `after` to `before` (positive: `after` shrinks). */
  const moved = (
    before: P,
    after: P,
    sA: number,
    sB: number,
    sum: number,
    d: number,
    base: Weights,
  ): Weights => {
    const total = sA + sB;
    if (total <= 0) return base;
    const min = Math.min(SPLIT_MIN, total / 2);
    const a = Math.min(total - min, Math.max(min, sA + d));
    return {
      ...base,
      [placeName(before)]: (sum * a) / total,
      [placeName(after)]: (sum * (total - a)) / total,
    };
  };
  const handlers = (
    p: P,
    slots: readonly { id: P; show: boolean }[],
  ): DragHandlers => ({
    dragging,
    onPointerDown(e) {
      const before = beforeOf(p, slots);
      if (e.button !== 0 || !before) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      drag.current = {
        at: pos(e),
        before,
        after: p,
        sA: slotContent(before),
        sB: slotContent(p),
        sum: weight(before) + weight(p),
        frame: 0,
        next: weights,
      };
      setDragging(true);
    },
    onPointerMove(e) {
      const d = drag.current;
      if (!d) return;
      d.next = moved(d.before, d.after, d.sA, d.sB, d.sum, pos(e) - d.at, weights);
      if (d.frame) return;
      d.frame = requestAnimationFrame(() => {
        d.frame = 0;
        setWeights(d.next);
      });
    },
    onPointerUp(e) {
      const d = drag.current;
      if (!d) return;
      if (d.frame) cancelAnimationFrame(d.frame);
      drag.current = null;
      e.currentTarget.releasePointerCapture?.(e.pointerId);
      setWeights(d.next);
      writeWeights(key, d.next);
      setDragging(false);
    },
    onKeyDown(e) {
      const before = beforeOf(p, slots);
      if (!before || (e.key !== more && e.key !== less)) return;
      e.preventDefault();
      const next = moved(
        before,
        p,
        slotContent(before),
        slotContent(p),
        weight(before) + weight(p),
        e.key === more ? 16 : -16,
        weights,
      );
      setWeights(next);
      writeWeights(key, next);
    },
    reset() {
      setWeights({});
      writeWeights(key, {});
    },
  });
  /** The panel before's share of the pair, percent (the separator's value). */
  const share = (slots: readonly { id: P; show: boolean }[], p: P) => {
    const before = beforeOf(p, slots);
    if (!before) return 50;
    return Math.round((100 * weight(before)) / (weight(before) + weight(p)));
  };
  return { weight, handlers, share, dragging, follow };
}
