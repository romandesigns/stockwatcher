import { describe, expect, test } from "bun:test";
import { createSelectedChart, type SelectedChartData } from "./selectedChart.ts";

describe("selectedChart", () => {
  test("listeners run when what the selected chart shows changes, not on a repeat", () => {
    const store = createSelectedChart();
    let calls = 0;
    const off = store.subscribe(() => calls++);
    expect(store.get()).toBeNull();
    const data: SelectedChartData = { symbol: "AAL", series: undefined, tape: [], clock: null };
    store.set(data);
    store.set({ ...data });
    expect(calls).toBe(1);
    store.set({ ...data, symbol: "TSLA" });
    expect(calls).toBe(2);
    expect(store.get()?.symbol).toBe("TSLA");
    off();
    store.set({ ...data, tape: [] });
    expect(calls).toBe(2);
  });
});
