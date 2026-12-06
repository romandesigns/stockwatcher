import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { DARK_PALETTE, LIGHT_PALETTE, type Palette } from "@stockwatcher/shared";
import { applyTheme } from "./theme.ts";

// index.css is the web's copy of packages/shared palette.ts (the phone reads that file): one
// palette, two spellings, kept equal here.

const css = readFileSync(new URL("../index.css", import.meta.url), "utf8");

function block(selector: string): Record<string, string> {
  const at = css.indexOf(`${selector} {`);
  expect(at).toBeGreaterThanOrEqual(0);
  const body = css.slice(at, css.indexOf("\n}", at));
  return Object.fromEntries([...body.matchAll(/--([a-z-]+):\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()]));
}

const camel = (k: string) => k.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());
/** Colours as comparable numbers: "#1f8f57", "rgb(31 143 87 / 0.12)" and "rgba(31, 143, 87, 0.12)". */
function norm(v: string): string {
  const hex = /^#([0-9a-f]{6})$/i.exec(v);
  if (hex) return [0, 2, 4].map((i) => parseInt(hex[1]!.slice(i, i + 2), 16)).join(",");
  return (v.match(/[\d.]+/g) ?? []).join(",");
}

function expectEqual(selector: string, palette: Palette) {
  const vars = block(selector);
  // `heading` is a color-mix in CSS (the phone keeps its computed value).
  for (const [k, want] of Object.entries(palette)) {
    if (k === "heading") continue;
    const name = Object.keys(vars).find((v) => camel(v) === k);
    expect(name, `${selector} defines --${k}`).toBeDefined();
    expect(norm(vars[name!]!), `${selector} --${name}`).toBe(norm(want));
  }
}

describe("index.css matches the shared palettes", () => {
  test("dark (:root)", () => expectEqual(":root", DARK_PALETTE));
  test('light (:root[data-theme="light"])', () => expectEqual(':root[data-theme="light"]', LIGHT_PALETTE));
});

describe("applyTheme", () => {
  function fakeDoc() {
    const meta = { content: "", setAttribute(_: string, v: string) { this.content = v; } };
    const classes = new Set<string>();
    const root = { dataset: {} as Record<string, string>, style: {} as Record<string, string>, classList: { add: (c: string) => classes.add(c), remove: (c: string) => classes.delete(c) } };
    return { doc: { documentElement: root, querySelector: () => meta } as unknown as Document, root, meta, classes };
  }

  test("sets data-theme, color-scheme and the theme-color; crossfades only on a switch", () => {
    const f = fakeDoc();
    applyTheme("dark", "system", f.doc);
    expect(f.root.dataset.theme).toBe("dark");
    expect(f.classes.has("theme-switching")).toBe(false);
    applyTheme("light", "light", f.doc);
    expect(f.root.dataset.theme).toBe("light");
    expect(f.root.style.colorScheme).toBe("light");
    expect(f.meta.content).toBe("#e9edf1");
    expect(f.classes.has("theme-switching")).toBe(true);
  });
});
