r"""D3 declared parity check (DECLARATION.md section 3, R1): on the referee's own r2-d3 replays, the `lstack`
notices the Rust port emitted must equal the picks feat.py + the frozen R1 models + feat.online_rule make
offline from the same day's notices. Reads only replays of Train days (common.train_day guard).
usage: python -X utf8 parity_quick.py [KEY]  -> prints per-day mismatches and writes parity-<key>.json"""
import os, sys, json
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import feat as F, common as C

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    key = sys.argv[1] if len(sys.argv) > 1 else "r2-d3"
    import xgboost as xgb
    md = os.path.join(HERE, "R1")
    meta = json.load(open(os.path.join(md, "meta.json")))
    bs = {}
    for lane in ("a", "b"):
        b = xgb.Booster(); b.load_model(os.path.join(md, f"{lane}.ubj")); b.set_param({"nthread": 1}); bs[lane] = b
    rd = os.path.join(C.WORK, "runs", key, "alerts")
    days = sorted(d for d in os.listdir(rd) if os.path.exists(os.path.join(rd, d, "done.json")))
    tot = {"days": 0, "rust": 0, "py": 0, "match": 0, "only_rust": [], "only_py": []}
    for d in days:
        C.train_day(d)
        rows = F.day_rows(rd, d)
        rust = []
        with open(os.path.join(rd, d, "notices.jsonl"), encoding="utf-8") as f:
            for line in f:
                j = json.loads(line)
                if j["kind"] == "lstack":
                    rust.append((j["symbol"], int(j["at_ns"]), round(float(j["price"]), 6)))
        py = []
        if rows:
            X = np.array([r for r, _, _ in rows], dtype=np.float32)
            dm = xgb.DMatrix(X, missing=np.nan)
            sa = bs["a"].predict(dm).astype(np.float32); sb = bs["b"].predict(dm).astype(np.float32)
            rr = [(r, j["symbol"], int(j["at_ns"])) for r, j, _ in rows]
            for i, lane in F.online_rule(rr, sa, sb, np.float32(meta["theta_a"]), np.float32(meta["theta_b"]), 20, 15):
                j = rows[i][1]
                py.append((j["symbol"], int(j["at_ns"]), round(float(j["price"]), 6)))
        R, P = set(rust), set(py)
        tot["days"] += 1; tot["rust"] += len(R); tot["py"] += len(P); tot["match"] += len(R & P)
        tot["only_rust"] += [[d, *x] for x in sorted(R - P)]; tot["only_py"] += [[d, *x] for x in sorted(P - R)]
        print(f"{d} rust={len(R)} py={len(P)} match={len(R & P)}", flush=True)
    json.dump(tot, open(os.path.join(HERE, f"parity-{key}.json"), "w"), indent=1)
    print(json.dumps({k: (v if not isinstance(v, list) else len(v)) for k, v in tot.items()}))


if __name__ == "__main__":
    main()
