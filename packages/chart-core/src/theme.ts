import type { ChartTheme } from "./displayList.ts";

/**
 * The default theme: the approved design C values (dark-first, 60/30/10: the
 * accent only marks the POC, the value area, the inspection line, the replay
 * head and a selected drawing). It lives in chart-core so every renderer
 * (web canvas, native Skia) starts from the same values; apps override
 * tokens (chart-web reads `--chart-*` CSS variables, see its theme.ts).
 */
export const DEFAULT_CHART_THEME: ChartTheme = {
  grid: "#1c222a",
  axisText: "#66707c",
  text: "#e4e8ed",
  textDim: "#98a2ae",
  up: "#3fb97a",
  down: "#f0645c",
  upVolume: "rgba(63, 185, 122, 0.45)",
  downVolume: "rgba(240, 100, 92, 0.45)",
  gapHatch: "rgba(152, 162, 174, 0.22)",
  crosshair: "rgba(139, 156, 255, 0.5)",
  crosshairLabelBg: "#262d36",
  crosshairLabelText: "#e4e8ed",
  onTag: "#0f1216",
  profileBar: "rgba(152, 162, 174, 0.22)",
  profileValueArea: "rgba(139, 156, 255, 0.42)",
  profilePoc: "#8b9cff",
  oscZone: "rgba(139, 156, 255, 0.07)",
  oscMid: "rgba(152, 162, 174, 0.2)",
  histUp: "rgba(63, 185, 122, 0.75)",
  histUpFade: "rgba(63, 185, 122, 0.3)",
  histDown: "rgba(240, 100, 92, 0.75)",
  histDownFade: "rgba(240, 100, 92, 0.3)",
  histUpSoft: "rgba(63, 185, 122, 0.38)",
  histDownSoft: "rgba(240, 100, 92, 0.38)",
  signalArea: "rgba(240, 100, 92, 0.85)",
  // The warning status hue (as LULD): a stretched MACD-V is a caution, not a signal.
  oscLevel: "rgba(224, 166, 58, 0.7)",
  oscLevelText: "#e0a63a",
  paneLegendBg: "rgba(15, 18, 22, 0.72)",
  profileOverlayBar: "rgba(152, 162, 174, 0.2)",
  profileOverlayPoc: "rgba(139, 156, 255, 0.55)",
  // dataviz validator, dark surface #0f1216, --pairs all: worst CVD ΔE 13.2,
  // normal-vision ΔE 19.3, all inside the lightness band, all ≥ 3:1.
  series1: "#3987e5",
  series2: "#c98500",
  series3: "#d55181",
  guide: "rgba(152, 162, 174, 0.28)",
  drawing: "#b8c0ca",
  drawingSelected: "#8b9cff",
  drawingFill: "rgba(139, 156, 255, 0.12)",
  handleFill: "#0f1216",
  orderBuy: "#3fb97a",
  orderSell: "#f0645c",
  onOrder: "#0f1216",
  position: "#98a2ae",
  alert: "#8b9cff",
  alertMuted: "rgba(139, 156, 255, 0.5)",
  onAlert: "#0f1216",
  alertLabelBg: "#20263a",
  alertLabelText: "#c4ccff",
  // The notification the person clicked, picked out among the accent-filled markers: the web
  // palette's --flame, the one warm hue, so it cannot be mistaken for another alert.
  markerSelected: "#ff8a3d",
  // Halts and LULD are trading restrictions: the warning (amber) status colour, always with a word.
  halt: "rgba(224, 166, 58, 0.10)",
  haltText: "#e0a63a",
  luld: "rgba(224, 166, 58, 0.6)",
  luldText: "#e0a63a",
  level: "rgba(152, 162, 174, 0.45)",
  levelStrong: "rgba(228, 232, 237, 0.55)",
  // Premarket is the premarket session's blue; none of them is a candle colour or LULD's amber.
  levelPre: "#6cc0e5",
  levelOpen: "#5fd0bd",
  levelPrev: "#e08fc4",
  // --text-dim at 8 %: on --bg (#0f1216) a lift of about 9 RGB steps, the same order as the
  // overnight shading, so it reads as a region and never as a candle-coloured block.
  openingRange: "rgba(152, 162, 174, 0.08)",
  // The same structural tone, a touch fainter: a shelf is context under the candles, and two of
  // them (or one over the opening range) must still read as background.
  volumeShelf: "rgba(152, 162, 174, 0.07)",
  // About twice a shelf: a wall is the strongest structure the chart draws under the candles,
  // still a wash of the dim text tone and never a colour of its own.
  volumeWall: "rgba(152, 162, 174, 0.13)",
  // Barely there: enough to see where the session changes, never enough to compete with candles.
  // Halved again (owner, 2026-12-25: "reduce their opacity"): was 0.045 / 0.07.
  // One colour per session since 2026-12-27 (owner: the replay timeline's colours on the charts,
  // "dim them a whole bunch so they don't become distracting"): blue, green, purple. Regular hours
  // are most of a chart and share the up candles' hue, so theirs is the faintest.
  // Halved the same day, both themes (owner: "dimmer than what they are currently"). The replay
  // timeline keeps its solid bands: there the colours are the content, not a background.
  shadePre: "rgba(72, 168, 208, 0.035)",
  shadeRegular: "rgba(74, 190, 140, 0.018)",
  shadeAfter: "rgba(160, 110, 230, 0.04)",
  shadeOvernight: "rgba(152, 162, 174, 0.018)",
  fontSans: '"Geist Variable", ui-sans-serif, system-ui, sans-serif',
  fontMono: '"Geist Mono Variable", ui-monospace, "Cascadia Code", "SF Mono", monospace',
};

