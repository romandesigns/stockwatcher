// Rocket watch on the phone (owner, 2026-10-21). The rows' content is the shared view model's
// (packages/shared/src/rocket.test.ts); these pin the phone-side rules that a render would not
// show in a bun test without a native renderer.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const read = (p: string) => readFileSync(join(import.meta.dir, p), "utf8");

test("the header passes actual channel freshness to the shared attention gate", () => {
  expect(read("RocketPanel.tsx")).toContain("rocketHeaderView(panel, state.connected)");
});

test("the Runners card sits under the Ross card and opens the chart modal on tap", () => {
  const screen = read("../screens/DashboardScreen.tsx");
  const ross = screen.indexOf("<RossPanel ");
  const rocket = screen.indexOf("<RocketPanel ");
  expect(ross).toBeGreaterThan(0);
  expect(rocket).toBeGreaterThan(ross);
  expect(screen.slice(rocket, screen.indexOf("/>", rocket))).toContain("onPick={open}");
});

test("rows: tap opens, press-and-hold opens the values sheet; no layout animation on a Pressable (Android stale taps)", () => {
  const src = read("RocketPanel.tsx");
  expect(src).toContain("useRowPress(r.symbol, () => onPick(r.symbol), g?.values ?? []");
  expect(src).not.toContain("useTickerPress");
  expect(src).not.toMatch(/LinearTransition|layout=\{/);
  // No borders (house rule): rows are separated by space.
  expect(src).not.toMatch(/border(Width|Color|Top|Bottom|Left|Right)/);
});

test("new flags ring locally only while this phone has no push (the server's push rings otherwise)", () => {
  const src = read("../notifications/rocket.ts");
  // Flags under the "new flags" switch, buying bursts under their own (2026-10-22).
  expect(src).toContain("ringRunnersLocally(isBurstRow(r) ? prefs.pushBurst : isRunningRow(r) ? prefs.pushRunning : isRunRow(r) ? prefs.pushRun : isFastRow(r) ? prefs.pushFast : prefs.pushNew, token)");
  expect(src).toContain('kind: burst ? "runners.burst" : isRunningRow(r) ? "runners.running" : isRunRow(r) ? "runners.run" : isFastRow(r) ? "runners.fast" : "runners.new"');
  expect(read("RocketPanel.tsx")).toContain("notifyRocketFlags(fresh)");
  expect(read("../settings/SettingsHost.tsx")).toContain("rocketSection()");
});

test("momentum rows (2026-10-22): edge bar not border, crossfade by opacity honouring reduced motion, compact day line", () => {
  const src = read("RocketPanel.tsx");
  // The state edge is a filled bar and the wash a fill; both crossfade through opacity only.
  expect(src).toContain("styles.edge");
  const fade = src.slice(src.indexOf("function useCrossfade"), src.indexOf("const Row = memo"));
  expect(fade).toContain("useNativeDriver: true");
  expect(fade).toContain("reducedMotion");
  // The day line keeps the Ross row's compact box (the Fold's cover screen).
  const num = (name: string) => Number(src.match(new RegExp(`export const ${name} = (\\d+);`))?.[1]);
  expect(num("DAY_LINE_W")).toBeLessThanOrEqual(80);
  expect(num("DAY_LINE_H")).toBeLessThanOrEqual(28);
  // Rows are ordered by state through the shared view model; green only via the outcome tone map.
  expect(src).toContain("rocketSectionsView(panel, now)");
  expect(src).not.toMatch(/UI\.good[^,]/);
});

test("buying bursts (2026-10-22): their own section above the flags; accent only while live; loss tone mapped", () => {
  const src = read("RocketPanel.tsx");
  const panel = src.slice(src.indexOf("export function RocketPanel"), src.indexOf("function useCrossfade"));
  expect(panel.indexOf("bursts.rows.map(")).toBeGreaterThan(0);
  expect(panel.indexOf("bursts.rows.map(")).toBeLessThan(panel.indexOf("rows.map((r) => (\n                <Row"));
  // The momentum glyph takes the accent only while the burst is live.
  expect(src).toContain("<Glyph g={g.momentum} color={b?.live ? UI.accent : undefined}");
  expect(src).toContain("loss: UI.critical");
  // No new scroller (the card sits in the dashboard's own scroll view).
  expect(src).not.toContain("ScrollView");
});

test("volume shelves: a plain note on rows and both chart screens, bands on both charts (2026-10-22)", () => {
  const note = read("ZoneNote.tsx");
  // Information, never a call: no success green, no accent, no border; opens by its real height.
  expect(note).not.toMatch(/UI\.good|UI\.accent|colors\.good|colors\.accent/);
  expect(note).not.toMatch(/border(Width|Color|Top|Bottom|Left|Right)/);
  expect(note).toContain("<Collapse");
  expect(note).toContain("numberOfLines={1}");
  // On the row the shelf is a glyph since 2026-12-06 ("visual, not numeric"); its range and base
  // rate are in the glyph's label and the values sheet.
  expect(read("RocketPanel.tsx")).toContain('<Glyph g={g?.shelf} testID="rocket-shelf" />');
  // The practice screen draws each chart in practice/PracticeChart.tsx (its panel, 2026-12-05):
  // the screen keeps the selected chart's caption, every chart its own bands.
  for (const [screen, chart] of [["../screens/ChartScreen.tsx", "../practice/PracticeChart.tsx"], ["../screens/TickerChartScreen.tsx", "../screens/TickerChartScreen.tsx"]] as const) {
    const src = read(screen);
    const charts = read(chart);
    expect(src).toContain("useZones(feed.rocket");
    // The chart's caption follows the "Volume shelves" level with the bands (owner, 2026-10-23).
    expect(src).toContain("<ZoneNote note={layers.shelves ? zones.note : null}");
    expect(charts).toContain("useZones(feed.rocket");
    expect(charts).toContain("layers={layers}");
    expect(charts).toContain("volumeShelves={zones.bands}");
  }
});

test("each row ends its marks line with the fire-time spread chip, in status colours only (2026-11-19)", () => {
  // The chip's content and band are the shared view model's (packages/shared spread.test.ts).
  expect(read("RocketPanel.tsx")).toContain("<SpreadChip spread={r.spread} reducedMotion={reducedMotion} />");
  const chip = read("SpreadChip.tsx");
  // Never the accent, never a border: fills from the status tokens.
  expect(chip).not.toMatch(/UI\.accent|colors\.accent|border(Width|Color)/);
  for (const token of ["UI.warning", "colors.warningBg", "UI.critical", "colors.criticalBg", "UI.raised"]) expect(chip).toContain(token);
  // It opens by animating its width on the motion module's timing, and snaps with reduced motion.
  expect(chip).toContain("withTiming(open ? 1 : 0, collapseTiming)");
  expect(chip).toContain("reducedMotion ? (open ? 1 : 0)");
});

test("rows draw the shared glyphs (visual, not numeric, 2026-12-06): change, fresh, progress, momentum, race", () => {
  const src = read("RocketPanel.tsx");
  expect(src).toContain("rocketRowGlyphs(");
  for (const id of ["rocket-fresh", "rocket-progress", "rocket-shelf", "rocket-state", "rocket-outcome"]) expect(src).toContain(`testID="${id}"`);
  // The record is a glyph whose words are a tap away (no hover on a phone).
  expect(src).toContain("rocketRecordGlyph(");
  // The price is dimmed and dropped first on a narrow row (the Fold cover screen).
  expect(src).toMatch(/width >= PRICE_MIN_ROW/);
});
