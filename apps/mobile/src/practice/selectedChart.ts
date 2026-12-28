import type { SelectedChart, SelectedChartData } from "@stockwatcher/chart-core";
import { useCallback, useSyncExternalStore } from "react";

/**
 * One value from the practice panel's selected chart (chart-core selectedChart.ts, the web's
 * practice/selectedChart.ts): the header quote, the replay player and the tape sheet re-render on
 * what they show only, never the charts. `select` must return a stable value for the same data.
 */
export function useSelectedChart<T>(store: SelectedChart, select: (d: SelectedChartData | null) => T): T {
  return useSyncExternalStore(store.subscribe, useCallback(() => select(store.get()), [store, select]));
}
