r"""Spike guard, Train, INFORMATIONAL: forward excursions after each L alert (LABELS: future data, read only to
describe held vs kept, never to choose anything). From sec1_fwd of the last 1 s row ending <= a (the ask at the
end of that second, else the v1 tier price): mfe/mae over 300 s and 1800 s. Only alerts with readable 1 s rows.

    python -I -X utf8 fwd.py <spike_features.parquet> <out.parquet>
"""
import os
import sys
from multiprocessing import Pool

import numpy as np

CACHE = r"E:\sw-wt\v2-cache\research\v2\cache"
LPATH = r"E:\sw-derived\v2r3\live_stack\L_train_alerts.parquet"
SEC = 1_000_000_000
_T = None


def _init(fp):
    global _T
    os.environ["POLARS_MAX_THREADS"] = "1"
    sys.path.insert(0, CACHE)
    import polars as pl
    L = pl.read_parquet(LPATH, columns=["day", "sym", "a_ns"]).with_row_index("rid")
    f = pl.read_parquet(fp, columns=["rid", "res"])
    _T = L.join(f, on="rid").filter(pl.col("res") == 1)


def one_day(day):
    import polars as pl
    from cache_loader import Cache
    assert day <= "2024-06-28"
    c = Cache(verify=True)
    rows = _T.filter(pl.col("day") == day)
    d = c.day_np(day, parts=("fwd",))
    t0 = int(d["t0_ns"])
    idx = dict(zip(d["syms"]["sym"].to_list(), d["syms"]["idx"].to_list()))
    fw = d["fwd"]
    sym = fw["sym"]
    bd = np.flatnonzero(np.r_[True, sym[1:] != sym[:-1], True]) if len(sym) else np.array([0])
    sl = {int(sym[bd[i]]): (int(bd[i]), int(bd[i + 1])) for i in range(len(bd) - 1)}
    out = []
    for rid, s, a in zip(rows["rid"], rows["sym"], rows["a_ns"]):
        g = idx.get(s)
        r = {"rid": int(rid), "mfe300": None, "mae300": None, "mfe1800": None, "mae1800": None}
        if g is not None and int(g) in sl:
            lo, hi = sl[int(g)]
            want = (int(a) - t0) // SEC - 1  # the last second that ends <= a
            k = int(np.searchsorted(fw["sec"][lo:hi], want, side="right")) - 1
            if k >= 0 and want - int(fw["sec"][lo + k]) <= 60:
                for h in (300, 1800):
                    for m in ("mfe", "mae"):
                        v = float(fw[f"{m}_{h}s"][lo + k])
                        r[f"{m}{h}"] = None if v != v else v
        out.append(r)
    return out


def main():
    import polars as pl
    fp, outp = sys.argv[1], sys.argv[2]
    _init(fp)
    days = sorted(_T["day"].unique().to_list())
    assert days[-1] <= "2024-06-28"
    allr = []
    with Pool(1, initializer=_init, initargs=(fp,)) as p:
        for i, rows in enumerate(p.imap_unordered(one_day, days)):
            allr += rows
            if i % 100 == 0:
                print(i, flush=True)
    sch = {"rid": pl.Int64, "mfe300": pl.Float64, "mae300": pl.Float64, "mfe1800": pl.Float64, "mae1800": pl.Float64}
    pl.DataFrame(allr, schema=sch, orient="row").write_parquet(outp)
    print("wrote", outp, len(allr))


if __name__ == "__main__":
    main()
