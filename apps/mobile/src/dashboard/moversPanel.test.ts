// Top Gainers and Hot stocks on the phone (owner, 2026-10-30). The repo has no React Native
// renderer in its tests, so these pin the wiring a render would break silently: the server's
// movers channel (never the whole quote board), the shared sort and row logic, the same row chart
// as the other cards, the web's panel order, and no layout transition on the pressable rows.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { applyMoversMessage, EMPTY_MOVERS, gainersView, moverLine, moversCount, moversRows, sortMovers, type MoverRowWire } from "@stockwatcher/shared";

const read = (p: string) => readFileSync(join(import.meta.dir, p), "utf8");
const panel = read("MoversPanel.tsx");

test("the feed carries the movers channel: opted in on demand, told about the socket, frames fast-pathed", () => {
  const feed = read("../feed/serverFeed.ts");
  expect(feed).toContain("createMoversChannel({ subscribe: () => client.subscribeMovers(), unsubscribe: () => client.unsubscribeMovers(), session: (k) => client.selectMoversSession(k) })");
  expect(feed).toContain("onMovers: (m) => movers.apply(m)");
  expect(feed).toContain('movers.setConnected(s === "open")');
  expect(feed).toContain(`ev.data.startsWith('{"type":"movers.')`);
  expect(read("../feed/hooks.ts")).toContain("export function useMovers(channel: MoversChannel): MoversState");
});

test("the panels read the movers channel, never the quote board, and reuse shared sorting and lines", () => {
  expect(panel).toContain("useMovers(channel)");
  expect(panel).not.toMatch(/useQuoteBoard|QuoteChannel|\.quotes\b/);
  for (const fn of ["sortMovers(", "moversRows(", "nextMoverSort(", "parseMoverSort(", "moverLine(", "moverRowMarks(", "moversCount("]) expect(panel).toContain(fn);
  // The app's segmented control and storage helper, the other cards' row chart.
  expect(panel).toContain("<Segmented");
  expect(panel).toMatch(/getPreference<unknown>\(SORT_PREF\(kind\)\)/);
  expect(panel).toContain("<RowLine ");
  expect(panel).toContain("<StarToggle ");
});

test("rows: no layout transitions, no borders, palette tokens only, 44 dp targets", () => {
  expect(panel).not.toMatch(/LinearTransition|layout=\{/);
  expect(panel).not.toMatch(/border(Width|Color|Top|Bottom|Left|Right)/);
  expect(panel).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgba?\(/);
  expect(panel).toContain("minHeight: 44");
});

test("the phone's order: Ross, Runners, then Favorites, Signals, Top Gainers, Hot stocks (owner, 2026-11-03)", () => {
  const screen = read("../screens/DashboardScreen.tsx");
  const at = (s: string) => screen.indexOf(s);
  const order = ["<RossPanel ", "<RocketPanel ", "<FavoritesPanel ", "<DetectionPanel ", '<MoversPanel kind="gainers" ', '<MoversPanel kind="hot" '].map(at);
  for (const i of order) expect(i).toBeGreaterThan(0);
  expect([...order].sort((a, b) => a - b)).toEqual(order);
});

const row = (symbol: string, chg: number, dv: number, price = 2_000_000): MoverRowWire => ({ symbol, price, ref: 1_000_000, chg, dv, volume: 1, trades: 200, pc: 1_000_000, day_line_start: 0, day_line_step_s: 30, day_line: [1_000_000, 1_500_000] });

test("a snapshot's Bear list sorts by % with the most negative first, and every row draws a line", () => {
  const { state } = applyMoversMessage(EMPTY_MOVERS, { type: "movers.snapshot", t: 1, gainers: [], bull: [], bear: ["A", "B"], rows: [row("A", -5, 10), row("B", -20, 5)] });
  const bear = sortMovers(moversRows(state, "bear"), { key: "chg", dir: 1 }, "bear");
  expect(bear.map((r) => r.symbol)).toEqual(["B", "A"]);
  for (const r of bear) expect(moverLine(r)).not.toBeNull();
});

// Top Gainers by trading session (owner, 2026-12-02; crates/server/src/movers.rs).
test("Top Gainers has the session picker on the sort row: shared picks and view, the pick kept on this phone and told to the channel", () => {
  for (const fn of ["gainersView(", "parseGainersPick(", "pickSession(", "<SessionPicker "]) expect(panel).toContain(fn);
  expect(panel).toMatch(/getPreference<unknown>\(PICK_PREF\)/);
  expect(panel).toContain("channel.setSession?.(pickSession(pick))");
  // The full-width switch is gone (owner, 2026-12-08).
  expect(panel).not.toContain("SessionSwitch");
  const picker = read("SessionPicker.tsx");
  for (const fn of ["liveSession(", "GAINERS_PICK_SHORT[pick]", "GAINERS_PICKS.map", "onRequestClose={close}", "springOpen(true, reducedMotion)"]) expect(picker).toContain(fn);
  // The cell is the sort track's look, 32 dp drawn + 3 dp track padding + 4 dp hit slop (46 dp);
  // each popover row 44 dp; picked = raised (no accent fill), the live dot good-green.
  expect(picker).toMatch(/hitSlop=\{4\}/);
  expect(picker).toMatch(/item: \{[^}]*minHeight: 44/);
  expect(picker).toMatch(/itemOn: \{ backgroundColor: UI\.raised \}/);
  expect(picker).toMatch(/liveDot: \{[^}]*backgroundColor: UI\.good/);
  expect(picker).not.toMatch(/(itemOn|cellOn|cell|item): \{[^}]*UI\.accent/);
});

test("a picked session's frames fold into the state the card reads", () => {
  const picked = { ...EMPTY_MOVERS, pick: "pre" as const };
  const { state } = applyMoversMessage(picked, { type: "movers.session.snapshot", t: 1, session: "pre", date: "2026-12-02", state: "live", range: "04:00\u201309:30", gainers: ["A"], rows: [row("A", 33, 1_200_000)] });
  const v = gainersView(state, "pre");
  expect(v.rows.map((r) => r.symbol)).toEqual(["A"]);
  expect(v.shortCaption).toBe("Pre \u00b7 04:00\u201309:30 ET \u00b7 % in session");
  expect(moversCount({ ...state, session: { ...state.session!, gainers: [] } }, "gainers")).toBe(1);
});
