r"""D3: the DECLARED selection rule over the dev24b holdout screen S1-S4 (DECLARATION.md section 3).
Among S1-S4 with dev24b d_prec_v1_lb > 0 and d_volume_pct <= +8, take the largest d_recall_lb (tie: larger
d_prec_v1_lb). If none qualifies, take the largest min(d_prec_v1_lb, d_recall_lb) and mark it a non-qualifier.
usage: python -X utf8 select.py  -> prints and writes selected.json"""
import json, os
HERE = os.path.dirname(os.path.abspath(__file__))
rows = {}
for line in open(os.path.join(HERE, "holdout.jsonl")):
    r = json.loads(line)
    name = os.path.basename(r["model"].rstrip("\\/"))
    if name in ("S1", "S2", "S3", "S4") and r["days"] == 24:
        rows[name] = r  # last run of each trial wins (there is one)
assert sorted(rows) == ["S1", "S2", "S3", "S4"], sorted(rows)
q = [n for n, r in rows.items() if r["d_prec_v1_lb"] > 0 and r["d_volume_pct"] <= 8]
if q:
    pick = max(q, key=lambda n: (rows[n]["d_recall_lb"], rows[n]["d_prec_v1_lb"]))
    qual = True
else:
    pick = max(rows, key=lambda n: min(rows[n]["d_prec_v1_lb"], rows[n]["d_recall_lb"]))
    qual = False
out = {"selected": pick, "qualifies": qual, "rateA": rows[pick]["rateA"], "rateB": rows[pick]["rateB"], "screen": rows}
json.dump(out, open(os.path.join(HERE, "selected.json"), "w"), indent=1)
print(json.dumps({k: out[k] for k in ("selected", "qualifies", "rateA", "rateB")}))
