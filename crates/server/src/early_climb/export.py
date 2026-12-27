"""Writes the frozen ec-1 booster in the server's text format (crate::bgood::XgbModel), and rows + margins for the
parity test. usage: export.py <model.json> <theta> <out.txt> <parity.csv> <cand file>..."""
import hashlib, json, sys, numpy as np, xgboost as xgb
src, theta, out, par = sys.argv[1], float(sys.argv[2]), sys.argv[3], sys.argv[4]
raw = open(src, "rb").read(); j = json.loads(raw)["learner"]; b = xgb.Booster(model_file=src)
names = ["g60","g15","g5","r1","r3","r5","r15","min_since_low","v_hi60","v_dayhi","v_vwap","v_c1","ld1","ld5","ld15","ld60","accel5","accel1","ln1","ln5","lsize","rv_day","tod","lpx","up5","up15","pullback","v_daylow","nprev","min_since_dh","act5","rv5"]
p = np.float32(str(j["learner_model_param"]["base_score"]).strip("[]")); base = np.float32(np.log(p / (1 - p)))
trees = j["gradient_booster"]["model"]["trees"]; best = int(j["attributes"].get("best_iteration", len(trees) - 1)) + 1; trees = trees[:best]
f = lambda x: repr(float(np.float32(x)))
L = ["bgood-xgb 1", "name ec-1", "finalist_sha256 -", "model_sha256 " + hashlib.sha256(raw).hexdigest(), f"features {len(names)} " + " ".join(names), "base_margin " + f(base), f"theta {theta!r}", "theta_margin " + f(np.log(theta / (1 - theta))), f"trees {len(trees)}"]
for t in trees:
    L.append(f"tree {len(t['left_children'])}")
    for l, r, i, c, d in zip(t["left_children"], t["right_children"], t["split_indices"], t["split_conditions"], t["default_left"]):
        L.append(f"{l} {r} {i if l != -1 else 0} {f(c)} {int(d)}")
open(out, "w", newline="\n").write("\n".join(L) + "\n")
X = np.concatenate([np.fromfile(c, dtype="<f4").reshape(-1, 38)[:, 2:34] for c in sys.argv[5:]]); s = np.random.default_rng(1).choice(len(X), 200, False); X = X[s]
m = b.predict(xgb.DMatrix(X), output_margin=True, iteration_range=(0, best))
open(par, "w", newline="\n").write("\n".join(",".join([f(v) for v in r] + [f(q)]) for r, q in zip(X, m)) + "\n"); print(best, "trees")
