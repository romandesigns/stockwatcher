import { describe, expect, test } from "bun:test";
import { createDetachStore, detachedKey, parseDetached, parseWindowMessage, PING_MS, STALE_MS, withDetached, withoutDetached, type ChartView, type WindowChannel, type WindowMessage } from "./chartWindows.ts";
import { chartWindowName, chartWindowUrl, fitWindow, parsePopout } from "./chartWindowOpen.ts";
import { outsideViewport } from "./useDragOut.ts";

// Dashboard charts in their own windows (owner, 2026-12-21). The rules: which slots are out is this
// device's own and survives a reload; a window's goodbye, Bring back and a window that stopped
// answering all put the chart back; a chart is never stranded as a placeholder.

function memoryStorage(initial: Record<string, string> = {}) {
  const data = new Map(Object.entries(initial));
  return { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), data };
}

/** Two ends of one channel: what the dashboard posts, and a way to deliver a window's message to it. */
function fakeChannel() {
  const posted: WindowMessage[] = [];
  let listener: ((m: WindowMessage) => void) | null = null;
  const channel: WindowChannel = {
    post: (m) => void posted.push(m),
    listen: (cb) => {
      listener = cb;
      return () => (listener = null);
    },
  };
  return { channel, posted, deliver: (m: WindowMessage) => listener?.(m) };
}

function setup(initial: Record<string, string> = {}) {
  let t = 1_000_000;
  const storage = memoryStorage(initial);
  const ch = fakeChannel();
  const returned: Array<[number, Partial<ChartView>]> = [];
  const closedWindows: number[] = [];
  const store = createDetachStore("dashboard", {
    storage,
    channel: ch.channel,
    now: () => t,
    onReturn: (slot, view) => void returned.push([slot, view]),
    closeWindow: (slot) => void closedWindows.push(slot),
  });
  return { store, storage, ch, returned, closedWindows, advance: (ms: number) => (t += ms) };
}

describe("the stored list", () => {
  test("keeps whole slots 0–3, once each, in order; anything else reads as none", () => {
    expect(parseDetached("[3,1,1,9,-1,2.5,\"2\"]")).toEqual([1, 3]);
    expect(parseDetached("not json")).toEqual([]);
    expect(parseDetached(null)).toEqual([]);
    expect(parseDetached({ 0: 1 })).toEqual([]);
    expect(withDetached([2], 0)).toEqual([0, 2]);
    expect(withDetached([2], 7)).toEqual([2]);
    expect(withoutDetached([0, 2], 2)).toEqual([0]);
  });

  test("lives beside the cells' own layout keys, per panel", () => {
    expect(detachedKey("dashboard")).toBe("sw-dash:detached");
    expect(detachedKey("practice")).toBe("sw-practice:detached");
  });
});

describe("detach and return", () => {
  test("a detached slot is stored, and survives a reload of the dashboard", () => {
    const a = setup();
    a.store.detach(1);
    expect(a.store.get()).toEqual([1]);
    expect(a.storage.data.get("sw-dash:detached")).toBe("[1]");
    const b = setup(Object.fromEntries(a.storage.data));
    expect(b.store.get()).toEqual([1]);
  });

  test("closing the window brings the chart back with the window's ticker and timeframe", () => {
    const s = setup();
    s.store.detach(2);
    s.ch.deliver({ t: "bye", kind: "dashboard", slot: 2, symbol: "TSLA", timeframe: "5m" });
    expect(s.store.get()).toEqual([]);
    expect(s.returned).toEqual([[2, { symbol: "TSLA", timeframe: "5m" }]]);
    expect(s.storage.data.get("sw-dash:detached")).toBe("[]");
  });

  test("Bring back returns the cell at once, asks the window to close, and still takes the window's last view", () => {
    const s = setup();
    s.store.detach(0);
    s.store.bringBack(0);
    expect(s.store.get()).toEqual([]);
    expect(s.ch.posted).toContainEqual({ t: "close", kind: "dashboard", slot: 0 });
    expect(s.closedWindows).toEqual([0]);
    s.ch.deliver({ t: "bye", kind: "dashboard", slot: 0, symbol: "AAL", timeframe: "1m" });
    expect(s.returned.map(([slot, v]) => [slot, v.symbol])).toEqual([[0, "AAL"]]);
    // A second goodbye (pagehide after the shell's report) changes nothing more.
    s.ch.deliver({ t: "bye", kind: "dashboard", slot: 0, symbol: "AAL" });
    expect(s.returned).toHaveLength(1);
  });

  test("an answer to a ping that crossed Bring back does not pull the chart out again", () => {
    const s = setup();
    s.store.detach(3);
    s.store.bringBack(3);
    s.ch.deliver({ t: "here", kind: "dashboard", slot: 3 });
    s.ch.deliver({ t: "here", kind: "dashboard", slot: 3, fresh: true });
    expect(s.store.get()).toEqual([]);
  });

  test("a window that reloads (goodbye, then a fresh hello) claims its slot again", () => {
    const s = setup();
    s.store.detach(1);
    s.ch.deliver({ t: "bye", kind: "dashboard", slot: 1, symbol: "AAL" });
    expect(s.store.get()).toEqual([]);
    s.ch.deliver({ t: "here", kind: "dashboard", slot: 1, fresh: true });
    expect(s.store.get()).toEqual([1]);
  });

  test("the other panel's messages are not this panel's", () => {
    const s = setup();
    s.store.detach(1);
    s.ch.deliver({ t: "bye", kind: "practice", slot: 1 });
    expect(s.store.get()).toEqual([1]);
  });
});

