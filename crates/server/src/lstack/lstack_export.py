"""Regenerates `l-stack-a.xgb.txt`, `l-stack-b.xgb.txt` and the parity fixture (`tests.rs`).

NOT run by the build: the files are committed. Kept so their provenance is checkable.

    CUDA_VISIBLE_DEVICES= python -I -X utf8 lstack_export.py MODEL_DIR RUN_DIR DAY OUT_DIR

- MODEL_DIR: the research's frozen boosters `a.ubj`, `b.ubj` and `meta.json` (θ as float32
  probabilities, feature order), written by `round2/D3/final.py` (E:\\sw-contest\\r2\\d3\\<run>).
- RUN_DIR: a referee replay's `runs/<key>/alerts` folder; DAY (a Train day, refused otherwise) is
  the parity day: its `notices.jsonl` is trimmed to the fields `lstack` reads and written as
  `parity.notices.jsonl`, and the research's feature rows (`feat.py day_rows`), both margins and
  the online rule's picks as `parity.rows.csv`.

The text model is b-good's (`../bgood/bgood_export.py`, same parser `XgbModel::parse`): this file
imports its `trees_of`, `walk_sum`, `theta_margin` and `f32r` rather than copying them, and the
same checks apply: the base margin must reproduce XGBoost's margins bit for bit on the parity rows,
and `margin >= theta_margin` must equal `predict() >= θ` on them, or nothing is written.
"""
import hashlib
import json
import os
import sys

import numpy as np
import xgboost as xgb

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "bgood"))
import bgood_export as BE  # noqa: E402

TRAIN = ("2021-10-29", "2024-06-28")
RESEARCH = r"E:\sw-contest\r2\d3"


def main():
    model_dir, run_dir, day, out = sys.argv[1:5]
    if not (TRAIN[0] <= day <= TRAIN[1]):
        raise SystemExit(f"{day} is not a Train day: refused")
    sys.path.insert(0, RESEARCH)
    import feat as F  # noqa: E402  (the research's own feature rows)
    meta = json.load(open(os.path.join(model_dir, "meta.json")))
    assert meta["features"] == F.NAMES
    rows = F.day_rows(run_dir, day)
    X = np.array([r for r, _, _ in rows], np.float64).astype(np.float32)
    margins = {}
    for lane in ("a", "b"):
        b = xgb.Booster()
        b.load_model(os.path.join(model_dir, f"{lane}.ubj"))
        b.set_param({"device": "cpu", "nthread": 1})
        trees, bs, nf = BE.trees_of(b)
        assert nf == len(F.NAMES)
        dm = xgb.DMatrix(X, missing=np.nan)
        m_ref = b.predict(dm, output_margin=True).astype(np.float32)
        p_ref = b.predict(dm).astype(np.float32)
        cand = np.float32(-np.log(1.0 / bs - 1.0))
        base = None
        for k in range(-4, 5):
            c = cand
            for _ in range(abs(k)):
                c = np.nextafter(c, np.float32(np.inf if k > 0 else -np.inf), dtype=np.float32)
            if np.array_equal(BE.walk_sum(trees, c, X).view(np.int32), m_ref.view(np.int32)):
                base = np.float32(c)
                break
        if base is None:
            raise SystemExit(f"lane {lane}: no base margin reproduces XGBoost's margins; refused")
        theta = float(meta[f"theta_{lane}"])
        tm = BE.theta_margin(theta)
        if not np.array_equal(p_ref.astype(np.float64) >= theta, m_ref >= tm):
            raise SystemExit(f"lane {lane}: theta_margin disagrees with predict() >= theta; refused")
        ubj = os.path.join(model_dir, f"{lane}.ubj")
        msha = hashlib.sha256(open(ubj, "rb").read()).hexdigest()
        assert msha == meta[f"sha_{lane}"]
        p = os.path.join(out, f"l-stack-{lane}.xgb.txt")
        with open(p, "w", newline="\n") as f:
            f.write("bgood-xgb 1\n")
            f.write(f"name l-stack-{lane}\n")
            f.write(f"finalist_sha256 {hashlib.sha256(open(os.path.join(model_dir, 'meta.json'), 'rb').read()).hexdigest()}\n")
            f.write(f"model_sha256 {msha}\n")
            f.write(f"features {len(F.NAMES)} {' '.join(F.NAMES)}\n")
            f.write(f"base_margin {BE.f32r(base)}\n")
            f.write(f"theta {repr(theta)}\n")
            f.write(f"theta_margin {BE.f32r(tm)}\n")
            f.write(f"trees {len(trees)}\n")
            for (lc, rc, si, sc, dl) in trees:
                f.write(f"tree {len(lc)}\n")
                for i in range(len(lc)):
                    f.write(f"{lc[i]} {rc[i]} {si[i]} {BE.f32r(sc[i])} {dl[i]}\n")
        margins[lane] = (m_ref, tm)
    # The online rule on margins, exactly as the server compares them.
    rr = [(X[i], j["symbol"], int(j["at_ns"])) for i, (_, j, _) in enumerate(rows)]
    (ma, tma), (mb, tmb) = margins["a"], margins["b"]
    picks = dict(F.online_rule(rr, ma, mb, tma, tmb, 20, 15))
    keep = ("kind", "alert_id", "symbol", "at_ns", "price", "from_flag_pct", "sent_default")
    with open(os.path.join(run_dir, day, "notices.jsonl"), encoding="utf-8") as fi, \
            open(os.path.join(out, "parity.notices.jsonl"), "w", newline="\n", encoding="utf-8") as fo:
        for line in fi:
            j = json.loads(line)
            fo.write(json.dumps({k: j.get(k) for k in keep}, separators=(",", ":")) + "\n")
    with open(os.path.join(out, "parity.rows.csv"), "w", newline="\n") as f:
        f.write("alert_id,at_ns," + ",".join(F.NAMES) + ",margin_a,margin_b,lane\n")
        for i, (_, j, _) in enumerate(rows):
            f.write(f"{j['alert_id']},{j['at_ns']}," + ",".join(BE.f32r(v) for v in X[i])
                    + f",{BE.f32r(ma[i])},{BE.f32r(mb[i])},{picks.get(i, '')}\n")
    print(f"{day}: {len(rows)} candidate rows, {len(picks)} picks; models written to {out}")


if __name__ == "__main__":
    main()
