import { expect, test } from "bun:test";
import { deepestShade, LIGHT_PALETTE, SYSTEM_NAV_BAR } from "./palette.ts";

test("the system navigation bar is the accent's deepest shade", () => {
  expect(SYSTEM_NAV_BAR).toBe(deepestShade(LIGHT_PALETTE.accent));
  expect(SYSTEM_NAV_BAR).toBe("#1d287c");
});

test("deepestShade keeps hue, lowers lightness to 30 %, leaves darker colours alone", () => {
  expect(deepestShade("#ff6b3d")).toBe("#992400");
  expect(deepestShade("#0b1020")).toBe("#0b1020");
  expect(deepestShade("#808080")).toBe("#4d4d4d");
});
