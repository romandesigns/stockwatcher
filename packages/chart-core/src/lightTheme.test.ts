import { expect, test } from "bun:test";
import { DEFAULT_CHART_THEME, LIGHT_CHART_THEME } from "./theme.ts";

// Light mode (owner, 2026-12-06): the phone's Skia chart draws LIGHT_CHART_THEME. Every token the
// dark theme has is defined, and every colour is the light one (a dark leftover on a light canvas
// would be a black block or an invisible line); only the font stacks are shared.
test("the light chart theme defines every token, each re-based on the light palette", () => {
  expect(Object.keys(LIGHT_CHART_THEME).sort()).toEqual(Object.keys(DEFAULT_CHART_THEME).sort());
  const same = Object.keys(DEFAULT_CHART_THEME).filter((k) => LIGHT_CHART_THEME[k as keyof typeof LIGHT_CHART_THEME] === DEFAULT_CHART_THEME[k as keyof typeof DEFAULT_CHART_THEME]);
  expect(same.sort()).toEqual(["fontMono", "fontSans"]);
  for (const v of Object.values(LIGHT_CHART_THEME)) expect(typeof v === "string" && v.length > 0).toBe(true);
});

test("candles use the light status hues", () => {
  expect(LIGHT_CHART_THEME.up).toBe("#1f8f57");
  expect(LIGHT_CHART_THEME.down).toBe("#d1453b");
});
