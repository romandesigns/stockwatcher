import { expect, test } from "bun:test";
import type { DisplayList } from "@stockwatcher/chart-core";
import { smallerPaneLegends } from "../../../packages/chart-native/src/paneLegend";

const pane = { x: 0, y: 300, w: 340, h: 64 };
const text = (x: number, y: number, t: string) => ({ kind: "text" as const, x, y, text: t, fill: "#fff", fontSize: 10, fontFamily: "m", fontWeight: 400, align: "left" as const, baseline: "middle" as const, layer: "axes" as const });

test("only the panes' own readout shrinks, swatches and gaps with it", () => {
  const axis = text(345, 308, "0");
  const overlay = text(8, 40, "EMA 9");
  const bar = { kind: "rect" as const, x: 20, y: 305, w: 4, h: 9, fill: "#0f0", layer: "volume" as const };
  const list: DisplayList = [bar, axis, overlay, { kind: "rect", x: 4, y: 300, w: 230, h: 16, fill: "#000", radius: 4, layer: "axes" }, text(8, 308, "MACD 12 26 9"), text(90, 308, "0.000080")];
  const out = smallerPaneLegends(list, [pane], 0.8);
  expect(out.slice(0, 3)).toEqual([bar, axis, overlay]);
  expect(out[3]).toMatchObject({ x: 3.2, y: 300, w: 184, h: 12.8 });
  expect(out[5]).toMatchObject({ x: 72, y: 306.4, fontSize: 8, text: "0.000080" });
  expect(smallerPaneLegends(list, [])).toBe(list);
});
