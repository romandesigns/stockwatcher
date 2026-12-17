import { describe, expect, test } from "bun:test";
import { createServerClock } from "./serverClock.ts";

describe("the server's clock for a panel's timers", () => {
  test("turns over once a second, follows a seek back, and is null without a server clock", () => {
    const c = createServerClock();
    expect([c.apply(5_000, true), c.shown()]).toEqual([false, null]);
    c.setAvailable(true);
    expect([c.apply(5_000, true), c.apply(5_900, true), c.apply(6_000, true), c.shown()]).toEqual([true, false, true, 6_000]);
    expect([c.apply(2_000, true), c.shown()]).toEqual([true, 2_000]);
    expect(c.apply(Number.NaN, true)).toBe(false);
    // Nothing on screen needs it: the time is kept for the next render.
    expect([c.apply(9_000, false), c.shown()]).toEqual([false, 2_000]);
    c.sync();
    expect(c.shown()).toBe(9_000);
    expect([c.setAvailable(false), c.shown()]).toEqual([true, null]);
  });
});
