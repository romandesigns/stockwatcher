import { describe, expect, test } from "bun:test";
import { daySlotCount } from "./chartSettings.ts";
import { describeSlot, intervalEnd } from "./inspect.ts";
import { computeChartModel, layoutChart, type ChartState } from "./layout.ts";
import { buildSlots, calendarTicks, defaultViewport, type IndexScale } from "./scale.ts";
import { DEFAULT_CHART_THEME } from "./theme.ts";
import { applyIncrement, applySnapshot } from "./store.ts";
import { etToUtc } from "./time.ts";
import { fixtureCandles, fixtureSnapshot } from "./testFixture.ts";
import { isDailyTimeframe, TIMEFRAME_MS, TIMEFRAMES, type Candle, type Timeframe } from "./types.ts";

// 10s and 1h (2026-11-22). The server builds them (crates/chart-engine/src/timeframe.rs);
// these pin what the clients assume about them.

describe("timeframes", () => {
  test("the list, finest first, and the nominal lengths", () => {
    expect(TIMEFRAMES).toEqual(["10s", "15s", "30s", "1m", "5m", "1h", "1d", "1w"]);
    expect(TIMEFRAME_MS["10s"]).toBe(10_000);
    expect(TIMEFRAME_MS["1h"]).toBe(3_600_000);
    expect(TIMEFRAME_MS["1d"]).toBe(86_400_000);
    expect(TIMEFRAMES.filter(isDailyTimeframe)).toEqual(["1d", "1w"]);
  });

  test("a 1h candle ends on the hour, except the 09:00 one at the open", () => {
    // Both sides of the 2026-11-01 DST change.
    for (const [y, m, d] of [[2026, 10, 30], [2026, 11, 2]] as const) {
      const at = (h: number, min = 0) => etToUtc(y, m, d, h, min);
      expect(intervalEnd(at(8), "1h")).toBe(at(9));
      expect(intervalEnd(at(9), "1h")).toBe(at(9, 30));
      expect(intervalEnd(at(9, 30), "1h")).toBe(at(10));
      expect(intervalEnd(at(10), "1h")).toBe(at(11));
      expect(intervalEnd(at(9), "5m")).toBe(at(9, 5));
      expect(intervalEnd(at(9, 0), "10s")).toBe(at(9) + 10_000);
    }
  });

  test("the inspector labels the clipped hour", () => {
    const t = etToUtc(2026, 10, 15, 9, 0);
    const c: Candle = { t, o: 1, h: 2, l: 0.5, c: 1.5, v: 10, n: 1, final: true };
    expect(describeSlot({ kind: "candle", t, candle: c }, "1h").timeLabel).toBe("09:00:00 – 09:30:00");
    const s = describeSlot({ kind: "candle", t: t + 10_000, candle: { ...c, t: t + 10_000 } }, "10s");
    expect(s.timeLabel).toBe("09:00:10 – 09:00:20");
    expect(s.time).toBe("09:00:10");
  });

  for (const tf of ["10s", "1h"] as const satisfies readonly Timeframe[]) {
    test(`${tf}: snapshot, increment and model`, () => {
      let series = applySnapshot(undefined, fixtureSnapshot(tf, 12, [4]));
      expect(series.timeframe).toBe(tf);
      const last = series.candles[series.candles.length - 1]!;
      const next = { ...last, t: last.t + TIMEFRAME_MS[tf], final: false };
      series = applyIncrement(series, { type: "chart.update", symbol: "SMPL", timeframe: tf, session: "2026-10-15/regular", candle: next, profileBin: 0.01, profile: [] });
      expect(series.candles.length).toBe(12);
      const { candles, gaps } = fixtureCandles(12, tf);
      const slots = buildSlots(candles, gaps);
      const state: ChartState = { timeframe: tf, candles, gaps, slots, profile: null, inspectT: null, pointer: null };
      const model = computeChartModel(state, defaultViewport(slots.length), { width: 800, height: 400 });
      expect(model.timeframeMs).toBe(TIMEFRAME_MS[tf]);
      expect(model.price).not.toBeNull();
    });
  }

  // 1d and 1w (2026-12-05): one bar per date / week at its 09:30 ET open, built on the server
  // (crates/server/src/daily_chart.rs), every bar a regular session.
  describe("1d and 1w", () => {
    // Weekdays from 2026-06-01 to 2026-12-04 at 09:30 ET (DST on both sides of 11-01).
    const days: Candle[] = [];
    for (let t = Date.UTC(2026, 5, 1); t <= Date.UTC(2026, 11, 4); t += 86_400_000) {
      const d = new Date(t);
      if (d.getUTCDay() === 0 || d.getUTCDay() === 6) continue;
      const open = etToUtc(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), 9, 30);
      days.push({ t: open, o: 2, h: 2.5, l: 1.5, c: 2.2, v: 1000, n: 10, final: true });
    }
    days[days.length - 1] = { ...days[days.length - 1]!, final: false };
    // Every slot on screen, `bs` px apart.
    const scaleOf = (n: number, bs: number): IndexScale => ({ edge: n, barSpacing: bs, plotRight: n * bs, plotLeft: 0, from: 0, to: n - 1 });
    const state = (tf: Timeframe, extendedHours: boolean): ChartState => ({ timeframe: tf, candles: days, gaps: [], profile: null, inspectT: null, pointer: null, extendedHours, sessions: [] });

    test("every bar shows with extended hours off, and none is shaded or broken", () => {
      const vp = { ...defaultViewport(3), anchorT: null };
      const on = computeChartModel(state("1d", true), vp, { width: 900, height: 400 });
      const off = computeChartModel(state("1d", false), vp, { width: 900, height: 400 });
      expect(off.slots.length).toBe(days.length);
      expect(on.slots.length).toBe(days.length);
      const list = layoutChart(off, { ...state("1d", false), chartStyle: { sessionBreaks: true, sessionShading: true } }, DEFAULT_CHART_THEME, { width: 900, height: 400 });
      expect(list.filter((d) => d.kind === "line" && d.layer === "grid" && d.dash?.[0] === 4)).toEqual([]);
      expect(list.filter((d) => d.kind === "rect" && d.layer === "background")).toEqual([]);
    });

    test("the axis is labelled by month, and by year in January", () => {
      const slots = buildSlots(days, []);
      const ticks = calendarTicks(slots, scaleOf(slots.length, 6), 21, 64);
      expect(ticks.map((t) => t.label)).toEqual(["Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]);
      // Crowded: a label per quarter.
      const sparse = calendarTicks(slots, scaleOf(slots.length, 2), 21, 64);
      expect(sparse.map((t) => t.label)).toEqual(["Jul", "Oct"]);
      const jan = [...days.slice(0, -4), { ...days[0]!, t: etToUtc(2027, 1, 4, 9, 30) }];
      const s2 = buildSlots(jan, []);
      expect(calendarTicks(s2, scaleOf(s2.length, 6), 21, 64).at(-1)!.label).toBe("2027");
    });

    test("the inspector names the date, not a clock", () => {
      const c = days[days.length - 1]!;
      const d = describeSlot({ kind: "candle", t: c.t, candle: c }, "1d");
      expect(d.timeLabel).toBe("Fri 4 Dec '26");
      expect(d.time).toBe("4 Dec '26");
      expect(d.forming).toBe(true);
      expect(describeSlot({ kind: "candle", t: c.t, candle: c }, "1w").timeLabel).toBe("Week of 4 Dec '26");
    });

    test("100 % is about six months of days and a year of weeks", () => {
      const slots = buildSlots(days, []);
      expect(daySlotCount(slots, "1d", true)).toBe(126);
      expect(daySlotCount(slots.slice(0, 40), "1d", false)).toBe(40);
      expect(daySlotCount(slots, "1w", true)).toBe(52);
    });
  });
});
