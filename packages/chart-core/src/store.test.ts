import { describe, expect, test } from "bun:test";
import { applyIncrement, applySnapshot, ChartStore, frameScheduler } from "./store.ts";
import { fixtureSnapshot, T0 } from "./testFixture.ts";
import type { Candle, ChartGap, ChartRemove, ChartUpdate, ProfileRow } from "./types.ts";

const candle = (t: number, c: number, final: boolean, v = 100): Candle => ({ t, o: 3.2, h: Math.max(3.2, c), l: Math.min(3.2, c), c, v, n: 1, final });
const update = (c: Candle, profile: ProfileRow[] = [], session = "2026-10-15/regular", timeframe: ChartUpdate["timeframe"] = "1m"): ChartUpdate => ({
  type: "chart.update",
  symbol: "SMPL",
  timeframe,
  session,
  candle: c,
  profileBin: 0.01,
  profile,
});
const remove = (t: number, profile: ProfileRow[] = []): ChartRemove => ({ type: "chart.remove", symbol: "SMPL", timeframe: "1m", session: "2026-10-15/regular", t, profileBin: 0.01, profile });
const gapMsg = (t: number, end: number): ChartGap => ({
  type: "chart.gap",
  symbol: "SMPL",
  timeframe: "1m",
  session: "2026-10-15/regular",
  gap: { t, end, reason: "no_trades", v: 0, intervals: (end - t) / 60_000 },
  profileBin: 0.01,
  profile: [],
});

