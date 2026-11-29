r"""D3: fit the frozen l-stack-1 models on DEV days (judge-disjoint) and pick θ for the declared rates.
usage: python -X utf8 final.py OUTDIR rateA rateB key=daysfile [key=daysfile ...]
Writes OUTDIR/{a,b}.ubj and OUTDIR/meta.json (days, rates, θ as float32 probabilities, feature names)."""
import os, sys, json, hashlib
import numpy as np, polars as pl
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import screen2 as S2, feat as F, common as C


def main():
    out, ra, rb = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
    os.makedirs(out, exist_ok=True)
    C.threads()
    import xgboost as xgb
    dss, days = [], []
    for a in sys.argv[4:]:
        key, f = a.split("=")
        dd = [C.train_day(d) for d in open(f).read().strip().split(",")]
        ds, _ = S2.dataset(key, dd); dss.append(ds); days += dd
    ds = pl.concat(dss, how="vertical_relaxed")
    X = ds.select(F.NAMES).to_numpy().astype(np.float32)
    ok = (ds["in_univ"].fill_null(False) & ds["v1"].is_not_null() & (ds["v1"] != "no_path")).to_numpy()
    y = (ds["v1"] == "hit").fill_null(False).to_numpy().astype(int)
    nb = ds["n_sent"].to_numpy() == 0
    nd = len(set(days))
    meta = {"days": sorted(set(days)), "rateA": ra, "rateB": rb, "features": F.NAMES, "params": S2.PARAMS}
    # θ comes from OUT-OF-FOLD scores (4 chronological day folds within these days), so it reflects how
    # the frozen model scores days it has not seen; the frozen model is then fit on all of them.
    ud = sorted(set(days)); dix = {d: i for i, d in enumerate(ud)}
    fo = (np.array([dix[d] for d in ds["day"].to_list()]) * 4) // nd
    for lane, fm in (("a", np.ones(len(y), bool)), ("b", nb)):
        oof = S2.fit_oof(X, y, fm, ok, fo)[fm].astype(np.float32)
        b = xgb.XGBClassifier(**S2.PARAMS).fit(X[ok & fm], y[ok & fm]).get_booster()
        b.set_param({"device": "cpu", "nthread": 1})
        rate = ra if lane == "a" else rb
        th = float(np.sort(oof)[::-1][int(round(rate * nd)) - 1])  # >= keeps rate*D OOF rows over these days
        b.save_model(os.path.join(out, f"{lane}.ubj"))
        meta[f"theta_{lane}"] = th
        meta[f"n_{lane}"] = int((ok & fm).sum()); meta[f"pos_{lane}"] = int(y[ok & fm].sum())
        meta[f"sha_{lane}"] = hashlib.sha256(open(os.path.join(out, f"{lane}.ubj"), "rb").read()).hexdigest()
    json.dump(meta, open(os.path.join(out, "meta.json"), "w"), indent=1)
    print(json.dumps({k: v for k, v in meta.items() if k != "days"}, indent=1))


if __name__ == "__main__":
    main()
