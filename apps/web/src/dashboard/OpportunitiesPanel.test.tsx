import { describe, expect, test } from "bun:test";
import { TooltipProvider } from "@stockwatcher/chart-web/ui";
import { EMPTY_OPPORTUNITIES, type OpportunitiesSnapshotMessage, type OpportunitiesState } from "@stockwatcher/shared";
import { renderToStaticMarkup } from "react-dom/server";
import { OpportunitiesPanelView } from "./OpportunitiesPanel.tsx";

const trade = { at: 1, buy: 6, price: 6.02, stop: 5.7, target: 6.6, spreadBp: 60 };
const snapshot: OpportunitiesSnapshotMessage = {
  type: "opportunities.snapshot",
  now: 1000,
  rule: { maxSpreadBp: 100 },
  study: { from: "2026-06-01", to: "2026-12-24", trades: 1420, wins: 501, netPct: -1.02, lowPct: -1.46, highPct: -0.56 },
  waiting: [{ symbol: "ROCK", at: 1, price: 4.31, buy: 4.02, awayPct: 7.2, upPct: 22, near: 0.4, spreadBp: 55 }],
  trades: [
    { ...trade, symbol: "MLTX", state: "entry", netPct: null, how: null },
    { ...trade, symbol: "KULR", state: "done", netPct: -5.8, how: "stop" },
  ],
  today: { trades: 1, wins: 0, netPct: -5.8 },
};
const render = (state: OpportunitiesState) =>
  renderToStaticMarkup(
    <TooltipProvider>
      <OpportunitiesPanelView state={state} onPick={() => {}} />
    </TooltipProvider>,
  );

describe("the Opportunities panel", () => {
  test("the losing record stands above the rows, and only what can still be taken opens a plan", () => {
    const html = render({ available: true, connected: true, snapshot });
    expect(html.indexOf("Loses money")).toBeLessThan(html.indexOf("At the entry"));
    expect(html).toContain("−1.0% a trade after costs in 1,420 tests");
    expect(html).toContain("Wait for $4.02");
    // MLTX at its entry and ROCK waiting; KULR's trade is over.
    expect(html.match(/aria-label="Record and trade plan"/g)).toHaveLength(2);
    expect(html).not.toMatch(/buy now/i);
  });
  test("nothing before the first snapshot; the last one stays, marked, while reconnecting", () => {
    expect(render(EMPTY_OPPORTUNITIES)).toBe("");
    expect(render({ available: true, connected: false, snapshot })).toContain("Reconnecting");
  });
});