describe("snapshot and increments", () => {
  test("forming candle is upserted in place, finalized, then a newer one appends", () => {
    let s = applySnapshot(undefined, fixtureSnapshot("1m", 3, []));
    const formingT = s.candles[2]!.t;
    expect(s.candles[2]!.final).toBe(false);
    s = applyIncrement(s, update(candle(formingT, 3.25, false, 500)));
    expect(s.candles).toHaveLength(3);
    expect(s.candles[2]).toMatchObject({ c: 3.25, v: 500, final: false });
    s = applyIncrement(s, update(candle(formingT, 3.26, true, 600)));
    expect(s.candles).toHaveLength(3);
    expect(s.candles[2]).toMatchObject({ c: 3.26, final: true });
    s = applyIncrement(s, update(candle(formingT + 60_000, 3.27, false)));
    expect(s.candles).toHaveLength(4);
  });

  test("a revised older (final) candle replaces its own interval, never the forming one", () => {
    let s = applySnapshot(undefined, fixtureSnapshot("1m", 5, []));
    const forming = s.candles[4]!;
    s = applyIncrement(s, update(candle(s.candles[1]!.t, 3.0, true, 42)));
    expect(s.candles[1]).toMatchObject({ c: 3.0, v: 42 });
    expect(s.candles[4]).toEqual(forming);
    const ts = s.candles.map((c) => c.t);
    expect(ts).toEqual(ts.toSorted((a, b) => a - b));
  });

  test("chart.remove deletes the candle at t (a cancel emptied the interval)", () => {
    let s = applySnapshot(undefined, fixtureSnapshot("1m", 5, []));
    const t = s.candles[2]!.t;
    s = applyIncrement(s, remove(t, [{ p: 3.2, v: 5000 }]));
    expect(s.candles.some((c) => c.t === t)).toBe(false);
    expect(s.profile!.rows.find((r) => r.p === 3.2)!.v).toBe(5000);
  });

  test("a candle supersedes the gap covering it; a multi-interval gap is split around it", () => {
    let s = applySnapshot(undefined, fixtureSnapshot("1m", 3, []));
    const g0 = T0 + 3 * 60_000;
    s = applyIncrement(s, gapMsg(g0, g0 + 4 * 60_000));
    expect(s.gaps).toEqual([{ t: g0, end: g0 + 240_000, reason: "no_trades", v: 0, intervals: 4 }]);
    s = applyIncrement(s, update(candle(g0 + 60_000, 3.3, true)));
    expect(s.gaps).toEqual([
      { t: g0, end: g0 + 60_000, reason: "no_trades", v: 0, intervals: 1 },
      { t: g0 + 120_000, end: g0 + 240_000, reason: "no_trades", v: 0, intervals: 2 },
    ]);
    s = applyIncrement(s, update(candle(g0, 3.3, true)));
    expect(s.gaps.map((g) => g.t)).toEqual([g0 + 120_000]);
  });

  test("profile rows are absolute totals: replace, idempotent on re-send", () => {
    let s = applySnapshot(undefined, fixtureSnapshot());
    const last = s.candles.at(-1)!;
    const rows = [{ p: 3.21, v: 9000 }, { p: 3.23, v: 50 }];
    s = applyIncrement(s, update(last, rows));
    s = applyIncrement(s, update(last, rows));
    expect(s.profile!.rows.find((r) => r.p === 3.21)!.v).toBe(9000);
    expect(s.profile!.rows.map((r) => r.p)).toEqual([3.19, 3.2, 3.21, 3.22, 3.23, 3.24]);
    // Float noise maps to the same bin.
    s = applyIncrement(s, update(last, [{ p: 3.2199999999, v: 900 }]));
    expect(s.profile!.rows.filter((r) => Math.abs(r.p - 3.22) < 1e-6)).toEqual([{ p: 3.22, v: 900 }]);
  });

  test("rows for an older session are ignored; a newer session starts a fresh profile", () => {
    let s = applySnapshot(undefined, fixtureSnapshot());
    const last = s.candles.at(-1)!;
    s = applyIncrement(s, update(last, [{ p: 3.5, v: 1 }], "2026-10-15/pre"));
    expect(s.profile!.anchor).toBe("2026-10-15/regular");
    expect(s.profile!.rows.some((r) => r.p === 3.5)).toBe(false);
    const after = Date.UTC(2026, 9, 15, 20, 0, 0);
    const figures = { total: 100, poc: 3.3, valueArea: { low: 3.3, high: 3.3, v: 100 } };
    s = applyIncrement(s, { ...update(candle(after, 3.3, false), [{ p: 3.3, v: 100 }], "2026-10-15/after"), ...figures });
    expect(s.profile).toMatchObject({ anchor: "2026-10-15/after", rows: [{ p: 3.3, v: 100 }], ...figures });
    expect(s.session!.id).toBe("2026-10-15/after");
  });

  test("a snapshot is authoritative and keeps the server's derived profile fields", () => {
    const snap = fixtureSnapshot();
    const s = applySnapshot(undefined, snap);
    expect(s.profile!.valueArea).toEqual(snap.profile!.valueArea);
    expect(s.quality).toEqual(snap.quality);
  });

  test("an increment carrying the server's figures is taken as sent; rows still merge", () => {
    let s = applySnapshot(undefined, fixtureSnapshot());
    const last = s.candles.at(-1)!;
    // Deliberately not what the rows would give: the client must not recompute them.
    const figures = { total: 123, poc: 3.19, valueArea: { low: 3.19, high: 3.24, v: 100 } };
    s = applyIncrement(s, { ...update(last, [{ p: 3.21, v: 9000 }]), ...figures });
    expect(s.profile!.rows.find((r) => r.p === 3.21)!.v).toBe(9000);
    expect(s.profile).toMatchObject(figures);
    // Cancels emptied the profile: null POC and value area, sent as such.
    s = applyIncrement(s, { ...update(last, [{ p: 3.21, v: 0 }]), total: 0, poc: null, valueArea: null });
    expect(s.profile).toMatchObject({ total: 0, poc: null, valueArea: null });
  });

  test("the figures are never recomputed here: a frame without them keeps the held ones, a new session starts empty", () => {
    let s = applySnapshot(undefined, fixtureSnapshot());
    const held = { total: s.profile!.total, poc: s.profile!.poc, valueArea: s.profile!.valueArea };
    const last = s.candles.at(-1)!;
    s = applyIncrement(s, update(last, [{ p: 3.21, v: 9000 }]));
    expect(s.profile!.rows.find((r) => r.p === 3.21)!.v).toBe(9000);
    expect(s.profile).toMatchObject(held);
    const figures = { total: 9100, poc: 3.21, valueArea: { low: 3.21, high: 3.21, v: 9000 } };
    s = applyIncrement(s, { ...update(last, [{ p: 3.21, v: 9000 }]), ...figures });
    expect(s.profile).toMatchObject(figures);
    const after = Date.UTC(2026, 9, 15, 20, 0, 0);
    s = applyIncrement(s, update(candle(after, 3.3, false), [], "2026-10-15/after"));
    s = applyIncrement(s, update(candle(after, 3.3, false), [{ p: 3.3, v: 100 }], "2026-10-15/after"));
    expect(s.profile).toEqual({ bin: 0.01, anchor: "2026-10-15/after", rows: [{ p: 3.3, v: 100 }], total: 0, poc: null, valueArea: null });
  });

  test("ring buffer drops the oldest candles and their gaps", () => {
    const s = applySnapshot(undefined, fixtureSnapshot("1m", 20, [2, 15]), { maxCandles: 10 });
    expect(s.candles).toHaveLength(10);
    expect(s.gaps).toHaveLength(1);
  });
});