/**
 * The light theme (owner, 2026-12-06: light mode, the visual-rows canvas's light tokens in
 * packages/shared palette.ts LIGHT_PALETTE): the same roles as DEFAULT_CHART_THEME, mapped the
 * way the web's index.css derives `--chart-*` from the palette (grid = row surface, axis = faint
 * text, up/down = the status hues), with the translucent fills re-based on the light ink so they
 * stay background on a light canvas. The phone's Skia chart uses it; the web reads its CSS.
 */
export const LIGHT_CHART_THEME: ChartTheme = {
  ...DEFAULT_CHART_THEME,
  grid: "#ffffff",
  axisText: "#858e99",
  text: "#151a20",
  textDim: "#55606c",
  up: "#1f8f57",
  down: "#d1453b",
  upVolume: "rgba(31, 143, 87, 0.45)",
  downVolume: "rgba(209, 69, 59, 0.45)",
  gapHatch: "rgba(85, 96, 108, 0.2)",
  crosshair: "rgba(79, 95, 214, 0.5)",
  crosshairLabelBg: "#d3d9e0",
  crosshairLabelText: "#151a20",
  onTag: "#ffffff",
  profileBar: "rgba(85, 96, 108, 0.2)",
  profileValueArea: "rgba(79, 95, 214, 0.32)",
  profilePoc: "#4f5fd6",
  oscZone: "rgba(79, 95, 214, 0.07)",
  oscMid: "rgba(85, 96, 108, 0.2)",
  histUp: "rgba(31, 143, 87, 0.75)",
  histUpFade: "rgba(31, 143, 87, 0.3)",
  histDown: "rgba(209, 69, 59, 0.75)",
  histDownFade: "rgba(209, 69, 59, 0.3)",
  histUpSoft: "rgba(31, 143, 87, 0.38)",
  histDownSoft: "rgba(209, 69, 59, 0.38)",
  signalArea: "rgba(209, 69, 59, 0.85)",
  oscLevel: "rgba(183, 121, 31, 0.7)",
  oscLevelText: "#b7791f",
  paneLegendBg: "rgba(233, 237, 241, 0.78)",
  profileOverlayBar: "rgba(85, 96, 108, 0.18)",
  profileOverlayPoc: "rgba(79, 95, 214, 0.55)",
  // The dark series hues darkened to keep ≥ 3:1 on the light surface.
  series1: "#2f6fc4",
  series2: "#a66d00",
  series3: "#b83a68",
  guide: "rgba(85, 96, 108, 0.28)",
  drawing: "#55606c",
  drawingSelected: "#4f5fd6",
  drawingFill: "rgba(79, 95, 214, 0.12)",
  handleFill: "#ffffff",
  orderBuy: "#1f8f57",
  orderSell: "#d1453b",
  onOrder: "#ffffff",
  position: "#55606c",
  alert: "#4f5fd6",
  alertMuted: "rgba(79, 95, 214, 0.5)",
  onAlert: "#ffffff",
  alertLabelBg: "#dfe3fa",
  alertLabelText: "#2f3a8f",
  markerSelected: "#e0661a",
  halt: "rgba(183, 121, 31, 0.10)",
  haltText: "#b7791f",
  luld: "rgba(183, 121, 31, 0.6)",
  luldText: "#b7791f",
  level: "rgba(85, 96, 108, 0.45)",
  levelStrong: "rgba(21, 26, 32, 0.55)",
  levelPre: "#1a6d92",
  levelOpen: "#0f6f62",
  levelPrev: "#a03a7d",
  openingRange: "rgba(85, 96, 108, 0.08)",
  volumeShelf: "rgba(85, 96, 108, 0.07)",
  volumeWall: "rgba(85, 96, 108, 0.12)",
  // Halved with the dark theme (owner, 2026-12-25): was 0.05 / 0.07.
  shadePre: "rgba(20, 120, 170, 0.035)",
  shadeRegular: "rgba(20, 140, 90, 0.02)",
  shadeAfter: "rgba(120, 70, 190, 0.035)",
  shadeOvernight: "rgba(85, 96, 108, 0.018)",
};

/** `#rrggbb` (or `#rgb`) at alpha a, as rgba(); any other colour string is returned unchanged. */
export function withAlpha(color: string, a: number): string {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(color);
  if (!m) return color;
  const h = m[1]!.length === 3 ? [...m[1]!].map((c) => c + c).join("") : m[1]!;
  const n = Number.parseInt(h, 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
}
