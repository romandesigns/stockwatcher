r"""Spike guard, Train measurement step 1: per-alert decision-time facts of the live stack L. RESEARCH ONLY,
TRAIN ONLY, INFORMATIONAL (the rule's constants were fixed a priori in the server; nothing here tunes them).

For every L alert (day, sym, a_ns), causally (nothing after a_ns, no label read):
- px: the alert price, the close of the last bar that ends <= a (1 s rows when readable, else 15 s bars);
- low60: the lowest low of the bars inside [a - 60 s, a];
- vwap5 / vol5: dollars / shares of the bars inside [a - 300 s, a];
- float_q: float_ex_insiders when qualified (finite, >= 10,000, flags empty: x-float-1's rule), else null;
- res: 1 when 1 s rows were readable at a (a >= secs_open_ns), else 15 (15 s bars).

    python -I -X utf8 features.py [--workers 4] -> <out>\spike_features.parquet
"""
import argparse
import os
import sys
import time
from multiprocessing import Pool

import numpy as np

CACHE = r"E:\sw-wt\v2-cache\research\v2\cache"
LPATH = r"E:\sw-derived\v2r3\live_stack\L_train_alerts.parquet"
SEC = 1_000_000_000
TRAIN_END = "2024-06-28"
_T = None


def _init():
    global _T
    os.environ["POLARS_MAX_THREADS"] = "1"
    if CACHE not in sys.path:
        sys.path.insert(0, CACHE)
    import polars as pl
    _T = pl.read_parquet(LPATH, columns=["day", "sym", "a_ns"]).with_row_index("rid")


def _slices(sym):
    if not len(sym):
        return {}
    bd = np.flatnonzero(np.r_[True, sym[1:] != sym[:-1], True])
    return {int(sym[bd[i]]): (int(bd[i]), int(bd[i + 1])) for i in range(len(bd) - 1)}


def _window(start, end, l, c, vol, dollars, a):
    """Bars [start, end) ns: px = close of the last bar with end <= a; low60 over bars with start >= a-60s and
    end <= a; vwap5 over start >= a-300s and end <= a. Bars with no OHLC print (c == 0) carry no price."""
    k = int(np.searchsorted(end, a, side="right"))  # bars [0, k) end <= a
    if k == 0:
        return None, None, None, 0
    has = c[:k] > 0
    idx = np.flatnonzero(has)
    px = float(c[idx[-1]]) / 1e6 if len(idx) else None
    m60 = (start[:k] >= a - 60 * SEC) & has
    low60 = float(l[:k][m60].min()) / 1e6 if m60.any() else None
    m5 = start[:k] >= a - 300 * SEC
    v5 = int(vol[:k][m5].sum())
    vw5 = float(dollars[:k][m5].sum()) / v5 if v5 > 0 else None
    return px, low60, vw5, v5


def one_day(day):
    import polars as pl
    from cache_loader import Cache
    assert day <= TRAIN_END
    c = Cache(verify=True)
    rows = _T.filter(pl.col("day") == day)
    d = c.day_np(day, parts=("sec1", "bars15"))
    t0 = int(d["t0_ns"])
    syms = d["syms"]
    meta = {s: r for s, r in zip(syms["sym"].to_list(), syms.select(
        ["idx", "secs_open_ns", "float_ex_insiders", "float_flags"]).iter_rows())}
    s1, b = d["sec1"], d["bars15"]
    sl1, sl15 = _slices(s1["sym"]), _slices(b["sym"])
    out = []
    for akey, sym, a in zip(rows["rid"], rows["sym"], rows["a_ns"]):
        a = int(a)
        r = {"rid": int(akey), "px": None, "low60": None, "vwap5": None, "vol5": None, "float_q": None, "res": None}
        m = meta.get(sym)
        if m is not None:
            g, gate, fl, ff = m
            ok = fl is not None and fl == fl and fl >= 10_000 and (ff is None or ff == "" or ff == 0)
            r["float_q"] = float(fl) if ok else None
            g = int(g)
            if gate is not None and a >= int(gate) and g in sl1:
                lo, hi = sl1[g]
                st = t0 + s1["sec"][lo:hi] * SEC
                res, arr = 1, s1
            elif g in sl15:
                lo, hi = sl15[g]
                st = t0 + b["slot"][lo:hi] * 15 * SEC
                res, arr = 15, b
            else:
                lo = None
            if lo is not None:
                en = st + res * SEC
                px, low60, vw5, v5 = _window(st, en, arr["l"][lo:hi], arr["c"][lo:hi], arr["vol"][lo:hi],
                                             arr["dollars"][lo:hi], a)
                r.update(px=px, low60=low60, vwap5=vw5, vol5=v5, res=res)
        out.append(r)
    return day, out


def main():
    import polars as pl
    ap = argparse.ArgumentParser()
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    ar = ap.parse_args()
    _init()
    days = sorted(_T["day"].unique().to_list())
    assert days[0] >= "2021-10-29" and days[-1] <= TRAIN_END, (days[0], days[-1])
    if ar.limit:
        days = days[: ar.limit]
    allr, t = [], time.time()
    with Pool(min(ar.workers, 4), initializer=_init) as p:
        for i, (day, rows) in enumerate(p.imap_unordered(one_day, days)):
            allr += rows
            if i % 100 == 0:
                print(i, day, f"{time.time() - t:.0f}s", flush=True)
    sch = {"rid": pl.Int64, "px": pl.Float64, "low60": pl.Float64, "vwap5": pl.Float64, "vol5": pl.Int64,
           "float_q": pl.Float64, "res": pl.Int64}
    f = pl.DataFrame(allr, schema=sch, orient="row")
    os.makedirs(ar.out, exist_ok=True)
    p = os.path.join(ar.out, "spike_features.parquet")
    f.write_parquet(p)
    print("wrote", p, f.height, f"{time.time() - t:.0f}s")


if __name__ == "__main__":
    main()
