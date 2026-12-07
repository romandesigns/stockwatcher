r"""merge-r3b choice (JUDGE only): merge-r2's +12-15 % climb entries split finer, and S1 what-ifs at 13/13.5/14 % (lower bounds)."""
exec(open("judge_sim.py", encoding="utf-8").read().split("show(\"S0")[0])
S1 = Ac.filter(~((pl.col("det") == "followup") & pl.col("on_climb")))
CR = Ac.filter((pl.col("det") == "running") & pl.col("on_climb")).join(climb_rows.select(["day", "row", "gain"]), on=["day", "row"], how="left")
CR = CR.with_columns((pl.col("gain") * 2).floor().truediv(2).alias("g"))
print(CR.filter(pl.col("g") < 15).group_by("g").agg(pl.len().alias("n"), (pl.col("v1") == "hit").mean().mul(100).round(1).alias("v1"),
      ((pl.col("label_2") == 1).sum() / ((pl.col("label_2") == 1) | (pl.col("label_2") == 0)).sum()).mul(100).round(1).alias("good")).sort("g"))
for g in (13, 13.5, 14, 15):
    drop = set(zip(*climb_rows.filter(pl.col("gain") < g).select(["day", "row"]).to_dict(as_series=False).values()))
    X = S1.filter(~((pl.col("det") == "running") & pl.struct(["day", "row"]).map_elements(lambda s: (s["day"], s["row"]) in drop, return_dtype=pl.Boolean)))
    show(f"S1 + climb >= {g} % (lower bound)", X)
