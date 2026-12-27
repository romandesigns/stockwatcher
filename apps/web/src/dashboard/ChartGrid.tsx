import type { PanelKind } from "@stockwatcher/app-state";
import type { ChartTrading } from "@stockwatcher/chart-web";
import { cn } from "@stockwatcher/chart-web/ui";
import { useCallback, useEffect, useState } from "react";
import type { ChartFeed } from "../feed/types.ts";
import { getAppStore } from "../state/store.ts";
import { ChartCell, DetachedData, type CellData, type CellLook } from "./ChartCell.tsx";
import type { WindowRect } from "./chartWindowOpen.ts";
import { DetachedCell } from "./DetachedCell.tsx";
import { useChartWindows } from "./useChartWindows.ts";
import { usePanel } from "./usePanel.ts";

/**
 * The panel's grid by chart count, laid out by the PANEL's own width (container queries, so the
 * nav rail and the window both count): below 48rem every count stacks, one chart
 * per row; from 48rem two columns (three charts: two over one wide); from 72rem three charts sit
 * side by side. Rows share the height. Where the side panels stack below, a row never shrinks
 * below 18rem and the panel scrolls on to them; in the wide layout rows shrink to 8rem instead,
 * so the page fits the window and never scrolls as a whole.
 */
const GRID: Readonly<Record<number, string>> = {
  1: "",
  2: "@3xl/panel:grid-cols-2",
  3: "@3xl/panel:grid-cols-2 @6xl/panel:grid-cols-3",
  4: "@3xl/panel:grid-cols-2",
};
/** The third of three charts spans the row in two columns, and is one of three in three. */
const SPAN_THIRD = "@3xl/panel:col-span-2 @6xl/panel:col-span-1";

export interface ChartGridProps {
  /** The live dashboard's panel or the practice page's (app-state PanelKind). */
  kind: PanelKind;
  /** What each shown chart displays (its slot's ticker or the page's fallback), one per chart. */
  shown: readonly string[];
  feed: ChartFeed;
  trading: ChartTrading | null;
  fixture: boolean;
  /** Opens the ticker search (a chart's ticker was tapped: that chart is selected first). */
  onSearch: () => void;
  onDay: (day: string | null) => void;
  /** A picked Signals (or Ross) row's episode, drawn on the chart it was picked for. */
  detectionSelection?: { index: number; symbol: string; episodeId: string; runEpoch: string } | null;
  /** Practice: the cells' look, by whether the panel shows one chart or several. */
  look?: (multi: boolean) => CellLook | undefined;
  /** Practice: what the selected chart shows, for the replay bar and the tape. */
  onSelectedData?: (data: CellData) => void;
  /**
   * Charts can move to their own windows (owner, 2026-12-21; the practice page too since 2026-12-27): each header gets
   * the pop-out control and its drag-out, and a chart that is out leaves a placeholder in its cell.
   */
  detachable?: boolean;
  className?: string;
}

/**
 * The multi-chart panel (owner, 2026-10-18; on the practice page too since 2026-12-05): 1–4 charts
 * in their own containers on the page's one socket (`d0`…`d3`, up to 4 per connection). Press a
 * chart to select it (Shift+press adds or removes it with several), then pick a ticker anywhere to
 * load it there. The selected chart is ringed with the accent (an inset shadow, never a border)
 * while the panel has focus.
 */
export function ChartGrid({ kind, shown, feed, trading, fixture, onSearch, onDay, detectionSelection, look, onSelectedData, detachable = false, className }: ChartGridProps) {
  const { panel, selected, selection, actions } = usePanel(kind);
  const windows = useChartWindows(kind, detachable);
  // A plain function: ChartCell is not memoized, so a stable identity would buy nothing.
  const popOutCell = (i: number, rect: WindowRect) => void windows.popOut(i, shown[i] ?? "", rect);
  // Whether a chart has focus (its ring shows): see the click-away effect below.
  const [focused, setFocused] = useState(false);
  const multi = panel.count > 1;

  const pickFor = useCallback(
    (index: number) => {
      actions.select(index);
      setFocused(true);
      onSearch();
    },
    [actions, onSearch],
  );
  // The ring shows only while a chart has focus (owner, 2026-10-18: clicking away drops the
  // border). The selection itself stays, so a ticker picked later still loads where it did. A
  // press in a popup (the search panel, a menu) is not "away": it is how a ticker gets picked.
  // A plain press selects that chart alone; Shift+press adds it to the selection or takes it out
  // (owner, 2026-11-15), so one ticker pick then loads into every selected chart. Focus arriving
  // by keyboard (Tab) selects a chart only when it is not already selected, so tabbing through a
  // multi-selection keeps it.
  const select = useCallback(
    (index: number, extend: boolean) => {
      if (extend) actions.toggle(index);
      else actions.select(index);
      setFocused(true);
    },
    [actions],
  );
  const focusSelect = useCallback(
    (index: number) => {
      const s = getAppStore().getState();
      if (!(kind === "practice" ? s.practiceSelection : s.dashboardSelection).includes(index)) actions.select(index);
      setFocused(true);
    },
    [actions, kind],
  );
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      const t = e.target as Element | null;
      if (t?.closest?.('[data-chart-cell], [role="dialog"], [role="menu"], [role="listbox"]')) return;
      setFocused(false);
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, []);

  const cellLook = look?.(multi);
  return (
    // A chart row keeps 18rem where the panels stack (the page scrolls on to them), but beside
    // the right column and over the bottom row it shrinks to fit the window: a short window
    // must not make the whole page scroll (owner, 2026-10-31).
    <div role="group" aria-label="Charts" className={cn("grid min-w-0 flex-1 auto-rows-[minmax(18rem,1fr)] gap-2 @4xl/panel:auto-rows-[minmax(8rem,1fr)]", GRID[panel.count], className)}>
      {shown.map((symbol, i) => (
        <div key={i} className={cn("flex min-h-0 min-w-0 flex-col", panel.count === 3 && i === 2 && SPAN_THIRD)}>
          {windows.detached.includes(i) ? (
            // Out in its own window: the cell keeps its place (no reflow, no orphan) and waits.
            <>
              <DetachedCell index={i} symbol={symbol} onShow={() => void windows.focus(i)} onBringBack={() => windows.bringBack(i)} />
              {onSelectedData && i === selected && <DetachedData index={i} timeframe={panel.slots[i]!.timeframe} symbol={symbol} feed={feed} onData={onSelectedData} onDay={onDay} />}
            </>
          ) : (
          <ChartCell
            kind={kind}
            index={i}
            slot={panel.slots[i]!}
            symbol={symbol}
            feed={feed}
            trading={trading}
            selected={panel.linked || selection.includes(i)}
            showSelection={multi && focused}
            multi={multi}
            fixture={fixture}
            onSelect={select}
            onFocusSelect={focusSelect}
            onPickTicker={pickFor}
            onDay={onDay}
            detectionSelection={detectionSelection?.index === i && detectionSelection.symbol === symbol ? detectionSelection : undefined}
            look={cellLook}
            onData={onSelectedData}
            publish={!!onSelectedData && i === selected}
            windowControl={detachable ? { mode: "out", onPopOut: popOutCell } : undefined}
          />
          )}
        </div>
      ))}
    </div>
  );
}
