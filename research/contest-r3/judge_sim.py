r"""merge-r3 cut selection, JUDGE data only (168 judge days; merge-r2 vs live-main, already scored).
Offline what-if on the scored alert tables: drops rows from merge-r2's judge stream and recomputes the
referee's own compare() against live-main. Never reads Validation."""
import json, os, re, sys
REF = r"E:\sw-wt\contest-referee\referee"
sys.path.insert(0, REF)
import common as C
import score_alerts as SA
import polars as pl
import numpy as np

days = C.days_file("judge")
Ac = pl.read_parquet(r"E:\sw-contest\r2\scores\merge-r2\alerts-judge-vs-live-main\alerts.parquet")
Ab = pl.read_parquet(r"E:\sw-contest\r2\scores\live-main\alerts-judge-vs-contest-merge\alerts.parquet")
cx = SA.Ctx(days)

# running notices of merge-r2 with their facts (reasons) from the raw notices
rows = []
for d in days:
    p = os.path.join(C.WORK, "runs", "merge-r2", "alerts", d, "notices.jsonl")
    for line in open(p, encoding="utf-8"):
        j = json.loads(line)
        if j["kind"] != "running":
            continue
        rs = j.get("reasons") or []
        dol = None
        for r in rs:
            m = re.match(r"\$([\d.]+)([kM]?) in 5 min", r)
            if m:
                dol = float(m.group(1)) * {"": 1, "k": 1e3, "M": 1e6}[m.group(2)]
        rows.append((d, j["alert_id"], j["symbol"], "pre-market climb" in rs, float(j.get("from_flag_pct") or 0), dol))
R = pl.DataFrame(rows, schema={"day": pl.Utf8, "row": pl.Utf8, "sym": pl.Utf8, "climb": pl.Boolean, "gain": pl.Float64, "dol5": pl.Float64}, orient="row")
print("running notices", R.height, "climb", R["climb"].sum())
climb_rows = R.filter("climb")

def row_of(aid):
    return re.sub(r"-(fast|run|running|burst|new|flag)$", "", aid)

Ac = Ac.with_columns(pl.col("alert_id").map_elements(row_of, return_dtype=pl.Utf8).alias("row"))
crow = set(zip(climb_rows["day"], climb_rows["row"]))
Ac = Ac.with_columns(pl.struct(["day", "row"]).map_elements(lambda s: (s["day"], s["row"]) in crow, return_dtype=pl.Boolean).alias("on_climb"))
fu = Ac.filter(pl.col("det") == "followup")
print("cand followups", fu.height, "on climb rows", fu["on_climb"].sum(),
      "by path:", fu.filter("on_climb").with_columns(pl.col("alert_id").str.extract(r"-(\w+)$").alias("p")).group_by("p").len().to_dicts())
print("climb running alerts scored", Ac.filter((pl.col("det") == "running") & pl.col("on_climb")).height)

def show(name, X):
    r = cx.compare(X, Ab)
    keep = {k: (round(100 * r[k], 3) if k.startswith("d_prec") or k.startswith("d_recall") else r[k]) for k in
            ("d_volume_pct", "d_recall", "d_recall_lb", "d_prec_v1", "d_prec_v1_lb", "d_prec_good", "d_prec_good_lb", "d_prec_good_ub", "d_lead_p50_s", "folds_both_up")}
    keep["d_volume_pct"] = round(keep["d_volume_pct"], 2)
    print(name, json.dumps(keep, default=float))
    return r

show("S0 merge-r2 as scored", Ac)
S1 = Ac.filter(~((pl.col("det") == "followup") & pl.col("on_climb")))
show("S1 no followups on climb rows", S1)
# all followups on running rows (any running row), for reference
S1b = Ac.filter(~((pl.col("det") == "followup") & pl.col("row").str.contains(r"-r\d+$")))
show("S1b no followups on any running row", S1b)

# per-bucket quality of the climb running alerts themselves (judge)
CR = Ac.filter((pl.col("det") == "running") & pl.col("on_climb")).join(climb_rows.select(["day", "row", "gain", "dol5"]), on=["day", "row"], how="left")
CR = CR.with_columns(pl.when(pl.col("gain") < 15).then(pl.lit("a12-15")).when(pl.col("gain") < 20).then(pl.lit("b15-20")).otherwise(pl.lit("c20+")).alias("gb"),
                     pl.when(pl.col("dol5") < 25e3).then(pl.lit("a<25k")).when(pl.col("dol5") < 50e3).then(pl.lit("b25-50k")).otherwise(pl.lit("c50k+")).alias("db"))
base_good = (Ab["label_2"] == 1).sum() / ((Ab["label_2"] == 1) | (Ab["label_2"] == 0)).sum()
base_v1 = (Ab["v1"] == "hit").sum() / Ab.height
print(f"baseline stack: prec_v1 {100*base_v1:.2f} good {100*base_good:.2f}")
for k in ("gb", "db"):
    print(CR.group_by(k).agg(pl.len().alias("n"), (pl.col("v1") == "hit").mean().mul(100).round(2).alias("v1"),
                             ((pl.col("label_2") == 1).sum() / ((pl.col("label_2") == 1) | (pl.col("label_2") == 0)).sum()).mul(100).round(2).alias("good")).sort(k))
# lower-bound what-ifs: drop climb entries under a threshold (their followups stay dropped as in S1)
for g, dmin in ((15, 0), (0, 25e3), (15, 25e3), (0, 50e3)):
    drop = set(zip(*climb_rows.filter((pl.col("gain") < g) | (pl.col("dol5") < dmin)).select(["day", "row"]).to_dict(as_series=False).values()))
    X = S1.filter(~((pl.col("det") == "running") & pl.struct(["day", "row"]).map_elements(lambda s: (s["day"], s["row"]) in drop, return_dtype=pl.Boolean)))
    show(f"S1 + drop climb gain<{g} or $5m<{dmin:.0f} (n={len(drop)}; lower bound)", X)
