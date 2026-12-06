r"""merge-r3 cut selection, part 2 (JUDGE only): where the climb entries' quality and recall sit."""
exec(open("judge_sim.py", encoding="utf-8").read().split("show(\"S0")[0])
show("S0", Ac)
S1 = Ac.filter(~((pl.col("det") == "followup") & pl.col("on_climb")))
CR = Ac.filter((pl.col("det") == "running") & pl.col("on_climb")).join(climb_rows.select(["day", "row", "gain", "dol5"]), on=["day", "row"], how="left")
# ET hour of the climb entry
CR = CR.with_columns(pl.from_epoch(pl.col("a_ns"), time_unit="ns").dt.convert_time_zone("America/New_York").dt.hour().alias("hr"))
CR = CR.with_columns(pl.when(pl.col("gain") < 15).then(pl.lit("g12-15")).when(pl.col("gain") < 20).then(pl.lit("g15-20")).otherwise(pl.lit("g20+")).alias("gb"),
                     pl.when(pl.col("dol5") < 25e3).then(pl.lit("d<25k")).when(pl.col("dol5") < 50e3).then(pl.lit("d25-50k")).otherwise(pl.lit("d50k+")).alias("db"),
                     pl.when(pl.col("hr") < 7).then(pl.lit("h04-07")).when(pl.col("hr") < 8).then(pl.lit("h07-08")).otherwise(pl.lit("h08-0930")).alias("hb"))
# windows caught first by a climb entry in the full stack (not caught by the rest)
rest = Ac.filter(~((pl.col("det") == "running") & pl.col("on_climb")))
fr = set(cx.first_catch(rest)["wid"].to_list())
j = CR.select(["day", "sym", "a_ns", "gb", "db", "hb"]).join(cx.win.select(["wid", "day", "sym", "base_ns", "ign_ns"]), on=["day", "sym"]).filter(
    (pl.col("a_ns") >= pl.col("base_ns") - SA.PRE_BASE) & (pl.col("a_ns") < pl.col("ign_ns")))
j = j.with_columns(pl.col("wid").is_in(list(fr)).not_().alias("uniq"))
W = cx.wd.sum()
def agg(by):
    q = CR.group_by(by).agg(pl.len().alias("n"), (pl.col("v1") == "hit").mean().mul(100).round(1).alias("v1"),
                            ((pl.col("label_2") == 1).sum() / ((pl.col("label_2") == 1) | (pl.col("label_2") == 0)).sum()).mul(100).round(1).alias("good"))
    u = j.filter("uniq").unique(subset=["wid"]).group_by(by).len().rename({"len": "uniq_wins"})
    return q.join(u, on=by, how="left").with_columns((pl.col("uniq_wins") / W * 100).round(2).alias("uniq_rec_pp")).sort(by)
pl.Config.set_tbl_rows(40)
for by in (["gb"], ["db"], ["hb"], ["gb", "db"]):
    print(agg(by))
print("windows", W, "days", cx.D)
