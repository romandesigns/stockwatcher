r"""D3 screen v2 on DEV days (judge-disjoint): models A (precision lane) and B (recall lane), chronological
day-fold OOF, then feat.online_rule exactly as the Rust port runs it, union with the dev baseline stack,
scored with the referee's own Ctx.compare (read-only import).
usage: python -X utf8 screen2.py key=daysfile [key=daysfile ...]"""
import os, sys, itertools
import numpy as np, polars as pl
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee"); sys.path.insert(0, r"E:\sw-wt\contest-referee\referee\vendor\tools")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common as C, score_alerts as SA, feat as F
HERE = os.path.dirname(os.path.abspath(__file__))
PARAMS = dict(n_estimators=300, max_depth=3, learning_rate=0.05, subsample=0.8, colsample_bytree=0.8,
              min_child_weight=5, tree_method="hist", nthread=4, random_state=1)


def allr_of(key, days):
    p = os.path.join(HERE, f"allr-{key}-{len(days)}d-{days[0]}.parquet")
    if os.path.exists(p):
        return pl.read_parquet(p)
    a = SA.stream(key, "alerts", days, 4)
    a.write_parquet(p)
    return a


def dataset(key, days):
    p = os.path.join(HERE, f"ds2-{key}-{len(days)}d-{days[0]}.parquet")
    allr = allr_of(key, days)
    if os.path.exists(p):
        return pl.read_parquet(p), allr
    rd = os.path.join(C.WORK, "runs", key, "alerts")
    recs = []
    for d in days:
        for row, j, i in F.day_rows(rd, d):
            recs.append([d, j["symbol"], int(j["at_ns"]) + SA.SETTLE, int(j["at_ns"]), float(j["price"]), j["kind"], i] + [float(x) for x in row])
    ds = pl.DataFrame(recs, schema=["day", "sym", "a_ns", "at_ns", "price", "ckind_s", "oi"] + F.NAMES, orient="row")
    lab = allr.drop(["kind", "det", "sent", "alert_id", "detail"]).unique(subset=["day", "sym", "a_ns", "price"])
    ds = ds.join(lab, on=["day", "sym", "a_ns", "price"], how="left").sort(["day", "oi"])
    ds.write_parquet(p)
    return ds, allr


def fit_oof(X, y, fm, ok, fo):
    import xgboost as xgb
    oof = np.full(len(y), -1.0)
    for k in sorted(set(fo)):
        tr = (fo != k) & ok & fm
        m = xgb.XGBClassifier(**PARAMS); m.fit(X[tr], y[tr])
        te = (fo == k) & fm
        oof[te] = m.predict_proba(X[te])[:, 1]
    return oof


def apply_rule(ds, sa, sb, th_a, th_b, cap_a, cap_b, per_sym=1, gap_s=600):
    X = ds.select(F.NAMES).to_numpy(); syms = ds["sym"].to_list(); at = ds["at_ns"].to_numpy(); days = ds["day"].to_numpy()
    keep, lanes = [], []
    for d in np.unique(days):
        idx = np.flatnonzero(days == d)
        rows = [(X[i], syms[i], int(at[i])) for i in idx]
        for r, lane in F.online_rule(rows, sa[idx], sb[idx], th_a, th_b, cap_a, cap_b, per_sym, gap_s):
            keep.append(idx[r]); lanes.append(lane)
    return ds[keep].with_columns(pl.Series("lane", lanes))


def as_alerts(P, Ab):
    P = P.filter(pl.col("in_univ").fill_null(False) & pl.col("v1").is_not_null() & (pl.col("v1") != "no_path"))
    return P.with_columns(pl.lit("lstack").alias("kind"), pl.lit("lstack").alias("det"), pl.lit(True).alias("sent"),
                          pl.lit("").alias("alert_id"), pl.lit("").alias("detail")).select(Ab.columns)


def union(Ab, P):
    return pl.concat([Ab, P], how="vertical_relaxed").sort(["day", "a_ns", "sym", "det"]).unique(subset=["day", "sym", "a_ns"], keep="first", maintain_order=True)


def main():
    C.threads()
    dss, abs_, days = [], [], []
    for a in sys.argv[1:]:
        key, f = a.split("=")
        dd = [C.train_day(d) for d in open(f).read().strip().split(",")]
        ds, allr = dataset(key, dd); dss.append(ds); abs_.append(SA.alerts_of(allr)); days += dd
    ds = pl.concat(dss, how="vertical_relaxed"); Ab = pl.concat(abs_, how="vertical_relaxed")
    days = sorted(days); cx = SA.Ctx(days); nd = len(days)
    ds = ds.with_columns(pl.col("day").replace_strict({d: i for i, d in enumerate(days)}).alias("_dix")).sort(["_dix", "oi"])
    fo = (ds["_dix"].to_numpy() * 4) // nd
    X = ds.select(F.NAMES).to_numpy()
    ok = (ds["in_univ"].fill_null(False) & ds["v1"].is_not_null() & (ds["v1"] != "no_path")).to_numpy()
    y = (ds["v1"] == "hit").fill_null(False).to_numpy().astype(int)
    nb = ds["n_sent"].to_numpy() == 0
    sa = fit_oof(X, y, np.ones(len(y), bool), ok, fo)
    sb = fit_oof(X, y, nb, ok, fo)
    from sklearn.metrics import roc_auc_score
    print(f"days={nd} rows={ds.height} ok={ok.sum()} pos={y[ok].sum()} AUC A={roc_auc_score(y[ok], sa[ok]):.3f} B(on B rows)={roc_auc_score(y[ok & nb], sb[ok & nb]):.3f}")
    base = cx.summary(Ab); print("base", round(base["alerts_per_day"], 1), round(base["precision_v1"], 4), round(base["recall"], 4))
    for ra, rb, ca, cb in itertools.product((0, 15, 25), (0, 10, 15), (20,), (10, 15)):
        if ra == 0 and rb == 0:
            continue
        th_a = np.quantile(sa, 1 - ra * nd / len(sa)) if ra else 9.0
        th_b = np.quantile(sb[nb], 1 - rb * nd / nb.sum()) if rb else 9.0
        P = apply_rule(ds, sa, sb, th_a, th_b, ca, cb)
        A = as_alerts(P, Ab)
        r = cx.compare(union(Ab, A), Ab)
        ln = P["lane"].to_numpy()
        print(f"rateA={ra:2d} rateB={rb:2d} capA={ca} capB={cb} picks/day={A.height/nd:5.1f} (A {np.sum(ln=='A')/nd:.1f} B {np.sum(ln=='B')/nd:.1f}) pv1={(A['v1']=='hit').mean():.3f} "
              f"dPrec={r['d_prec_v1']*100:+.2f}[{r['d_prec_v1_lb']*100:+.2f}] dRec={r['d_recall']*100:+.2f}[{r['d_recall_lb']*100:+.2f}] vol={r['d_volume_pct']:+.1f}% dlead={r['d_lead_p50_s']}", flush=True)


if __name__ == "__main__":
    main()
