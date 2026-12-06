import type { SelectedChart, SelectedChartData } from "@stockwatcher/chart-core";
import { useCallback, useSyncExternalStore } from "react";

export { createSelectedChart, type SelectedChart } from "@stockwatcher/chart-core";

/**
 * One value from the practice panel's selected chart (chart-core selectedChart.ts): the replay bar
 * and Time & sales re-render on what they show only. `select` must return a stable value for the
 * same data (a field, a string).
 */
export function useSelectedChart<T>(store: SelectedChart, select: (d: SelectedChartData | null) => T): T {
  return useSyncExternalStore(store.subscribe, useCallback(() => select(store.get()), [store, select]));
}
