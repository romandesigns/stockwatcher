import { expect, test } from "bun:test";
import { BOTTOM_PANELS, SIDE_PANELS } from "@stockwatcher/shared";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { PANEL_CARD_GAP, PANEL_CARD_MIN, STRIP_CARDS, stripLayout, stripPage } from "./panelStripModel";

test("whole squares only, filling the row: five on the cover screen, six on a phone, ten unfolded", () => {
  for (const [row, across] of [[306, 5], [399, 6], [640, 10]] as const) {
    const l = stripLayout(row, 12);
    expect(l.across).toBe(across);
    expect(l.across * l.size + (l.across - 1) * PANEL_CARD_GAP).toBeCloseTo(row, 6);
    expect(l.size).toBeGreaterThanOrEqual(PANEL_CARD_MIN);
    expect(l.pages).toBe(Math.ceil(12 / across));
  }
  // The size follows the row, not the count, so the chart above never moves; no page to turn.
  expect(stripLayout(399, 2)).toEqual({ ...stripLayout(399, 6), pages: 1 });
  // Before the row is measured.
  expect(stripLayout(0, 12).size).toBe(PANEL_CARD_MIN);
});

test("the page dot follows the swipe, and the end is the last page", () => {
  // 7 cards, 3 across in 310 dp: a card's step is 106, the content ends one card into page 3.
  const content = 7 * 106 - PANEL_CARD_GAP;
  expect([0, 318, content - 310].map((x) => stripPage(x, 310, content, 3))).toEqual([0, 1, 2]);
  expect(stripPage(50, 310, 310, 1)).toBe(0);
});

test("every practice panel has its card once, then time and sales; by priority", () => {
  const practice = [...SIDE_PANELS, ...BOTTOM_PANELS].filter((p) => p !== "ai" && p !== "watch");
  const ids: string[] = STRIP_CARDS.map((c) => c.id);
  expect([...ids].sort()).toEqual([...practice, "tape"].sort());
  // The cover screen's first row: what needs a look now, and the owner's trades.
  expect(ids.slice(0, 5)).toEqual(["rocket", "halt", "hod", "signals", "trades"]);
  expect(ids.at(-1)).toBe("tape");
  // An icon of its own: it is all a card has to say which panel it is.
  expect(new Set(STRIP_CARDS.map((c) => c.icon)).size).toBe(STRIP_CARDS.length);
  // And its content: each panel is drawn by PracticePanel.
  const src = readFileSync(join(import.meta.dir, "PracticePanels.tsx"), "utf8");
  for (const id of practice) expect(src).toContain(`case "${id}":`);
});
