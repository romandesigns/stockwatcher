import type { ProfileRow } from "./types.ts";

// Session volume profile rows. They come from the server (actual traded volume per price bin),
// and so do the figures over them (total, POC, value area: crates/chart-engine/src/profile.rs);
// the client only keeps the rows sorted as increments change them.

const keyOf = (p: number, bin: number) => Math.round(p / bin);

function decimalsOf(bin: number): number {
  return Math.max(0, Math.ceil(-Math.log10(bin) - 1e-9)) + 1;
}

/** Bin start for a key, rounded so 318 × 0.01 prints as 3.18, not 3.1799999. */
export function binPrice(key: number, bin: number): number {
  return Number((key * bin).toFixed(decimalsOf(bin)));
}

/**
 * Merges an increment's touched bins (absolute totals) into `rows`, in place: `rows` ascending,
 * one row per bin, none empty, as {@link canonicalRows} returns them and this keeps them. A bin's
 * new total replaces its old one, a zero total removes the bin. Float noise in `p` maps to one
 * bin, and a touched row's price is the bin's own.
 *
 * A binary search per touched bin. Rebuilding and sorting every row per print, as before, cost
 * O(R log R) with R in the thousands on a sub-dollar stock's $0.0001 bins.
 */
export function mergeRows(rows: ProfileRow[], touched: readonly ProfileRow[], bin: number): void {
  for (const r of touched) {
    const key = keyOf(r.p, bin);
    let lo = 0;
    let hi = rows.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (keyOf(rows[mid]!.p, bin) < key) lo = mid + 1;
      else hi = mid;
    }
    const held = lo < rows.length && keyOf(rows[lo]!.p, bin) === key;
    if (r.v <= 0) {
      if (held) rows.splice(lo, 1);
    } else if (held) rows[lo] = { p: binPrice(key, bin), v: r.v };
    else rows.splice(lo, 0, { p: binPrice(key, bin), v: r.v });
  }
}

/**
 * A copy of a snapshot's rows that {@link mergeRows} can work on. The server sends them canonical
 * already (ascending, one per bin, none empty), so this is one check; anything else is put in order.
 */
export function canonicalRows(rows: readonly ProfileRow[], bin: number): ProfileRow[] {
  let prev = -Infinity;
  for (const r of rows) {
    const key = keyOf(r.p, bin);
    if (!(key > prev) || r.v <= 0 || r.p !== binPrice(key, bin)) {
      const out: ProfileRow[] = [];
      mergeRows(out, rows, bin);
      return out;
    }
    prev = key;
  }
  return [...rows];
}
