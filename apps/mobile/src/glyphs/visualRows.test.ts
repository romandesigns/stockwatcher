// "Visual, not numeric" on the phone (owner, 2026-12-06, approved canvas). What each glyph says is
// the shared mappers' (packages/shared/src/rowGlyphs.test.ts); these pin the phone-side wiring a
// bun test cannot render: every panel builds its glyphs through the shared mapper, holds open the
// one values sheet, and keeps the house rules (44 dp targets, tokens only, reduced motion).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const read = (p: string) => readFileSync(join(import.meta.dir, p), "utf8");

test("one values sheet at the root: Copy ticker and one accent Open chart, 44 dp actions", () => {
  expect(read("../App.tsx")).toContain("<ValuesSheet />");
  const sheet = read("ValuesSheet.tsx");
  expect(sheet).toContain('testID="values-copy"');
  expect(sheet).toContain('testID="values-open"');
  expect(sheet).toContain("copyTicker(s.symbol)");
  expect(sheet).toContain("minHeight: 44");
  // The accent is spent once: the Open chart action.
  expect(sheet.match(/UI\.accent\b/g)).toHaveLength(1);
  expect(sheet).toContain("reducedMotion={reducedMotion}");
  // A tap loads the chart at once; press-and-hold opens the sheet.
  expect(sheet).toContain("onPress: () => latest.current.onTap()");
  expect(sheet).toContain("delayLongPress: 450");
});

test("each panel builds its row from the shared mapper", () => {
  const uses: Record<string, string> = {
    "../dashboard/MoversPanel.tsx": "moverRowGlyphs(",
    "../dashboard/RocketPanel.tsx": "rocketRowGlyphs(",
    "../dashboard/RossPanel.tsx": "rossRowGlyphs(",
    "../dashboard/FavoritesPanel.tsx": "favoriteRowGlyphs(",
    "../dashboard/DetectionPanel.tsx": "signalRowGlyphs(",
    "../dashboard/HaltWatcher.tsx": "haltRowGlyphs(",
    "../screens/AlertsScreen.tsx": "alertRowGlyphs(",
  };
  for (const [file, call] of Object.entries(uses)) expect(read(file)).toContain(call);
  expect(read("../screens/AlertsScreen.tsx")).toContain("activityDeliveredGlyph(e)");
});

test("movers: Bull / Bear triangles, the dimmed price dropped first on a narrow row", () => {
  const src = read("../dashboard/MoversPanel.tsx");
  expect(src).toContain("sideTriangleGlyph(list)");
  expect(src).toContain("width >= PRICE_MIN_ROW");
  expect(src).toContain('testID="mover-dv"');
});

test("halt watcher: the number is off the ring, an end dot marks it; rise, band, pause glyphs", () => {
  const gauge = read("../dashboard/PressureGauge.tsx");
  expect(gauge).toContain("gaugeEnd(shown)");
  const compact = gauge.slice(gauge.indexOf("{compact ? ("), gauge.indexOf(") : (", gauge.indexOf("{compact ? (")));
  expect(compact).not.toContain("SvgText");
  const halt = read("../dashboard/HaltWatcher.tsx");
  for (const id of ["halt-rise", "halt-band", "halt-pause", "halt-band-line"]) expect(halt).toContain(`testID="${id}"`);
  // The owner's one-row strip (2026-10-19) stays.
  expect(halt).toContain("<MiniCard");
});

test("alerts: a price rule's cross glyph with its level as text; repeat, sessions, expiry; Activity keeps exact times", () => {
  const src = read("../screens/AlertsScreen.tsx");
  for (const id of ["alert-cross", "alert-repeat", "alert-sessions", "alert-expiry", "activity-delivery"]) expect(src).toContain(`testID="${id}"`);
  expect(src).toContain("<Text style={styles.level}>{g.level}</Text>");
  expect(src).toContain("<Text style={styles.time}>{formatEtTime(e.t)}</Text>");
});

test("glyph pulses go still under reduced motion", () => {
  const src = read("Glyph.tsx");
  expect(src).toContain("const reduced = useReducedMotion();");
  expect(src).toContain("o.set(1);");
});
