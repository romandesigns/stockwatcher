// The phone's replay controls: the web's workflow (owner, 2026-12-28), a slim player and one sheet.
// chart-native's ReplayPlayer cannot load under bun (React Native), so what it shows, hands over and
// how big its targets are is checked through its source and the screen's.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const player = readFileSync(join(import.meta.dir, "../../../packages/chart-native/src/ReplayPlayer.tsx"), "utf8");
const days = readFileSync(join(import.meta.dir, "../../../packages/chart-native/src/ReplayDaySheet.tsx"), "utf8");
const screen = readFileSync(join(import.meta.dir, "screens/ChartScreen.tsx"), "utf8");
const web = readFileSync(join(import.meta.dir, "../../../packages/chart-web/src/ReplayPlayer.tsx"), "utf8");
const row = player.slice(player.indexOf("export function ReplayPlayer"), player.indexOf("<Sheet open={open}"));
const sheet = player.slice(player.indexOf("function Controls("), player.indexOf("const s = themed("));

test("the header has the day, play and stop, and no progress; stopped, play opens the sheet", () => {
  expect(row).toContain('stopped ? "Set up practice" : playing ? "Pause replay" : "Play replay"');
  expect(row).toContain("onPress={stopped ? () => onOpenChange(true) : p.onPlayPause}");
  expect(row).toContain('accessibilityLabel="Stop practice"');
  expect(player).not.toContain("ProgressLine");
  // 36 dp with 4 of hit slop all round: 44.
  expect(player).toMatch(/round: \{ width: 36, height: 36,/);
  expect(player).toContain("const HIT = 4;");
  expect(row.match(/hitSlop=\{HIT\}/g)).toHaveLength(3);
  // In the page's header, so the chart has its height.
  expect(screen.indexOf("<PracticeReplay")).toBeLessThan(screen.indexOf("<View style={styles.body}>"));
});

test("the sheet holds everything the web's dialog does, ending in Start while stopped", () => {
  for (const text of ['label: "04:00"', 'label: "09:30 open"', "label: `Previous alert${any}`", "label: `Next alert${any}`", "`Start at ${clock"]) {
    expect(player).toContain(text);
    expect(web).toContain(text);
  }
  expect(sheet).toContain("<Scrubber");
  expect(sheet).toContain('accessibilityLabel="Replay speed"');
  expect(sheet).toContain("onPress={p.onDayPress}");
  expect(sheet).toContain("onPress={p.onTickerPress}");
  // Start is under the scroll, so a short screen never hides it.
  expect(player).toMatch(/<\/ScrollView>\n[^\n]*\n\s*\{stopped && \(\n[^\n]*\n\s*<Pressable/);
  expect(player).toContain('title={stopped ? "Set up practice" : "Replay"}');
  // Every target is 44 dp or more (the speeds: 38 and 4 of hit slop above and below).
  expect(player).toMatch(/control: \{ height: 44,/);
  expect(player).toMatch(/chip: \{ height: 44,/);
  expect(player).toMatch(/start: \{ marginTop: 14, height: 48,/);
});

test("this stock or the whole market is chosen with the day, only on a server that has the choice", () => {
  expect(days).toContain("{scope && onScopeChange && (");
  expect(screen).toContain('feed.control({ action: "scope", value })');
});

test("Stop pauses a playing replay only; the ticker and day sheets give way to the replay sheet again", () => {
  expect(screen).toContain("if (playState.playing) playState.press();\n        setStopped(true);");
  expect(screen).toContain('if (away === "picking" && !picking) {');
  expect(screen).toContain("onTickerPress={handOff(onTickerPress)}");
  expect(screen).toContain("onDayPress={onDayPress && handOff(onDayPress)}");
});

test("the header says neither Practice nor how many charts on a phone (owner, 2026-12-28)", () => {
  expect(screen).not.toContain(">Practice</Text>");
  expect(screen).toContain("const countButton = panelsBeside && (");
  // The connection being down is said on the day button.
  expect(screen).toContain("offline={offline ? status : null}");
});
