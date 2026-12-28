import { changeReference, type Candle } from "@stockwatcher/chart-core";
import type { PressureCard, RocketRowWire } from "@stockwatcher/shared";

/** What a chart tab says about its stock. */
export interface TickerTabView {
  /** Today's change in percent, by the header's own rule; null until it is known. */
  change: number | null;
  /** The last hour's one-minute closes, oldest first. */
  line: readonly number[];
}

export const NO_TAB_VIEW: TickerTabView = { change: null, line: [] };
/** The last hour: what is going on now, not the shape of the whole day. */
const LINE_MINUTES = 60;

type TabSeries = Omit<NonNullable<Parameters<typeof changeReference>[0]>, "candles"> & { candles: readonly Pick<Candle, "t" | "o" | "c">[] };

export function tickerTabView(series: TabSeries | null | undefined): TickerTabView {
  const last = series?.candles[series.candles.length - 1];
  if (!series || !last) return NO_TAB_VIEW;
  const from = changeReference(series)?.price;
  return {
    change: from ? (last.c / from - 1) * 100 : null,
    line: series.candles.filter((c) => c.t > last.t - LINE_MINUTES * 60_000).map((c) => c.c),
  };
}

/** Nothing a tab draws has changed (a quiet stock's tab does not render again). */
export function sameTabView(a: TickerTabView | undefined, b: TickerTabView): boolean {
  return !!a && tabChange(a.change) === tabChange(b.change) && a.line.length === b.line.length && a.line.every((v, i) => v === b.line[i]);
}

/** "+47.5%", whole percents from 100 up and "+1.2k%" from 1,000, so it always fits a narrow tab. */
export function tabChange(pct: number | null): string {
  if (pct === null) return "";
  if (pct >= 999.5) return `+${(pct / 1000).toFixed(1)}k%`;
  const text = Math.abs(pct) >= 99.95 ? pct.toFixed(0) : pct.toFixed(1);
  return `${Number(text) >= 0 ? "+" : ""}${Number(text) === 0 ? "0.0" : text}%`;
}

/** The one mark a tab may carry, the most urgent first: near or in a halt, else running now. */
export function tabMark(symbol: string, board: readonly PressureCard[], runner: Pick<RocketRowWire, "state"> | undefined): "halt" | "running" | null {
  if (board.some((c) => c.symbol === symbol)) return "halt";
  return runner?.state === "running" ? "running" : null;
}

/** The line as an SVG path in `width` × `height`, kept clear of the edges; "" with fewer than two points. */
export function tabLinePath(line: readonly number[], width: number, height: number): string {
  if (line.length < 2 || width <= 0) return "";
  const lo = Math.min(...line);
  const span = Math.max(...line) - lo;
  const y = (v: number) => (span > 0 ? 1 + (1 - (v - lo) / span) * (height - 2) : height / 2);
  return line.map((v, i) => `${i ? "L" : "M"}${((i / (line.length - 1)) * width).toFixed(1)} ${y(v).toFixed(1)}`).join("");
}
