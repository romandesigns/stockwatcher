r"""Spike guard, Train measurement step 2 (INFORMATIONAL, Train only, the rule fixed a priori in the server's
crates/server/src/alerts/spike.rs; nothing here changes it). Applies the rule to the live stack L and scores
"L minus the held alerts" against L with the round-3 scorer (good-v1, label_2; day-block bootstrap).

    python -I -X utf8 spike_score.py <spike_features.parquet> <out.json>
"""
import json
import os
import sys

import numpy as np
import polars as pl

R345 = r"E:\sw-wt\r3\research\v2\r345"
sys.path.insert(0, R345)
import lscore as LS  # noqa: E402
import good_label as G  # noqa: E402

ABOVE_LOW, ABOVE_LOW_UNPROT, VWAP_MULT, SMALL_FLOAT = 0.40, 0.25, 2.0, 1_000_000.0


def rule(df):
    unprot = (pl.col("session") != "regular") | (pl.col("float_q") < SMALL_FLOAT).fill_null(False)
    thr = pl.when(unprot).then(ABOVE_LOW_UNPROT).otherwise(ABOVE_LOW)
    by_low = ((pl.col("px") / pl.col("low60") - 1) >= thr - 1e-9).fill_null(False)
    by_vw = ((pl.col("px") / pl.col("vwap5")) >= VWAP_MULT - 1e-9).fill_null(False)
    return df.with_columns(by_low.alias("by_low"), by_vw.alias("by_vwap"), unprot.alias("unprot")).with_columns(
        (pl.col("by_low") | pl.col("by_vwap")).alias("held"))


def prec(df, col="label_2"):
    y = df[col].to_numpy()
    g, s = int((y == 1).sum()), int(((y == 1) | (y == 0)).sum())
    return {"n": df.height, "scored": s, "good": g, "noise": s - g, "precision": g / s if s else None}


def main():
    fp, outp = sys.argv[1], sys.argv[2]
    cx = LS.LCtx(base="L")
    L = cx.base["L"].with_row_index("rid")
    assert L["day"].max() <= "2024-06-28"
    f = pl.read_parquet(fp)
    j = rule(L.join(f, on="rid", how="left"))
    assert j.height == L.height
    held, kept = j.filter(pl.col("held")), j.filter(~pl.col("held"))
    D = cx.D
    cols = LS.COLS
    r = LS.compare(cx, kept.select(cols), base="L")
    # Runner windows L catches first only with a held alert (muted on the phone).
    fL = cx.first["L"]
    fK = cx.first_catch(kept.select(["day", "sym", "a_ns"]))
    lost = fL.join(fK.select("wid"), on="wid", how="anti")
    # Held alerts that were the first catch of a window (a winner caught early) vs later in it.
    out = {
        "days": D,
        "L": {**prec(j), "per_day": j.height / D},
        "held": {**prec(held), "per_day": held.height / D,
                 "prec_rvol1.5": prec(held, "label_1.5")["precision"], "prec_rvol3": prec(held, "label_3")["precision"]},
        "kept": {**prec(kept), "per_day": kept.height / D,
                 "prec_rvol1.5": prec(kept, "label_1.5")["precision"], "prec_rvol3": prec(kept, "label_3")["precision"]},
        "L_prec_rvol1.5": prec(j, "label_1.5")["precision"], "L_prec_rvol3": prec(j, "label_3")["precision"],
        "compare_kept_vs_L": {k: r[k] for k in ("precision", "d_prec", "d_prec_lb", "d_prec_ub", "recall", "d_recall",
                                                "d_recall_lb", "d_recall_ub", "lead_p50_s", "d_lead_p50_s", "caught",
                                                "caught_base", "alerts_per_day")},
        "folds": r["folds"],
        "runner_windows": {"caught_by_L": fL.height, "caught_without_held": fK.height, "lost": lost.height,
                           "lost_per_day": lost.height / D},
        "coverage": {"no_px": int(j["px"].is_null().sum()), "no_low60": int(j["low60"].is_null().sum()),
                     "no_vwap5": int(j["vwap5"].is_null().sum()), "res1s": int((j["res"] == 1).sum()),
                     "res15s": int((j["res"] == 15).sum())},
        "held_days": {"days_with_any": int(held["day"].n_unique()),
                      "max_per_day": int(held.group_by("day").len()["len"].max() or 0)},
    }
    by = {}
    for name, sub in (("leg_low_only", held.filter(pl.col("by_low") & ~pl.col("by_vwap"))),
                      ("leg_vwap_only", held.filter(~pl.col("by_low") & pl.col("by_vwap"))),
                      ("leg_both", held.filter(pl.col("by_low") & pl.col("by_vwap"))),
                      ("threshold_25", held.filter(pl.col("unprot"))), ("threshold_40", held.filter(~pl.col("unprot")))):
        by[name] = {**prec(sub), "per_day": sub.height / D}
    for s in ("pre", "regular", "after"):
        hs, ks = held.filter(pl.col("session") == s), kept.filter(pl.col("session") == s)
        by[f"session_{s}"] = {"held": {**prec(hs), "per_day": hs.height / D}, "kept": prec(ks)}
    srcs = {}
    for s in sorted(j["src"].unique().to_list()):
        hs, ks = held.filter(pl.col("src") == s), kept.filter(pl.col("src") == s)
        srcs[s] = {"held": hs.height, "held_prec": prec(hs)["precision"], "kept_prec": prec(ks)["precision"]}
    out["by"] = by
    out["by_src"] = srcs
    # Matched random-drop placebo: same count per (day, src).
    pm = LS.drop_placebo(cx, L, j["held"].to_numpy())
    kp = L.filter(~pl.Series(pm)).select(cols)
    out["placebo"] = LS.placebo_drop_diff(cx, kept.select(cols), kp)
    with open(outp, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=1, default=float)
    print(json.dumps({k: out[k] for k in ("L", "held", "kept", "compare_kept_vs_L", "runner_windows", "placebo")},
                     indent=1, default=float))


if __name__ == "__main__":
    main()
