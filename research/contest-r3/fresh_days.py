r"""The fresh validation day list for merge-r3 (val-fresh47): the newest 47 Validation sessions
(2024-07-01..2025-03-31, the val referee's window) that are in neither Train, judge nor val47,
each checked for complete data. Reads only file presence/manifests, no labels or scores."""
import gzip, json, os, sys
VAL = r"E:\sw-contest\val"
REFD = os.path.join(VAL, "referee-val", "days")
TAPE = r"E:\sw-cache\engine-a\research\stockwatcher\archive-5y"
V2 = r"C:\sw-derived\v2-cache\v1"
def lst(p):
    return [l.strip() for l in open(p) if l.strip() and not l.startswith("#")]
allv = lst(os.path.join(VAL, "all-val.txt"))
val47 = set(lst(os.path.join(REFD, "val47.txt")))
train = set(lst(os.path.join(REFD, "train.txt")))
judge = set(lst(r"E:\sw-wt\contest-referee\referee\days\judge.txt"))
cands = sorted(d for d in allv if d not in val47 and d not in train and d not in judge)
print("validation sessions", len(allv), "not in val47/train/judge", len(cands))
# windows (labels) for validation days
import csv
wd = {}
with gzip.open(os.path.join(V2, "labels", "validation", "windows.csv.gz"), "rt") as f:
    for r in csv.DictReader(f):
        wd[r["day"]] = wd.get(r["day"], 0) + 1
halts = set()
with open(os.path.join(VAL, "inputs", "halts-val.csv"), encoding="utf-8") as f:
    next(f)
    for line in f:
        halts.add(line[:10])
rows = []
for d in reversed(cands):
    chk = {}
    m = os.path.join(TAPE, d, "manifest.json")
    chk["tape"] = os.path.exists(m)
    if chk["tape"]:
        mj = json.load(open(m, encoding="utf-8"))
        chk["syms"] = len(mj.get("symbols", {}))
        chk["events"] = sum(int(s.get("events", 0)) for s in mj["symbols"].values())
        chk["swa"] = sum(1 for n in os.listdir(os.path.join(TAPE, d)) if n.endswith(".swa"))
    chk["raw_bars"] = os.path.exists(os.path.join(TAPE, "daily-bars", "raw", f"{d}.json"))
    dd = os.path.join(V2, "days", d)
    chk["v2"] = os.path.isdir(dd) and all(os.path.exists(os.path.join(dd, p)) for p in ("tod_agg.parquet", "syms.parquet"))
    chk["v2_files"] = len(os.listdir(dd)) if os.path.isdir(dd) else 0
    chk["inputs"] = all(os.path.exists(os.path.join(VAL, "inputs", s, f"{d}.{e}")) for s, e in (("tod", "json"), ("tod-agg", "tsv"), ("rw2", "json")))
    chk["windows"] = wd.get(d, 0)
    chk["halts"] = d in halts
    rows.append((d, chk))
for d, c in rows[:70]:
    print(d, c)
ev = sorted(c["events"] for _, c in rows if c.get("tape"))
print("events p10/p50", ev[len(ev)//10], ev[len(ev)//2])
