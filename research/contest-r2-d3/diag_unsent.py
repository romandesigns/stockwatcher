r"""D3 diagnosis (no fitting): what do the notices the stack does NOT send add, per kind?
Reads the referee's own replay records read-only through its functions. Quick days only, diagnosis.
usage: python -I -X utf8 diag_unsent.py <key> <days-name-or-list>
"""
import os, sys, json
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee")
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee\vendor\tools")
import numpy as np, polars as pl
import common as C
import score_alerts as SA

def main():
    key = sys.argv[1]
    dn = sys.argv[2]
    days = C.days_file(dn) if dn in ("quick", "judge", "golden20") else [C.train_day(d) for d in dn.split(",")]
    C.threads()
    cx = SA.Ctx(days)
    allr = SA.stream(key, "alerts", days, 4)
    allr.write_parquet(os.path.join(r"E:\sw-contest\r2\d3", f"allr-{key}-{dn if len(dn) < 20 else 'dev'}.parquet"))
    Ab = SA.alerts_of(allr)
    base = cx.summary(Ab)
    print("base", {k: base[k] for k in ("alerts_per_day", "precision_v1", "recall", "caught")})
    fb = set(cx.first_catch(Ab)["wid"].to_list())
    uns = allr.filter(~pl.col("sent") & pl.col("in_univ").fill_null(False) & ~pl.col("kind").is_in(list(SA.NOT_ALERTS))
                      & pl.col("v1").is_not_null() & (pl.col("v1") != "no_path"))
    # signals_crossing split: failed mp5 vs dup
    for det in sorted(uns["det"].unique().to_list()):
        X = uns.filter(pl.col("det") == det).unique(subset=["day", "sym", "a_ns"])
        g, s = cx.prec_v1(X)
        f = cx.first_catch(X)
        new = set(f["wid"].to_list()) - fb
        H = pl.concat([Ab, X.select(Ab.columns)], how="vertical_relaxed").sort(["day", "a_ns", "sym"]).unique(subset=["day", "sym", "a_ns"], keep="first", maintain_order=True)
        r = cx.compare(H, Ab)
        print(f"{det:20s} n/day={X.height/cx.D:7.2f} pv1={g.sum()/max(s.sum(),1):.3f} catches={f.height:4d} new_windows={len(new):4d} "
              f"| add-all: dPrec={r['d_prec_v1']*100:+.2f}[{r['d_prec_v1_lb']*100:+.2f}] dRec={r['d_recall']*100:+.2f}[{r['d_recall_lb']*100:+.2f}] vol={r['d_volume_pct']:+.1f}%")


if __name__ == '__main__':
    main()