describe("liveness", () => {
  test("a window that stops answering pings gives its chart back; one that answers keeps it", () => {
    const s = setup();
    s.store.detach(0);
    s.store.detach(1);
    for (let i = 0; i < 5; i++) {
      s.advance(PING_MS);
      s.store.tick();
      s.ch.deliver({ t: "here", kind: "dashboard", slot: 1 });
    }
    expect(PING_MS * 5).toBeGreaterThan(STALE_MS);
    expect(s.store.get()).toEqual([1]);
    expect(s.ch.posted.filter((m) => m.t === "ping").length).toBeGreaterThan(0);
  });

  test("after a reload a window still open has STALE_MS to answer; a closed one is taken back", () => {
    const s = setup({ "sw-dash:detached": "[0,2]" });
    s.store.tick();
    s.advance(STALE_MS - 1);
    s.ch.deliver({ t: "here", kind: "dashboard", slot: 2 });
    s.store.tick();
    expect(s.store.get()).toEqual([0, 2]);
    s.advance(2);
    s.store.tick();
    expect(s.store.get()).toEqual([2]);
  });

  test("the shell's close report returns the chart without a view", () => {
    const s = setup();
    s.store.detach(2);
    s.store.closed(2);
    expect(s.store.get()).toEqual([]);
    expect(s.returned).toEqual([]);
  });
});

describe("messages from other windows", () => {
  test("are checked before use", () => {
    expect(parseWindowMessage({ t: "ping", kind: "dashboard" })).toEqual({ t: "ping", kind: "dashboard" });
    expect(parseWindowMessage({ t: "here", kind: "dashboard", slot: 9 })).toBeNull();
    expect(parseWindowMessage({ t: "bye", kind: "nope", slot: 1 })).toBeNull();
    expect(parseWindowMessage({ t: "bye", kind: "dashboard", slot: 1, symbol: "<img>", timeframe: 5 })).toEqual({ t: "bye", kind: "dashboard", slot: 1, symbol: undefined, timeframe: undefined });
    expect(parseWindowMessage("hello")).toBeNull();
  });
});

describe("the window itself", () => {
  test("one name per chart, so a second pop-out finds the first window", () => {
    expect(chartWindowName("dashboard", 2)).toBe("chart-dashboard-2");
  });

  test("its URL round-trips to the chart it shows; the desktop shell's injected values win", () => {
    const url = chartWindowUrl({ kind: "dashboard", slot: 1, symbol: "TSLA" }, "https://stockwatcher.wavystyle.io/#/alerts");
    expect(url).toBe("https://stockwatcher.wavystyle.io/?popout=chart&kind=dashboard&slot=1&symbol=TSLA");
    expect(parsePopout(new URL(url).search)).toEqual({ kind: "dashboard", slot: 1, symbol: "TSLA" });
    expect(parsePopout("?popout=chart&kind=dashboard&slot=1", { kind: "dashboard", slot: 3, symbol: "aal" })).toEqual({ kind: "dashboard", slot: 3, symbol: "AAL" });
    expect(parsePopout("")).toBeNull();
    expect(parsePopout("?popout=chart&kind=dashboard&slot=4")).toBeNull();
    expect(parsePopout("?popout=chart&kind=x&slot=1")).toBeNull();
  });

  test("opens at the cell's size, never below a usable chart or above the screen", () => {
    expect(fitWindow({ width: 300, height: 200 }, { width: 1920, height: 1040 })).toEqual({ width: 640, height: 420 });
    expect(fitWindow({ width: 3000, height: 2000 }, { width: 1920, height: 1040 })).toEqual({ width: 1920, height: 1040 });
    expect(fitWindow({ width: 900.4, height: 600.6 }, { width: 1920, height: 1040 })).toEqual({ width: 900, height: 601 });
  });

  test("a header drag pops out only when released outside the viewport", () => {
    expect(outsideViewport(10, 10, 800, 600)).toBe(false);
    expect(outsideViewport(-1, 10, 800, 600)).toBe(true);
    expect(outsideViewport(10, 600, 800, 600)).toBe(true);
    expect(outsideViewport(800, 0, 800, 600)).toBe(true);
  });
});
