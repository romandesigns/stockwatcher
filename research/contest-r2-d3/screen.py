r"""D3 offline screen on DEV days only (judge-disjoint). Day-grouped CV -> OOF scores -> the online pick rule
-> union with the dev baseline stack, scored with the referee's own metric code (read-only import).
usage: python -X utf8 screen.py <run key> <days file> [config ...]
"""
import os, sys, json
import numpy as np, polars as pl
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee")
sys.path.insert(0, r"E:\sw-wt\contest-referee\referee\vendor\tools")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common as C
import score_alerts as SA
import feat as F

HERE = os.path.dirname(os.path.abspath(__file__))


def build(key, days):
    p = os.path.join(HERE, f"ds-{key}-{len(days)}.parquet")
    if os.path.exists(p):
        return pl.read_parquet(p)
    rd = os.path.join(C.WORK, "runs", key, "alerts")
    recs = []
    for d in days:
        for row, j, i in F.day_rows(rd, d):
            recs.append([d, j["symbol"], int(j["at_ns"]) + SA.SETTLE, float(j["price"]), j["kind"], i] + [float(x) for x in row])
    df = pl.DataFrame(recs, schema=["day", "sym", "a_ns", "price", "kind", "oi"] + F.NAMES, orient="row")
    df.write_parquet(p)
    return df


def pick(df, score, theta, per_sym, gap_s, cap):
    """Online rule in offer order: score >= theta, <= per_sym a stock a day, >= gap_s apart, <= cap a day."""
    df = df.with_columns(pl.Series("score", score)).sort(["day", "oi"])
    keep = np.zeros(df.height, bool)
    day = df["day"].to_list(); sym = df["sym"].to_list(); a = df["a_ns"].to_numpy(); sc = df["score"].to_numpy()
    cur = None
    for r in range(df.height):
        if day[r] != cur:
            cur = day[r]; n = 0; ps = {}
        if sc[r] < theta or n >= cap:
            continue
        c, last = ps.get(sym[r], (0, None))
        if c >= per_sym or (last is not None and a[r] - last < gap_s * 1e9):
            continue
        keep[r] = True; n += 1; ps[sym[r]] = (c + 1, a[r])
    return df.filter(pl.Series(keep))


def main():
    key = sys.argv[1]
    days = open(sys.argv[2]).read().strip().split(",")
    days = [C.train_day(d) for d in days]
    C.threads()
    import xgboost as xgb
    ds = build(key, days)
    lab = pl.read_parquet(os.path.join(HERE, f"allr-{key}-dev.parquet")).drop(["kind"]).unique(subset=["day", "sym", "a_ns", "price"])
    ds = ds.join(lab.drop(["det", "sent", "alert_id", "detail"]), on=["day", "sym", "a_ns", "price"], how="left")
    ok = ds["in_univ"].fill_null(False) & ds["v1"].is_not_null() & (ds["v1"] != "no_path")
    y = (ds["v1"] == "hit").fill_null(False).to_numpy().astype(int)
    X = ds.select(F.NAMES).to_numpy()
    print("rows", ds.height, "trainable", int(ok.sum()), "pos", int(y[ok.to_numpy()].sum()))
    # 4 chronological day folds
    ud = sorted(set(days)); fold = {d: i * 4 // len(ud) for i, d in enumerate(ud)}
    fo = np.array([fold[d] for d in ds["day"].to_list()])
    okn = ok.to_numpy()
    cx = SA.Ctx(days)
    allr = pl.read_parquet(os.path.join(HERE, f"allr-{key}-dev.parquet"))
    Ab = SA.alerts_of(allr)
    # w = the notice sits in a runner window's catch interval (any window of its stock-day)
    wj = ds.select(["day", "sym", "a_ns"]).with_row_index("rid").join(cx.win.select(["day", "sym", "base_ns", "ign_ns"]), on=["day", "sym"], how="inner").filter(
        (pl.col("a_ns") >= pl.col("base_ns") - SA.PRE_BASE) & (pl.col("a_ns") < pl.col("ign_ns")))
    w = np.zeros(ds.height, int); w[np.unique(wj["rid"].to_numpy())] = 1
    print("window-catching candidates", int(w.sum()))
    from sklearn.metrics import roc_auc_score
    import itertools
    fsel = {"all": np.ones(ds.height, bool), "nosent_day": ds["n_sent"].to_numpy() == 0, "nosent30": ds["sent30"].fill_nan(0).to_numpy() == 0}
    for (fname, fm), tname in itertools.product(fsel.items(), ("hit", "win", "hitwin")):
        yy = {"hit": y, "win": w, "hitwin": np.maximum(y, w)}[tname]
        oof = np.full(ds.height, -1.0)
        for k in range(4):
            tr = (fo != k) & okn & fm
            m = xgb.XGBClassifier(n_estimators=300, max_depth=3, learning_rate=0.05, subsample=0.8,
                                  colsample_bytree=0.8, min_child_weight=5, tree_method="hist", nthread=4, random_state=1)
            m.fit(X[tr], yy[tr])
            te = (fo == k) & fm
            oof[te] = m.predict_proba(X[te])[:, 1]
        msk = okn & fm
        print(fname, tname, "n", int(msk.sum()), "AUC hit", round(roc_auc_score(y[msk], oof[msk]), 3), "AUC win", round(roc_auc_score(w[msk], oof[msk]), 3))
        for cap in (10, 20):
            n_c = int(msk.sum())
            theta = np.quantile(oof[fm], max(0.0, 1 - cap * len(ud) * 1.5 / max(int(fm.sum()), 1)))
            P = pick(ds, oof, theta, 1, 600, cap)
            P = P.filter(pl.col("in_univ").fill_null(False) & pl.col("v1").is_not_null() & (pl.col("v1") != "no_path"))
            P = P.with_columns(pl.lit("lstack").alias("kind"), pl.lit("lstack").alias("det"), pl.lit(True).alias("sent"),
                               pl.lit("").alias("alert_id"), pl.lit("").alias("detail"))
            H = pl.concat([Ab, P.select(Ab.columns)], how="vertical_relaxed").sort(["day", "a_ns", "sym"]).unique(subset=["day", "sym", "a_ns"], keep="first", maintain_order=True)
            r = cx.compare(H, Ab)
            pp = (P["v1"] == "hit").mean()
            print(f"  cap={cap} picks/day={P.height/len(ud):.1f} pick_pv1={pp:.3f} dPrec={r['d_prec_v1']*100:+.2f}[{r['d_prec_v1_lb']*100:+.2f}] dRec={r['d_recall']*100:+.2f}[{r['d_recall_lb']*100:+.2f}] vol={r['d_volume_pct']:+.1f}% folds_both={r['folds_both_up']}")


if __name__ == "__main__":
    main()
