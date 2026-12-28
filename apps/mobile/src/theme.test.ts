// Light mode on the phone (owner, 2026-12-06). The live theme (chart-native liveTheme.ts) is plain
// TypeScript, so it is tested directly; the screens are pinned by reading their source, as the
// other phone tests do (bun cannot render React Native).
import { expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { DARK_PALETTE, LIGHT_PALETTE, resolveTheme } from "@stockwatcher/shared";

import { DARK_UI, LIGHT_UI, liveTheme, setLiveTheme, themed } from "../../../packages/chart-native/src/liveTheme.ts";

test("the chart package's palettes are the shared palettes under its own names", () => {
  for (const [ui, p] of [
    [DARK_UI, DARK_PALETTE],
    [LIGHT_UI, LIGHT_PALETTE],
  ] as const) {
    expect([ui.bg, ui.panel, ui.row, ui.raised, ui.border, ui.text, ui.textDim, ui.textFaint, ui.accent, ui.accentFg, ui.good, ui.critical, ui.warning]).toEqual([p.bg, p.bgPanel, p.bgRow, p.bgRaised, p.border, p.text, p.textDim, p.textFaint, p.accent, p.accentFg, p.good, p.critical, p.warning]);
  }
});

test("themed values follow the theme: rebuilt on the first read after a change, spreadable", () => {
  let builds = 0;
  const styles = themed(() => {
    builds++;
    return { row: { backgroundColor: liveTheme().ui.row } };
  });
  setLiveTheme(true);
  expect(styles.row.backgroundColor).toBe(DARK_UI.row);
  expect(styles.row.backgroundColor).toBe(DARK_UI.row);
  const before = builds;
  setLiveTheme(false);
  expect(styles.row.backgroundColor).toBe(LIGHT_UI.row);
  expect(builds).toBe(before + 1);
  expect({ ...styles }).toEqual({ row: { backgroundColor: LIGHT_UI.row } });
  expect(Object.keys(styles)).toEqual(["row"]);
  expect("row" in styles).toBe(true);
  setLiveTheme(true);
  expect(styles.row.backgroundColor).toBe(DARK_UI.row);
});

test("System follows the OS; an unknown appearance reads as dark", () => {
  expect(resolveTheme("system", true)).toBe("dark");
  expect(resolveTheme("system", false)).toBe("light");
  expect(resolveTheme("light", true)).toBe("light");
});

const files = (dir: string): string[] =>
  readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(n) && !/\.test\.tsx?$/.test(n) ? [p] : [];
  });
const SOURCES = [...files(join(import.meta.dir)), ...files(join(import.meta.dir, "../../../packages/chart-native/src"))];

test("no module-level style sheet or colour map is frozen at import time", () => {
  for (const f of SOURCES) {
    const src = readFileSync(f, "utf8");
    // A top-level `const x = StyleSheet.create(...)` captures the theme at import: wrap it in themed().
    expect({ f, hit: /^(export )?const \w+ = StyleSheet\.create\(/m.test(src) }).toEqual({ f, hit: false });
    expect({ f, hit: /^(export )?const \w+(: [^=]+)? = \{[^;]*\b(colors|UI)\.\w+/m.test(src) }).toEqual({ f, hit: false });
  }
});

test("colours come from the palette: no dark-only literals in the phone's components", () => {
  // Allowed: the palettes themselves and the replay player's per-theme shades.
  const allowed = /liveTheme\.ts$|ReplayPlayer\.tsx$|drawSkia\.ts$|AccountBadge\.tsx$/;
  for (const f of SOURCES.filter((f) => !allowed.test(f))) {
    const src = readFileSync(f, "utf8").replace(/shadowColor: "#000"/g, "");
    expect({ f, hit: src.match(/"#[0-9a-fA-F]{3,8}"|"rgba?\(\d/g) }).toEqual({ f, hit: null });
  }
});