describe("ChartStore", () => {
  test("timeframes are separate series; switching never mixes them", () => {
    const store = new ChartStore();
    store.applySnapshot(fixtureSnapshot("1m", 10));
    store.applySnapshot(fixtureSnapshot("15s", 40));
    const oneMin = store.getSeries("SMPL", "1m")!;
    expect(store.applyIncrement(update(candle(T0 + 40 * 15_000, 3.5, false), [], "2026-10-15/regular", "15s"))).toBe(true);
    expect(store.getSeries("SMPL", "1m")).toBe(oneMin);
    expect(store.getSeries("SMPL", "15s")!.candles.at(-1)!.c).toBe(3.5);
  });

  test("increments without a snapshot are dropped; the clock is store-wide", () => {
    const store = new ChartStore();
    expect(store.applyIncrement(update(candle(T0, 3, false), [], "2026-10-15/regular", "5m"))).toBe(false);
    expect(store.getSeries("SMPL", "5m")).toBeUndefined();
    store.applyClock({ mode: "replay", now: 1, speed: 2, playing: false });
    expect(store.getClock()).toEqual({ mode: "replay", now: 1, speed: 2, playing: false });
  });

  test("a clock without the replay's mode (a snapshot's) keeps the last one named", () => {
    const store = new ChartStore();
    store.applyClock({ mode: "replay", now: 1, speed: 2, playing: false, scope: "chart" });
    store.applyClock({ mode: "replay", now: 2, speed: 2, playing: true });
    expect(store.getClock()).toEqual({ mode: "replay", now: 2, speed: 2, playing: true, scope: "chart" });
    store.applySnapshot(fixtureSnapshot());
    expect(store.getClock()?.scope).toBe("chart");
    store.applyClock({ mode: "replay", now: 3, speed: 2, playing: true, scope: "market" });
    expect(store.getClock()?.scope).toBe("market");
  });

  test("listeners fire on change and can unsubscribe", () => {
    const store = new ChartStore();
    let calls = 0;
    const off = store.subscribe(() => calls++);
    store.applySnapshot(fixtureSnapshot());
    off();
    store.applySnapshot(fixtureSnapshot());
    expect(calls).toBe(1);
  });
});

