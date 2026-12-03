#!/usr/bin/env python3
"""Compares two ingest-bench digests (crates/server/src/market_ingest_digest.rs).

    python tools/latency/compare-digests.py <digest dir A> <digest dir B> [--ignore k1,k2,...]

Exit 0 when every output is identical, 1 otherwise. `--ignore` names JSON keys that carry wall
time rather than market state (`key`, or `parent.key` for a key only under `parent`) (stamps a frame takes when it is built or emitted); they are
dropped from both sides before frames and snapshots are compared, and the report says which
keys were ignored. Hash-only kinds (chart increments, quotes updates, the price-alert inputs) are
compared by count and SHA-256 and cannot be normalized, so they must match byte for byte.
"""
import json
import sys
from collections import defaultdict


def load_frames(d):
    by = defaultdict(list)
    with open(f"{d}/frames.tsv", encoding="utf-8") as f:
        for line in f:
            seq, kind, text = line.rstrip("\n").split("\t", 2)
            by[kind].append((int(seq), text))
    return by


def load_tsv(path):
    out = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            out.append(line.rstrip("\n"))
    return out


def strip(v, ignore, parent=None):
    """Drops ignored keys: `key` anywhere, `parent.key` only in an object held (directly or in
    a list) under `parent`."""
    if isinstance(v, dict):
        return {
            k: strip(x, ignore, k)
            for k, x in v.items()
            if k not in ignore and f"{parent}.{k}" not in ignore
        }
    if isinstance(v, list):
        return [strip(x, ignore, parent) for x in v]
    return v


def norm(text, ignore):
    try:
        return json.dumps(strip(json.loads(text), ignore), sort_keys=True)
    except (json.JSONDecodeError, ValueError):
        return text


def first_diff(a, b, path="$"):
    if type(a) is not type(b):
        return f"{path}: {str(a)[:120]} != {str(b)[:120]}"
    if isinstance(a, dict):
        for k in sorted(set(a) | set(b)):
            if k not in a or k not in b:
                return f"{path}.{k}: only in {'A' if k in a else 'B'}"
            d = first_diff(a[k], b[k], f"{path}.{k}")
            if d:
                return d
        return None
    if isinstance(a, list):
        if len(a) != len(b):
            return f"{path}: length {len(a)} != {len(b)}"
        for i, (x, y) in enumerate(zip(a, b)):
            d = first_diff(x, y, f"{path}[{i}]")
            if d:
                return d
        return None
    return None if a == b else f"{path}: {str(a)[:120]} != {str(b)[:120]}"


def explain(ta, tb, ignore):
    try:
        return first_diff(strip(json.loads(ta), ignore), strip(json.loads(tb), ignore))
    except (json.JSONDecodeError, ValueError):
        return f"text differs: {ta[:120]!r} vs {tb[:120]!r}"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    ignore = set()
    for i, a in enumerate(sys.argv):
        if a == "--ignore" and i + 1 < len(sys.argv):
            ignore = set(sys.argv[i + 1].split(","))
    if len(args) < 2:
        print(__doc__)
        return 2
    if "--ignore" in sys.argv:
        args = [a for a in args if a != sys.argv[sys.argv.index("--ignore") + 1]]
    A, B = args[0], args[1]
    da = json.load(open(f"{A}/digest.json", encoding="utf-8"))
    db = json.load(open(f"{B}/digest.json", encoding="utf-8"))
    ok = True
    print(f"A: {A} (lanes {da['lanes']})\nB: {B} (lanes {db['lanes']})")
    if ignore:
        print(f"ignored keys (wall time): {', '.join(sorted(ignore))}")
    for side, d in (("A", da), ("B", db)):
        if d["frames_lagged"]:
            print(f"!! {side}: the digest's receiver lagged by {d['frames_lagged']} frames")
            ok = False
    fa, fb = load_frames(A), load_frames(B)
    kinds = sorted(set(da["frames"]) | set(db["frames"]))
    print(f"\n{'frames':28} {'A n':>10} {'B n':>10}  result")
    for k in kinds:
        a, b = da["frames"].get(k), db["frames"].get(k)
        an, bn = (a or {}).get("n", 0), (b or {}).get("n", 0)
        if a and b and a["sha256"] == b["sha256"]:
            res = "identical"
        elif k in fa or k in fb:
            la = [(s, norm(t, ignore)) for s, t in fa.get(k, [])]
            lb = [(s, norm(t, ignore)) for s, t in fb.get(k, [])]
            if la == lb:
                res = "identical after ignoring wall-time keys" if ignore else "identical (normalized)"
            else:
                ok = False
                i = next((i for i, (x, y) in enumerate(zip(la, lb)) if x != y), min(len(la), len(lb)))
                if i < min(len(la), len(lb)):
                    (sa, _), (sb, _) = la[i], lb[i]
                    why = explain(fa[k][i][1], fb[k][i][1], ignore) if sa == sb else f"seq {sa} vs {sb}"
                    res = f"DIFFER at #{i} (seq {sa}): {why}"
                else:
                    res = f"DIFFER: lengths {len(la)} vs {len(lb)}"
        else:
            ok = False
            res = "DIFFER (hash-only kind)"
        print(f"{k:28} {an:>10} {bn:>10}  {res}")
    ia, ib = da["alert_inputs"], db["alert_inputs"]
    same = ia == ib
    ok &= same
    print(f"\n{'alert inputs':28} {ia['n']:>10} {ib['n']:>10}  {'identical' if same else 'DIFFER'}")
    aa, ab = load_tsv(f"{A}/alerts.tsv"), load_tsv(f"{B}/alerts.tsv")
    same = aa == ab
    ok &= same
    print(f"{'runner notices + tags':28} {len(aa):>10} {len(ab):>10}  {'identical' if same else 'DIFFER'}")
    if not same:
        i = next((i for i, (x, y) in enumerate(zip(aa, ab)) if x != y), min(len(aa), len(ab)))
        print(f"   first difference at line {i}:\n   A {aa[i][:200] if i < len(aa) else '-'}\n   B {ab[i][:200] if i < len(ab) else '-'}")
    sa = dict(l.split("\t", 1) for l in load_tsv(f"{A}/snapshots.tsv"))
    sb = dict(l.split("\t", 1) for l in load_tsv(f"{B}/snapshots.tsv"))
    bad = []
    for k in sorted(set(sa) | set(sb)):
        x, y = sa.get(k), sb.get(k)
        if x == y:
            continue
        if x is not None and y is not None:
            parts_x, parts_y = x.split("\\n"), y.split("\\n")
            if len(parts_x) == len(parts_y) and all(
                norm(p, ignore) == norm(q, ignore) for p, q in zip(parts_x, parts_y)
            ):
                continue
            why = next(
                (explain(p, q, ignore) for p, q in zip(parts_x, parts_y) if norm(p, ignore) != norm(q, ignore)),
                "line count differs",
            )
        else:
            why = "missing on one side"
        bad.append((k, why))
    ok &= not bad
    print(f"{'final snapshots':28} {len(sa):>10} {len(sb):>10}  {'identical' if not bad else f'{len(bad)} DIFFER'}")
    for k, why in bad[:20]:
        print(f"   {k}: {why}")
    print("\nRESULT:", "IDENTICAL" if ok else "DIFFERENT")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
