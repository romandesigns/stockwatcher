import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { CHART_TYPES, ICON_NAMES, TIMEFRAMES } from "@stockwatcher/chart-core";
import * as glyphs from "../../../../packages/shared/src/glyphs.ts";
import * as rowGlyphs from "../../../../packages/shared/src/rowGlyphs.ts";
import { FAMILY_KINDS, filterHelp, HELP_ITEMS, HELP_SECTIONS, helpCoverage, MOMENTUM_KINDS } from "@stockwatcher/shared";

// The Help page must document every visual item (owner, 2026-12-07). These fail when the UI gains
// an icon, a glyph builder, a glyph kind or a chip component that packages/shared help.ts does not
// describe: add its entry there (name, meaning, states, where, tap/hover) and the test passes.

const covered = helpCoverage();
const missing = (want: readonly string[]) => want.filter((w) => !covered.has(w));

describe("help registry covers the UI", () => {
  test("every icon in chart-core icons.ts", () => {
    expect(missing(ICON_NAMES.map((n) => `icon:${n}`))).toEqual([]);
  });

  test("every glyph builder exported from shared glyphs.ts and rowGlyphs.ts", () => {
    const builders = [...Object.entries(glyphs), ...Object.entries(rowGlyphs)].filter(([name, v]) => typeof v === "function" && /Glyph$/.test(name)).map(([name]) => `glyph:${name}`);
    expect(builders.length).toBeGreaterThan(20);
    expect(missing(builders)).toEqual([]);
  });

  test("every momentum, family, stage and shelf kind is drawn", () => {
    const kinds = [...MOMENTUM_KINDS.map((k) => `kind:momentum-${k}`), ...FAMILY_KINDS.map((k) => `kind:family-${k}`), ...["forming", "armed", "near", "crossing", "triggered", "invalidated"].map((k) => `kind:stage-${k}`), ...["in", "held", "lost"].map((k) => `kind:shelf-${k}`)];
    expect(missing(kinds)).toEqual([]);
  });

  test("every chip and gauge component in the dashboard", () => {
    const dir = join(import.meta.dir, "../dashboard");
    const comps = readdirSync(dir)
      .filter((f) => /(Chip|Gauge)\.tsx$/.test(f))
      .flatMap((f) => [...readFileSync(join(dir, f), "utf8").matchAll(/^export function (\w+)/gm)].map((m) => m[1]!))
      .filter((n) => !n.endsWith("View"))
      .map((n) => `component:${n}`);
    expect(comps.length).toBeGreaterThan(4);
    expect(missing(comps)).toEqual([]);
  });

  test("every chart type and timeframe", () => {
    const tf = HELP_ITEMS.find((i) => i.id === "chart-timeframes")!;
    expect((tf.states ?? []).map((s) => (s.visual?.t === "text" ? s.visual.text : ""))).toEqual([...TIMEFRAMES]);
    expect(CHART_TYPES.length).toBe(HELP_ITEMS.filter((i) => i.id.startsWith("chart-type-")).length);
  });
});

describe("help registry shape", () => {
  test("ids are unique and every item has words and a known section", () => {
    const ids = HELP_ITEMS.map((i) => i.id);
    expect(new Set(ids).size).toBe(ids.length);
    const sections = new Set(HELP_SECTIONS.map((s) => s.id));
    for (const i of HELP_ITEMS) {
      expect(sections.has(i.section)).toBe(true);
      for (const t of [i.name, i.meaning, i.where, i.action]) expect(t.trim().length).toBeGreaterThan(0);
    }
    for (const s of HELP_SECTIONS) expect(HELP_ITEMS.some((i) => i.section === s.id)).toBe(true);
  });

  test("search matches every word, ignoring case", () => {
    expect(filterHelp(HELP_ITEMS, "").length).toBe(HELP_ITEMS.length);
    const luld = filterHelp(HELP_ITEMS, "LULD band").map((i) => i.id);
    expect(luld).toContain("tag-luld-band");
    expect(filterHelp(HELP_ITEMS, "amber dilution").map((i) => i.id)).toEqual(["row-news"]);
    expect(filterHelp(HELP_ITEMS, "zzzz-nothing")).toEqual([]);
  });
});
