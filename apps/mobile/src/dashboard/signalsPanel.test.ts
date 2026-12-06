// Signals on the phone (design canvas "Detection Panel", 2026-10-22). The rows' content is the
// shared view model's (packages/shared/src/detection.test.ts); these pin the phone-side rules
// that a render would not show in a bun test without a native renderer.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const read = (p: string) => readFileSync(join(import.meta.dir, p), "utf8");
const src = read("DetectionPanel.tsx");
const panel = src.slice(src.indexOf("export function DetectionPanel"), src.indexOf("function FilterStrip"));

// The phone's order since 2026-11-03 (owner): Ross and Runners first after the gauges, then
// Favorites, Signals, Top Gainers, Hot stocks.
test("the Signals card sits under Ross, Runners and Favorites, and opens the chart modal with the episode", () => {
  const screen = read("../screens/DashboardScreen.tsx");
  const favorites = screen.indexOf("<FavoritesPanel ");
  const ross = screen.indexOf("<RossPanel ");
  const signals = screen.indexOf("<DetectionPanel ");
  const rocket = screen.indexOf("<RocketPanel ");
  expect(rocket).toBeGreaterThan(ross);
  expect(favorites).toBeGreaterThan(rocket);
  expect(signals).toBeGreaterThan(favorites);
  expect(panel).toContain("onPick(group.selected.symbol, group.selected.episode_id, epoch)");
});

test("no card while neither view has rows (off and not yet known included); no quiet state", () => {
  expect(panel).toContain("<Collapse open={counts.active + counts.recent > 0} reducedMotion={reducedMotion} gap={gap}>");
  expect(panel).toContain("const counts = detectionViewCounts(state);");
  expect(panel).not.toContain("Nothing developing right now");
  expect(panel).not.toContain("Nothing resolved yet");
  expect(panel).not.toContain("Waiting for the detector");
});

test("the Active / Recent toggle only while both views have rows; it fades, never a layout animation", () => {
  expect(panel).toContain("const { recent: history, showToggle } = detectionView(pickedRecent, counts);");
  expect(panel).toMatch(/\{showToggle && \(\s*<Reanimated\.View entering=\{FadeIn/);
  expect(panel).toContain("ReduceMotion.Always");
});

test("the shared row model and honest stages", () => {
  expect(panel).toContain("detectionRowView(group, now, current, hhmm)");
  // Only a crossing and a price at the trigger earn an edge; green never marks a stage (the day's
  // gain is the shared change glyph now, its tone the glyph's own).
  expect(src).toContain("const EDGE: Partial<Record<DetectionRowView[\"stage\"], string>> = themed(() => ({ crossing: UI.accent, near: UI.warning }));");
  expect(src).not.toMatch(/UI\.good/);
});

test("the row is glyphs from the shared signalRowGlyphs (visual, not numeric, 2026-12-06)", () => {
  expect(src).toContain("signalRowGlyphs(group, r, nowNs)");
  for (const id of ["signal-change", "signal-age", "signal-family", "signal-stage", "mark-news"]) expect(src).toContain(`testID="${id}"`);
  // The stage's words and note moved to the accessible name and the values sheet.
  expect(src).not.toMatch(/>\s*\{r\.label\}/);
  // The dimmed price is the first thing a narrow row drops.
  expect(src).toContain("width >= PRICE_MIN_ROW");
});

test("rows: tap opens, press-and-hold opens the values sheet; crossfade, not layout animation; no borders; scroll views hide bars", () => {
  expect(src).toContain("useRowPress(group.selected.symbol, onPick, g.values");
  expect(src).not.toMatch(/LinearTransition|layout=\{/);
  expect(src).not.toMatch(/border(Width|Color|Top|Bottom|Left|Right)/);
  const fade = src.slice(src.indexOf("function useCrossfade"), src.indexOf("const SignalRow = memo"));
  expect(fade).toContain("useNativeDriver: true");
  expect(fade).toContain("reducedMotion");
  for (const m of src.matchAll(/<ScrollView[^>]*>/g)) {
    expect(m[0]).toContain("showsVerticalScrollIndicator={false}");
    expect(m[0]).toContain("showsHorizontalScrollIndicator={false}");
  }
});

test("reconnecting: rows dim and the count (last known) is withheld", () => {
  expect(panel).toContain("!state.connected && styles.dimmed");
  expect(panel).toContain("const attention = current ? detectionAttention(snapshot) : 0;");
});
