import { expect, test } from "bun:test";
import { BOTTOM_PANELS, SIDE_PANELS } from "@stockwatcher/shared";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { PANEL_CARD_GAP, PANEL_CARD_HEIGHT, PANEL_CARD_WIDTH, panelCardWidth, STRIP_ORDER } from "./panelStripModel";

test("a card is 1:2, and shares the row equally when they all fit", () => {
  expect(PANEL_CARD_WIDTH).toBe(2 * PANEL_CARD_HEIGHT);
  // The Fold's cover screen (310 dp of row): three cards and part of a fourth.
  expect(panelCardWidth(310, 8)).toBe(PANEL_CARD_WIDTH);
  // Unfolded (644 dp), five panels: the row is filled to its edge, never past it.
  const w = panelCardWidth(644, 5);
  expect(w).toBeGreaterThan(PANEL_CARD_WIDTH);
  expect(5 * w + 4 * PANEL_CARD_GAP).toBeLessThanOrEqual(644);
  expect(644 - (5 * w + 4 * PANEL_CARD_GAP)).toBeLessThan(5);
  expect(panelCardWidth(310, 1)).toBe(310);
});

test("every practice panel has its card once, Runners first", () => {
  const practice = [...SIDE_PANELS, ...BOTTOM_PANELS].filter((p) => p !== "ai" && p !== "watch");
  expect([...STRIP_ORDER].sort()).toEqual([...practice].sort());
  expect(STRIP_ORDER[0]).toBe("rocket");
  // And its content: each id is drawn by PracticePanel.
  const src = readFileSync(join(import.meta.dir, "PracticePanels.tsx"), "utf8");
  for (const id of STRIP_ORDER) expect(src).toContain(`case "${id}":`);
});
