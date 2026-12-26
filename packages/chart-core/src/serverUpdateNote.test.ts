import { expect, test } from "bun:test";
import { DEFAULT_LAYERS, serverUpdateNote, type ChartLayers } from "./levels.ts";
import { createServerIndicators, serverAnswer } from "./serverIndicators.ts";

const off: ChartLayers = { ...DEFAULT_LAYERS, premarket: false, dayRange: false, open: false, openingRange: false, prevHigh: false, prevClose: false, autoZones: false };
const none = { indicators: false, levels: false, zones: false };

test("nothing missing (or the answer still on its way): no note", () => {
  expect(serverUpdateNote(none, { ...DEFAULT_LAYERS, autoZones: true })).toBeNull();
});

test("a missing feature is named only while a layer needs it", () => {
  expect(serverUpdateNote({ ...none, levels: true }, DEFAULT_LAYERS)).toBe("Levels need a server update");
  expect(serverUpdateNote({ ...none, levels: true }, off)).toBeNull();
  expect(serverUpdateNote({ ...none, zones: true }, DEFAULT_LAYERS)).toBeNull();
  expect(serverUpdateNote({ ...none, zones: true }, { ...off, autoZones: true })).toBe("Levels need a server update");
});

test("indicators and levels missing share one line", () => {
  expect(serverUpdateNote({ ...none, indicators: true }, off)).toBe("Indicators need a server update");
  expect(serverUpdateNote({ indicators: true, levels: true, zones: true }, DEFAULT_LAYERS)).toBe("Indicators and levels need a server update");
});

test("a connection's life: quiet before the welcome, quiet while waiting, a note only for a server without the feature", () => {
  const si = createServerIndicators(() => {}, () => true);
  const levels = () => serverAnswer<object>(si.channel.levels(), si.channel.known(), undefined);
  const note = () => serverUpdateNote({ indicators: false, levels: levels() === undefined, zones: serverAnswer(si.channel.zones(), si.channel.known(), null) === undefined }, { ...DEFAULT_LAYERS, autoZones: true });
  // Before any welcome: not known, so no note.
  expect(levels()).toBeNull();
  expect(note()).toBeNull();
  // A server with every feature, its answer still on the way.
  si.setAvailable(true);
  si.setContext(true, true);
  expect(levels()).toBeNull();
  expect(note()).toBeNull();
  expect(serverAnswer(si.channel.levels(), si.channel.known(), { a: 1 })).toEqual({ a: 1 });
  // A reconnect to a server without them.
  si.setAvailable(false);
  si.setContext(false, false);
  expect(levels()).toBeUndefined();
  expect(note()).toBe("Levels need a server update");
});
