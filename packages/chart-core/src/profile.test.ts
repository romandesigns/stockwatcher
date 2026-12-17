import { describe, expect, test } from "bun:test";
import { binPrice, canonicalRows, mergeRows } from "./profile.ts";
import type { ProfileRow } from "./types.ts";

/**
 * The merge as it was until 2026-12-17: a Map of every row, the touched bins over it, then a
 * whole normalize and sort, on every print. Kept as the oracle the in-place merge must equal.
 */
function rebuildAndSort(held: readonly ProfileRow[], touched: readonly ProfileRow[], bin: number): ProfileRow[] {
  const byKey = new Map<number, ProfileRow>();
  for (const r of held) byKey.set(Math.round(r.p / bin), r);
  for (const r of touched) byKey.set(Math.round(r.p / bin), { p: r.p, v: r.v });
  const volumes = new Map<number, number>();
  for (const r of byKey.values()) {
    if (r.v <= 0) continue;
    const k = Math.round(r.p / bin);
    volumes.set(k, (volumes.get(k) ?? 0) + r.v);
  }
  return [...volumes.entries()].sort((a, b) => a[0] - b[0]).map(([k, v]) => ({ p: binPrice(k, bin), v }));
}

/** mulberry32, as in the fixture generators: the same cases on every machine. */
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

describe("profile rows", () => {
  test("a touched bin replaces, a zero total removes, float noise maps to one bin, order holds", () => {
    const rows = [{ p: 3.1, v: 5 }, { p: 3.2, v: 9 }];
    mergeRows(rows, [{ p: 3.1999999999, v: 2 }, { p: 3.15, v: 7 }, { p: 3.1, v: 0 }, { p: 3.3, v: 0 }, { p: 3.05, v: 1 }], 0.01);
    expect(rows).toEqual([{ p: 3.05, v: 1 }, { p: 3.15, v: 7 }, { p: 3.2, v: 2 }]);
  });

  test("canonical snapshot rows are copied as sent; anything else is put in order", () => {
    const sent = [{ p: 3.18, v: 100 }, { p: 3.19, v: 300 }];
    const copy = canonicalRows(sent, 0.01);
    expect(copy).toEqual(sent);
    expect(copy).not.toBe(sent);
    expect(canonicalRows([{ p: 3.2, v: 4 }, { p: 3.1, v: 1 }, { p: 3.15, v: 0 }], 0.01)).toEqual([{ p: 3.1, v: 1 }, { p: 3.2, v: 4 }]);
  });

  test("the in-place merge equals the old rebuild-and-sort after every one of 12,000 random increments", () => {
    let seed = 1;
    for (const bin of [0.0001, 0.005, 0.01, 0.05, 0.25]) {
      for (const centre of [0.1234, 3.2, 24.9]) {
        const r = rng(seed++);
        const mid = Math.max(40, Math.round(centre / bin));
        const random = (n: number, noisy: boolean): ProfileRow[] =>
          Array.from({ length: n }, () => {
            const k = Math.max(1, mid + Math.round((r() - 0.5) * 2 * Math.min(mid - 1, 400)));
            // Wire prices are the bin's own; noise as a float sum would give it.
            return { p: noisy ? k * bin + (r() - 0.5) * bin * 1e-6 : binPrice(k, bin), v: r() < 0.12 ? 0 : 1 + Math.floor(r() * 1e6) };
          });
        const start = random(300, false);
        const rows = canonicalRows(start, bin);
        let old = rebuildAndSort([], start, bin);
        expect(rows).toEqual(old);
        for (let i = 0; i < 800; i++) {
          const touched = random(Math.floor(r() * 6), i % 3 === 0);
          mergeRows(rows, touched, bin);
          old = rebuildAndSort(old, touched, bin);
          if (rows.length !== old.length || rows.some((x, j) => x.p !== old[j]!.p || x.v !== old[j]!.v)) expect(rows).toEqual(old);
        }
        expect(rows).toEqual(old);
      }
    }
  });
});
