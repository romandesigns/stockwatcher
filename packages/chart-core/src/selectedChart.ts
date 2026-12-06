import type { Series } from "./store.ts";
import type { Clock, TapeTrade } from "./types.ts";

// What a multi-chart panel's SELECTED chart shows (its ticker, candles, tape and the replay
// clock), for the parts of a page outside the panel: on the practice page the replay bar, the
// header quote and Time & sales follow the selected chart (owner, 2026-12-05). Shared by the web
// and the phone. An external store rather than page state: the tape and the candles change many
// times a second at high replay speed, and only the parts that show them should re-render, never
// the charts around them. The page has no chart subscription of its own: every one of the
// connection's 4 slots belongs to a chart (crates/server/src/ws.rs MAX_CHARTS).

export interface SelectedChartData {
  symbol: string;
  series: Series | undefined;
  tape: TapeTrade[];
  clock: Clock | null;
}

export interface SelectedChart {
  get(): SelectedChartData | null;
  /** The selected chart publishes; listeners run only when something it shows changed. */
  set(data: SelectedChartData): void;
  subscribe(onChange: () => void): () => void;
}

export function createSelectedChart(): SelectedChart {
  let data: SelectedChartData | null = null;
  const subs = new Set<() => void>();
  return {
    get: () => data,
    set(next) {
      if (data && next.symbol === data.symbol && next.series === data.series && next.tape === data.tape && next.clock === data.clock) return;
      data = next;
      for (const f of [...subs]) f();
    },
    subscribe(f) {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
  };
}
