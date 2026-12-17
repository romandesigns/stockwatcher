// The lighter rows on the phone (owner, 2026-10-26, approved design canvas). The marks themselves
// are the shared model's (packages/shared/src/rowMarks.test.ts); these pin the phone-side wiring a
// bun test cannot render: every panel joins the Runners channel, press-and-hold opens the shared
// values sheet (marks included) while a tap still loads the chart, and the marks are drawn without
// borders.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const read = (p: string) => readFileSync(join(import.meta.dir, p), "utf8");

test("Ross and Favorites join the Runners channel for the path and the flame", () => {
  const screen = read("../screens/DashboardScreen.tsx");
  for (const panel of ["<RossPanel ", "<FavoritesPanel "]) {
    const at = screen.indexOf(panel);
    expect(screen.slice(at, screen.indexOf("/>", at))).toContain("runners={feed.rocket}");
  }
  expect(read("RossPanel.tsx")).toContain("rossRowMarks(w, byRunner.get(w.symbol), nowMs, formatEtTime)");
  expect(read("FavoritesPanel.tsx")).toContain("favoriteRowMarks(w, byRunner.get(s), nowMs, hhmm)");
  expect(read("RocketPanel.tsx")).toContain("rocketRowMarks(w, now, formatEtTime)");
});

test("every row opens the values sheet on press and hold (2026-12-06, replacing the marks read-out)", () => {
  for (const f of ["RossPanel.tsx", "RocketPanel.tsx", "FavoritesPanel.tsx", "MoversPanel.tsx", "DetectionPanel.tsx", "HaltWatcher.tsx"]) {
    const src = read(f);
    expect(src).toContain("useRowPress(");
    expect(src).not.toContain("useReadoutPress");
  }
  for (const f of ["RossPanel.tsx", "RocketPanel.tsx", "FavoritesPanel.tsx"]) {
    const src = read(f);
    expect(src).toContain("<Flame flame=");
    expect(src).toMatch(/<MarksLine\s+marks=/);
  }
  const marks = read("RowMarks.tsx");
  expect(marks).not.toContain("useReadoutPress");
  // The path's age is a ring now (shared pathRing), its time in the sheet.
  expect(marks).toContain("pathRing(path)");
});

test("the demand-zone mark: the Demand zone icon, its label, fainter once tested, read out on hold", () => {
  const marks = read("RowMarks.tsx");
  expect(marks).toContain('accessibilityLabel={zone.label} style={zone.tested ? styles.tested : undefined} testID="mark-zone"');
  expect(marks).toContain('<Icon name="demand"');
  // The read-out (marksReadout, shared) includes it; the Runners row builds it from its wire.
  expect(read("../../../../packages/shared/src/rowMarks.ts")).toContain("zone: zoneMark(r.zone)");
});

test("marks are SVG and filled views: no borders, the flame in its own token, no clock of its own", () => {
  const marks = read("RowMarks.tsx");
  expect(marks).not.toMatch(/border(Width|Color|Top|Bottom|Left|Right)/);
  expect(marks).toContain("colors.flame");
  // Ages and the flame follow the server's clock frames; the phone runs no timer for them.
  expect(marks).not.toMatch(/setInterval|Date\.now/);
  // The flame token's value lives in the shared palettes (light mode, 2026-12-06).
  expect(read("../../../../packages/shared/src/palette.ts")).toContain('flame: "#ff8a3d"');
});
