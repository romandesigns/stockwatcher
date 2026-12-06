import { expect, test } from "bun:test";
import { createHoverCard } from "./hoverCard.ts";

/** A fake clock: `tick(ms)` runs what is due. */
function harness() {
  let now = 0;
  let jobs: { at: number; fn: () => void; id: number }[] = [];
  let next = 0;
  const states: boolean[] = [];
  const hc = createHoverCard({
    set: (o) => states.push(o),
    openMs: 300,
    closeMs: 160,
    schedule: (fn, ms) => {
      const id = ++next;
      jobs.push({ at: now + ms, fn, id });
      return id;
    },
    cancel: (id) => {
      jobs = jobs.filter((j) => j.id !== id);
    },
  });
  const tick = (ms: number) => {
    now += ms;
    for (const j of jobs.filter((j) => j.at <= now)) {
      jobs = jobs.filter((x) => x !== j);
      j.fn();
    }
  };
  return { hc, tick, states };
}

test("hover opens after the rest time; leaving closes after the linger", () => {
  const { hc, tick } = harness();
  hc.enter();
  tick(299);
  expect(hc.open).toBe(false);
  tick(1);
  expect(hc.open).toBe(true);
  hc.leave();
  tick(159);
  expect(hc.open).toBe(true);
  tick(1);
  expect(hc.open).toBe(false);
});

test("a pointer that jumps away without a leave still closes the card (the stuck card, 2026-12-06)", () => {
  const { hc, tick } = harness();
  hc.enter();
  tick(300);
  // No leave event: the next move lands outside the ticker and the card.
  hc.move(false);
  tick(160);
  expect(hc.open).toBe(false);
});

test("moving onto the card or back to the ticker keeps it open", () => {
  const { hc, tick } = harness();
  hc.enter();
  tick(300);
  hc.leave();
  tick(100);
  hc.move(true);
  tick(1000);
  expect(hc.open).toBe(true);
});

test("a scroll closes a hover card at once", () => {
  const { hc, tick } = harness();
  hc.enter();
  tick(300);
  hc.scroll();
  expect(hc.open).toBe(false);
});

test("passing over the ticker without resting opens nothing", () => {
  const { hc, tick, states } = harness();
  hc.enter();
  tick(100);
  hc.leave();
  tick(1000);
  expect(states).toEqual([]);
});

test("a focus card ignores the pointer and scrolls, and closes on blur", () => {
  const { hc, tick } = harness();
  hc.focus();
  expect(hc.open).toBe(true);
  hc.move(false);
  hc.scroll();
  tick(1000);
  expect(hc.open).toBe(true);
  hc.blur();
  tick(160);
  expect(hc.open).toBe(false);
});

test("two rows' cards never pile up: each closes once the pointer is elsewhere", () => {
  const a = harness();
  const b = harness();
  a.hc.enter();
  a.tick(300);
  // The pointer jumps straight to row B's ticker: A sees only a move outside it.
  a.hc.move(false);
  b.hc.enter();
  a.tick(300);
  b.tick(300);
  expect([a.hc.open, b.hc.open]).toEqual([false, true]);
});
