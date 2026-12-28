import type { DisplayList, Primitive, Rect } from "@stockwatcher/chart-core";

/** The size of the MACD and RSI panes' own readout on a phone, against the web's. */
export const PANE_LEGEND_SCALE = 0.65;
/** The readout is one line at the pane's top left; nothing else of the "axes" layer is up there. */
const LEGEND_ROW = 18;

/**
 * The indicator panes' name and values, smaller (owner, 2026-12-28): at the web's size MACD's line of
 * four numbers covered most of a phone's pane, over the very bars it describes. Every mark of it is
 * scaled towards the pane's top-left corner, so its swatches and gaps shrink with the text; the axis
 * and the readout over the candles keep their size.
 *
 * Done here and not as a chart-core option because it is the phone's alone.
 */
export function smallerPaneLegends(list: DisplayList, panes: readonly Rect[], scale = PANE_LEGEND_SCALE): DisplayList {
  if (panes.length === 0) return list;
  return list.map((p): Primitive => {
    if (p.layer !== "axes" || (p.kind !== "text" && p.kind !== "rect")) return p;
    const pane = panes.find((r) => p.x >= r.x && p.x < r.x + r.w && p.y >= r.y - 1 && p.y < r.y + LEGEND_ROW);
    if (!pane) return p;
    const at = { x: pane.x + (p.x - pane.x) * scale, y: pane.y + (p.y - pane.y) * scale };
    return p.kind === "text" ? { ...p, ...at, fontSize: p.fontSize * scale } : { ...p, ...at, w: p.w * scale, h: p.h * scale };
  });
}
