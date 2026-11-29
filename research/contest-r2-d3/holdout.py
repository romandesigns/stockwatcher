r"""D3 holdout check: frozen models from final.py (fit on one dev set) -> feat.online_rule on ANOTHER dev set
-> union with that set's baseline stack, scored with the referee's Ctx.compare (read-only import).
usage: python -X utf8 holdout.py MODEL_DIR key=daysfile [capA capB]"""
import os, sys, json
import numpy as np, polars as pl
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import screen2 as S2, feat as F, common as C, score_alerts as SA


def main():
    md = sys.argv[1]; key, f = sys.argv[2].split("=")
    ca, cb = (int(sys.argv[3]), int(sys.argv[4])) if len(sys.argv) > 4 else (20, 15)
    import xgboost as xgb
    C.threads()
    meta = json.load(open(os.path.join(md, "meta.json")))
    days = [C.train_day(d) for d in open(f).read().strip().split(",")]
    assert not set(days) & set(meta["days"]), "holdout days overlap the training days"
    ds, allr = S2.dataset(key, days)
    Ab = SA.alerts_of(allr); cx = SA.Ctx(sorted(days))
    X = ds.select(F.NAMES).to_numpy().astype(np.float32)
    sc = {}
    for lane in ("a", "b"):
        b = xgb.Booster(); b.load_model(os.path.join(md, f"{lane}.ubj"))
        sc[lane] = b.predict(xgb.DMatrix(X, missing=np.nan)).astype(np.float32).astype(np.float64)
    P = S2.apply_rule(ds, sc["a"], sc["b"], meta["theta_a"], meta["theta_b"], ca, cb)
    A = S2.as_alerts(P, Ab)
    r = cx.compare(S2.union(Ab, A), Ab)
    ln = P["lane"].to_numpy(); nd = len(days)
    res = {"model": md, "rateA": meta["rateA"], "rateB": meta["rateB"], "capA": ca, "capB": cb, "days": len(days),
           "picks_per_day": A.height / nd, "lane_a_per_day": float(np.sum(ln == "A") / nd), "lane_b_per_day": float(np.sum(ln == "B") / nd),
           "pick_prec_v1": float((A["v1"] == "hit").mean()) if A.height else None,
           **{k: r[k] for k in ("d_prec_v1", "d_prec_v1_lb", "d_recall", "d_recall_lb", "d_volume_pct", "d_prec_good", "d_lead_p50_s")}}
    print(json.dumps(res))
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "holdout.jsonl"), "a") as fo:
        fo.write(json.dumps(res) + "\n")


if __name__ == "__main__":
    main()
