r"""D3 learned stacker: features from the offered-notice stream only (exact live parity by construction).

For every notice the market offers (Market::offer_notices order), the state of the stream BEFORE it gives a
feature row. notices.jsonl is in offer order EXCEPT Signals crossings, which the referee's sink parks for
rw-mp5-1's 5 s dedup and writes when released; so crossings are left out of the state entirely (the Rust
port ignores them too), and the file order is then exactly the offer order of everything that is used. Candidates are the notices the stack does not send by default
(signals_trigger, halt (watcher), breakout, run). The Rust port (crates/server/src/lstack) replays the same
state machine; tests/parity compares its rows with this file's on recorded days.
"""
import json
import math
import os
import sys
from collections import deque

sys.path.insert(0, r"E:\sw-wt\contest-referee\referee")
import common as C  # noqa: E402  (Train guard)

CAND = {"signals_trigger": 0, "halt": 1, "breakout": 2, "run": 3}
GROUPS = ["signals_trigger", "halt", "breakout", "run", "fast", "running", "followup",
          "pullback", "n1", "f1u"]
IGNORE = {"halted", "resumed", "signals_crossing", "lstack"}
W5 = 300 * 10**9
W30 = 1800 * 10**9
NAMES = (["ckind", "lpx", "tod_min", "from_flag", "seq", "n_all", "n_sent"] + [f"n_{g}" for g in GROUPS]
         + ["s_last", "s_last_sent", "s_first", "r_first", "r_max", "r_min", "r_last", "sent30", "n5", "n30",
            "g_n5", "g_sent5"])
NF = len(NAMES)


def sent_default(j):
    return bool(j.get("sent_default", True))


def day_rows(run_dir, day):
    """Yield (feature list, notice json, offer index) for each candidate notice of the day."""
    C.train_day(day)
    sym = {}
    g = deque()  # (at_ns, sent)
    gsent = 0
    out = []
    with open(os.path.join(run_dir, day, "notices.jsonl"), encoding="utf-8") as f:
        for i, line in enumerate(f):
            j = json.loads(line)
            k = j["kind"]
            if k in IGNORE:
                continue
            t = int(j["at_ns"])
            px = float(j["price"])
            s = j["symbol"]
            st = sym.get(s)
            sent = sent_default(j)
            # expire the market-wide 5-minute window (by this notice's at_ns)
            while g and g[0][0] < t - W5:
                gsent -= g.popleft()[1]
            if k in CAND and not sent and 0.10 <= px <= 25.0:
                lt = datetime_et(t)
                seq = math.nan
                aid = j.get("alert_id") or ""
                if aid.startswith("live:"):
                    try:
                        seq = float(aid.rsplit(":", 1)[1])
                    except ValueError:
                        pass
                ff = j.get("from_flag_pct")
                row = [CAND[k], math.log(px), lt, math.nan if ff is None else float(ff), seq]
                if st is None:
                    row += [0, 0] + [0] * len(GROUPS) + [math.nan] * 7 + [0, 0, 0]
                else:
                    row += [st["n"], st["ns"]] + [st["g"][x] for x in GROUPS]
                    row += [(t - st["last"]) / 1e9, (t - st["last_sent"]) / 1e9 if st["last_sent"] else math.nan,
                            (t - st["first"]) / 1e9, px / st["fpx"] - 1, px / st["mx"] - 1, px / st["mn"] - 1,
                            px / st["lpx"] - 1,
                            int(st["last_sent"] is not None and st["last_sent"] and t - st["last_sent"] <= W30)]
                    q = st["q"]
                    row += [sum(1 for x in q if x >= t - W5), sum(1 for x in q if x >= t - W30)]
                row += [len(g), gsent]
                out.append((row, j, i))
            # update state with this notice (every non-status kind)
            if st is None:
                st = sym[s] = {"n": 0, "ns": 0, "g": {x: 0 for x in GROUPS}, "last": t, "last_sent": None,
                               "first": t, "fpx": px, "mx": px, "mn": px, "lpx": px, "q": deque()}
            st["n"] += 1
            st["ns"] += int(sent)
            if k in st["g"]:
                st["g"][k] += 1
            st["last"] = t
            if sent:
                st["last_sent"] = t
            st["mx"] = max(st["mx"], px)
            st["mn"] = min(st["mn"], px)
            st["lpx"] = px
            st["q"].append(t)
            while st["q"] and st["q"][0] < t - W30:
                st["q"].popleft()
            g.append((t, int(sent)))
            gsent += int(sent)
    return out


def _et_offset_h(d):
    """US Eastern UTC offset (hours) for UTC date d: EDT from the 2nd Sunday of March to the 1st Sunday of
    November (the switch hour is irrelevant here: no session runs at 02:00-07:00 UTC on those Sundays)."""
    import datetime as dt
    y = d.year
    m1 = dt.date(y, 3, 8); m1 += dt.timedelta(days=(6 - m1.weekday()) % 7)
    n1 = dt.date(y, 11, 1); n1 += dt.timedelta(days=(6 - n1.weekday()) % 7)
    return -4 if m1 <= d < n1 else -5


def datetime_et(ns):
    """Minutes since 04:00 ET of the notice's ET day."""
    import datetime as dt
    u = dt.datetime.fromtimestamp(ns // 10**9, tz=dt.timezone.utc)
    sec = ns / 1e9 + _et_offset_h(u.date()) * 3600
    return ((sec % 86400) - 4 * 3600) / 60.0


def online_rule(rows, sa, sb, th_a, th_b, cap_a, cap_b, per_sym=1, gap_s=600):
    """The live pick rule, in offer order over ONE day's candidate rows (feature lists, as day_rows gives):
    a stock with no default-sent alert yet today (n_sent == 0) is first offered to lane B (recall:
    score sb >= th_b, at most cap_b a day); otherwise, or if B declines, lane A (precision: sa >= th_a,
    at most cap_a a day). At most per_sym picks a stock a day, gap_s apart. Returns [(row index, lane)]."""
    ia_nsent = NAMES.index("n_sent")
    na = nb = 0
    ps = {}
    out = []
    for r, (row, sym, t) in enumerate(rows):
        c, last = ps.get(sym, (0, None))
        if c >= per_sym or (last is not None and t - last < gap_s * 10**9):
            continue
        lane = None
        if row[ia_nsent] == 0 and nb < cap_b and sb[r] >= th_b:
            lane = "B"; nb += 1
        elif na < cap_a and sa[r] >= th_a:
            lane = "A"; na += 1
        if lane:
            ps[sym] = (c + 1, t)
            out.append((r, lane))
    return out