describe("ChartStore notifications", () => {
  // A hand-driven scheduler: `tick()` is the next display frame.
  function frames() {
    let queued: (() => void) | null = null;
    let scheduled = 0;
    return {
      schedule: (flush: () => void) => {
        scheduled++;
        queued = flush;
        return () => {
          queued = null;
        };
      },
      tick: () => {
        const f = queued;
        queued = null;
        f?.();
      },
      get scheduled() {
        return scheduled;
      },
    };
  }

  test("a candle, its indicator values and its levels in one frame notify once, with all three applied", () => {
    const f = frames();
    const store = new ChartStore({ schedule: f.schedule });
    let seen: { candles: number; indicators: boolean; levels: boolean }[] = [];
    store.subscribe(() => seen.push({ candles: store.getSeries("SMPL", "1m")?.candles.length ?? 0, indicators: !!store.getIndicators("SMPL", "1m", false), levels: !!store.getLevels("SMPL", "1m") }));
    store.applySnapshot(fixtureSnapshot("1m", 3, []));
    store.applyIndicators({ type: "chart.indicators", symbol: "SMPL", timeframe: "1m", rth: false, t: [], studies: [] });
    store.applyLevels({ type: "chart.levels", symbol: "SMPL", timeframe: "1m", day: null, pmHigh: null, pmLow: null, hod: null, lod: null, open: null, prevClose: null, openingRanges: [] });
    expect(seen).toEqual([]);
    f.tick();
    expect(seen).toEqual([{ candles: 3, indicators: true, levels: true }]);
    expect(f.scheduled).toBe(1);
    // The next change schedules again; a quiet frame notifies nobody.
    seen = [];
    f.tick();
    store.applyIncrement(update(candle(T0 + 3 * 60_000, 3.3, false)));
    f.tick();
    expect(seen).toEqual([{ candles: 4, indicators: true, levels: true }]);
  });

  test("flush notifies at once, dispose cancels, and no scheduler means every change notifies", () => {
    const f = frames();
    const store = new ChartStore({ schedule: f.schedule });
    let n = 0;
    store.subscribe(() => n++);
    store.applySnapshot(fixtureSnapshot("1m", 3, []));
    store.flush();
    expect(n).toBe(1);
    f.tick();
    expect(n).toBe(1);
    store.applyClock({ mode: "replay", now: T0, speed: 1, playing: true });
    store.dispose();
    f.tick();
    expect(n).toBe(1);
    // A scheduler that runs the flush inline leaves nothing pending.
    const inline = new ChartStore({ schedule: (flush) => (flush(), () => {}) });
    let m = 0;
    inline.subscribe(() => m++);
    inline.applySnapshot(fixtureSnapshot("1m", 3, []));
    inline.applySnapshot(fixtureSnapshot("1m", 3, []));
    expect(m).toBe(2);
    const plain = new ChartStore();
    let k = 0;
    plain.subscribe(() => k++);
    plain.applySnapshot(fixtureSnapshot("1m", 3, []));
    plain.applyClock({ mode: "replay", now: T0, speed: 1, playing: true });
    expect(k).toBe(2);
  });
});

describe("frameScheduler", () => {
  // A browser page whose animation frames never come: hidden after the frame was asked for.
  test("a page hidden while a frame is pending still flushes, on the backstop timer, once", async () => {
    const g = globalThis as Record<string, unknown>;
    const saved = { raf: g.requestAnimationFrame, caf: g.cancelAnimationFrame, doc: g.document };
    const frames = new Map<number, () => void>();
    let next = 1;
    g.requestAnimationFrame = (cb: () => void) => (frames.set(next, cb), next++);
    g.cancelAnimationFrame = (id: number) => frames.delete(id);
    g.document = { visibilityState: "visible" };
    try {
      const store = new ChartStore({ schedule: frameScheduler });
      let n = 0;
      store.subscribe(() => n++);
      store.applySnapshot(fixtureSnapshot("1m", 3, []));
      g.document = { visibilityState: "hidden" };
      await Bun.sleep(300);
      expect(n).toBe(1);
      // The timer won the race and cancelled the frame: it never runs a second flush.
      expect(frames.size).toBe(0);
      // A visible page's frame wins instead, and the timer it cancels never flushes again.
      g.document = { visibilityState: "visible" };
      store.applyClock({ mode: "replay", now: T0, speed: 1, playing: true });
      for (const [, cb] of frames) cb();
      expect(n).toBe(2);
      await Bun.sleep(300);
      expect(n).toBe(2);
    } finally {
      g.requestAnimationFrame = saved.raf;
      g.cancelAnimationFrame = saved.caf;
      g.document = saved.doc;
    }
  });
});
