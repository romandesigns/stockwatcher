import type { PanelKind } from "@stockwatcher/app-state";
import { TIMEFRAMES, type Timeframe } from "@stockwatcher/chart-core";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { showToast } from "../lib/toastStore.ts";
import { getAppStore } from "../state/store.ts";
import { browserChannel, createDetachStore, detachedKey, PING_MS, type DetachStore } from "./chartWindows.ts";
import { closeChartWindow, fitWindow, focusChartWindow, openChartWindow, type WindowRect } from "./chartWindowOpen.ts";

// One store per panel for the page's lifetime (the dashboard remounts on every visit to it; the
// windows and their liveness must not).
const stores = new Map<PanelKind, DetachStore>();

function storeFor(kind: PanelKind): DetachStore {
  let s = stores.get(kind);
  if (s) return s;
  const storage = (() => {
    try {
      return window.localStorage;
    } catch {
      return null;
    }
  })();
  s = createDetachStore(kind, {
    storage,
    channel: browserChannel(),
    now: () => Date.now(),
    closeWindow: (slot) => closeChartWindow(kind, slot),
    // The window's last ticker and timeframe go back into the cell. Settings sync has normally
    // carried them already (the window wrote the same slot); this covers an offline sync, and
    // records the ticker as this device's pick so the cell shows it as asked (app-state `picked`).
    onReturn: (slot, view) => {
      const app = getAppStore().getState();
      const actions = app.panels[kind];
      const current = (kind === "practice" ? app.practice : app.dashboard).slots[slot];
      if (view.symbol && view.symbol !== current?.symbol) actions.setSymbol(slot, view.symbol);
      if (view.timeframe && view.timeframe !== current?.timeframe && (TIMEFRAMES as readonly string[]).includes(view.timeframe)) actions.setTimeframe(slot, view.timeframe as Timeframe);
    },
  });
  // Another tab of this page changed the list (a second dashboard tab, or the window itself).
  window.addEventListener("storage", (e) => {
    if (e.key === detachedKey(kind)) s!.reload();
  });
  // The desktop shell reports a chart window's close (chart_window.rs): a WebView2 window that
  // closes may never run its pagehide.
  const w = window as Window & { __stockwatcherChartWindowClosed?: (kind: string, slot: number) => void };
  const prev = w.__stockwatcherChartWindowClosed;
  w.__stockwatcherChartWindowClosed = (k, slot) => {
    if (k === kind) stores.get(kind)?.closed(slot);
    else prev?.(k, slot);
  };
  stores.set(kind, s);
  return s;
}

const EMPTY: readonly number[] = [];

export interface ChartWindows {
  /** Slots out in their own windows on this device. */
  detached: readonly number[];
  /** Opens slot `slot` in its own window at `rect` (screen CSS pixels); its cell becomes the placeholder. */
  popOut(slot: number, symbol: string, rect: WindowRect): Promise<void>;
  /** Show window: brings it to the front (or takes the chart back if it is gone). */
  focus(slot: number): Promise<void>;
  bringBack(slot: number): void;
}

/** The panel's chart windows (chartWindows.ts), for ChartGrid. `enabled` false: no store, nothing detached. */
export function useChartWindows(kind: PanelKind, enabled: boolean): ChartWindows {
  const [store] = useState(() => (enabled && typeof window !== "undefined" ? storeFor(kind) : null));
  const detached = useSyncExternalStore(store?.subscribe ?? noopSubscribe, store?.get ?? (() => EMPTY), () => EMPTY);
  // Ask the windows who is still open while any chart is out (and once at once: after a reload).
  const out = detached.length > 0;
  useEffect(() => {
    if (!store || !out) return;
    store.tick();
    const id = setInterval(() => store.tick(), PING_MS);
    return () => clearInterval(id);
  }, [store, out]);

  const popOut = useCallback(
    async (slot: number, symbol: string, rect: WindowRect) => {
      if (!store) return;
      const size = fitWindow(rect, { width: window.screen.availWidth || rect.width, height: window.screen.availHeight || rect.height });
      // A cell showing a fallback candidate pins it to the slot first: the window must open on
      // the chart that was popped out, not on whatever the slot's empty value means there.
      const app = getAppStore().getState();
      const current = (kind === "practice" ? app.practice : app.dashboard).slots[slot];
      if (symbol && current?.symbol !== symbol) app.panels[kind].setSymbol(slot, symbol);
      const r = await openChartWindow({ kind, slot, symbol }, { ...rect, ...size });
      if (r === "blocked") {
        showToast("Pop-ups are blocked for this site. Allow them to open charts in their own window.", { ms: 8000 });
        return;
      }
      if (r === "failed") {
        showToast("Couldn't open the chart's window. Update the app to use this.", { ms: 8000 });
        return;
      }
      store.detach(slot);
    },
    [store, kind],
  );
  const focus = useCallback(
    async (slot: number) => {
      if (!store) return;
      if (!(await focusChartWindow(kind, slot))) store.closed(slot);
    },
    [store, kind],
  );
  const bringBack = useCallback((slot: number) => store?.bringBack(slot), [store]);
  return { detached, popOut, focus, bringBack };
}

const noopSubscribe = () => () => undefined;
