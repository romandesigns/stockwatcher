import { expect, test } from "bun:test";
import type { PressureCard } from "@stockwatcher/shared";
import { renderToStaticMarkup } from "react-dom/server";
import { HaltWatcherView } from "./HaltWatcher.tsx";

const card: PressureCard = { symbol: "HALT", price: 3.2, changePct: 18.4, risk: 72, side: "bull", rise: 12, riseSecs: 30, band: 3.63, toBand: 4.9, toBandSecs: 120, pressure: 81, buyShare: 0.78, pace: 3.2 };

// Owner, 2026-12-06: the band price and the time to it stay on the row (an order price), drawn
// beside the band wall glyph; never only behind hover or a hold.
test("the order line is on the row: the band wall, the band price and the time to it", () => {
  const html = renderToStaticMarkup(<HaltWatcherView board={[card]} status={{ connected: true, asOf: 0 }} onPick={() => {}} />);
  expect(html).toContain('data-testid="halt-band-line"');
  expect(html).toContain('data-testid="glyph-band"');
  expect(html).toContain("↑ $3.63 · ~2 min");
  expect(html).toContain("Upper band $3.63 · ~2 min at this pace");
});

test("stale or halted: the band alone, no countdown", () => {
  const stale = renderToStaticMarkup(<HaltWatcherView board={[card]} status={{ connected: false, asOf: 0 }} onPick={() => {}} />);
  expect(stale).toContain("Upper band $3.63<");
  expect(stale).not.toContain("~2 min");
  const halted = renderToStaticMarkup(<HaltWatcherView board={[{ ...card, halt: { start: 0, reason: "LUDP" } }]} status={{ connected: true, asOf: 0 }} onPick={() => {}} />);
  expect(halted).toContain("↑ $3.63<");
  expect(halted).not.toContain('data-testid="glyph-band"');
});
