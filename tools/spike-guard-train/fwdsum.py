"""Spike guard, Train, INFORMATIONAL: forward excursions (labels, future data) of held vs kept L alerts, from
fwd.py's output. Describes the held alerts; chooses nothing. Train only.

    python -I -X utf8 fwdsum.py   (from the folder holding out/spike_features.parquet and out/fwd.parquet)
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # spike_score.py beside it
import polars as pl  # noqa: E402
from spike_score import rule  # noqa: E402

L = pl.read_parquet(r"E:\sw-derived\v2r3\live_stack\L_train_alerts.parquet").with_row_index("rid")
f = pl.read_parquet("out/spike_features.parquet")
w = pl.read_parquet("out/fwd.parquet")
j = rule(L.join(f, on="rid", how="left")).join(w, on="rid", how="left")
out = {}
for name, sub in (("held", j.filter(pl.col("held"))), ("kept", j.filter(~pl.col("held")))):
    s = sub.filter(pl.col("mae1800").is_not_null())
    out[name] = {"n_with_fwd": s.height, "n": sub.height,
                 "mae300_p50": s["mae300"].median(), "mae1800_p50": s["mae1800"].median(),
                 "mfe300_p50": s["mfe300"].median(), "mfe1800_p50": s["mfe1800"].median(),
                 "share_mae1800_le_-20pct": float((s["mae1800"] <= -0.20).mean()),
                 "share_mae1800_le_-40pct": float((s["mae1800"] <= -0.40).mean()),
                 "share_mfe1800_ge_+20pct": float((s["mfe1800"] >= 0.20).mean()),
                 "mean_mfe_plus_mae_1800": float((s["mfe1800"] + s["mae1800"]).mean())}
print(json.dumps(out, indent=1))
with open("train_fwd.json", "w", encoding="utf-8") as fh:
    json.dump(out, fh, indent=1)
