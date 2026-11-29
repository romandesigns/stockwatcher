r"""D3 combo screen on dev days: precision picks (model A: hit, all candidates) + recall picks (model B: hit,
candidates on stocks with no default-sent alert yet today). Day-grouped chronological 4-fold OOF."""
import os, sys, itertools
import numpy as np, polars as pl
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee"); sys.path.insert(0, r"E:\sw-wt\contest-referee\referee\vendor\tools")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common as C, score_alerts as SA, feat as F
from screen import build, pick
HERE = os.path.dirname(os.path.abspath(__file__))

def load(key, days):
    ds = build(key, days)
    lab = pl.read_parquet(os.path.join(HERE, f"allr-{key}-dev.parquet")).drop(["kind"]).unique(subset=["day", "sym", "a_ns", "price"])
    ds = ds.join(lab.drop(["det", "sent", "alert_id", "detail"]), on=["day", "sym", "a_ns", "price"], how="left")
    allr = pl.read_parquet(os.path.join(HERE, f"allr-{key}-dev.parquet"))
    return ds, SA.alerts_of(allr)

def oof_scores(ds, fm, y, folds, params):
    import xgboost as xgb
    X = ds.select(F.NAMES).to_numpy()
    ok = (ds["in_univ"].fill_null(False) & ds["v1"].is_not_null() & (ds["v1"] != "no_path")).to_numpy()
    oof = np.full(ds.height, -1.0)
    for k in sorted(set(folds)):
        tr = (folds != k) & ok & fm
        m = xgb.XGBClassifier(**params)
        m.fit(X[tr], y[tr])
        te = (folds == k) & fm
        oof[te] = m.predict_proba(X[te])[:, 1]
    return oof

def as_alerts(P, Ab):
    P = P.filter(pl.col("in_univ").fill_null(False) & pl.col("v1").is_not_null() & (pl.col("v1") != "no_path"))
    return P.with_columns(pl.lit("lstack").alias("kind"), pl.lit("lstack").alias("det"), pl.lit(True).alias("sent"),
                          pl.lit("").alias("alert_id"), pl.lit("").alias("detail")).select(Ab.columns)

def union(Ab, P):
    return pl.concat([Ab, P], how="vertical_relaxed").sort(["day", "a_ns", "sym"]).unique(subset=["day", "sym", "a_ns"], keep="first", maintain_order=True)

PARAMS = dict(n_estimators=300, max_depth=3, learning_rate=0.05, subsample=0.8, colsample_bytree=0.8, min_child_weight=5, tree_method="hist", nthread=4, random_state=1)

def main():
    days = []
    sets = []
    for a in sys.argv[1:]:
        key, f = a.split("=")
        dd = [C.train_day(d) for d in open(f).read().strip().split(",")]
        sets.append((key, dd))
    parts, bases = [], []
    for key, dd in sets:
        ds, Ab = load(key, dd); parts.append(ds); bases.append(Ab); days += dd
    ds = pl.concat(parts, how="vertical_relaxed"); Ab = pl.concat(bases, how="vertical_relaxed")
    days = sorted(days); C.threads(); cx = SA.Ctx(days)
    ud = days; fold = {d: i * 4 // len(ud) for i, d in enumerate(ud)}
    fo = np.array([fold[d] for d in ds["day"].to_list()])
    y = (ds["v1"] == "hit").fill_null(False).to_numpy().astype(int)
    allm = np.ones(ds.height, bool); ns = ds["n_sent"].to_numpy() == 0
    sA = oof_scores(ds, allm, y, fo, PARAMS)
    sB = oof_scores(ds, ns, y, fo, PARAMS)
    np.save(os.path.join(HERE, "oofA.npy"), sA); np.save(os.path.join(HERE, "oofB.npy"), sB)
    nd = len(ud)
    for ka, kb in itertools.product((0, 10, 20), (0, 5, 10, 15)):
        Ps = []
        if ka:
            th = np.quantile(sA, 1 - ka * nd * 1.5 / ds.height)
            Ps.append(pick(ds, sA, th, 1, 600, ka))
        if kb:
            th = np.quantile(sB[ns], max(0, 1 - kb * nd * 1.5 / ns.sum()))
            Ps.append(pick(ds.filter(pl.Series(ns)), sB[ns], th, 1, 600, kb))
        if not Ps:
            continue
        P = as_alerts(pl.concat([p.drop("score") for p in Ps], how="vertical_relaxed"), Ab)
        r = cx.compare(union(Ab, P), Ab)
        print(f"kA={ka:2d} kB={kb:2d} picks/day={P.height/nd:5.1f} pv1={(P['v1']=='hit').mean():.3f} dPrec={r['d_prec_v1']*100:+.2f}[{r['d_prec_v1_lb']*100:+.2f}] dRec={r['d_recall']*100:+.2f}[{r['d_recall_lb']*100:+.2f}] vol={r['d_volume_pct']:+.1f}% folds_both={r['folds_both_up']}", flush=True)

if __name__ == "__main__":
    main()
