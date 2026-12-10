#!/usr/bin/env python3
"""W7.H5.4.d: per-site class table, frozen 1280x720 Chrome reference vs fully painted 720 px reference.
Usage: scripts/human-scorecard-refcmp.py <frozen-out-dir> <720-out-dir>   (each dir holds rows.json from scripts/human-scorecard.py)
Prints a markdown table: one row per site, class + D per run in both columns, and a summary of how many sites change class.
Reads JSON only; no network, no engine."""
import json, sys
from collections import Counter, defaultdict

def load(d):
    rows = json.load(open(f"{d}/rows.json"))
    per = defaultdict(dict)
    cat = {}
    for r in rows:
        per[r["id"]][r["run"]] = (r["cls"], r["why"])
        cat[r["id"]] = r["cat"]
    chrome = {r["chrome_ver"] for r in rows}
    return per, cat, chrome

def short(v):
    cls, why = v
    if "D=" in why:
        d = why.split("D=")[1].split()[0]
        return f"{cls[:4]} {d}"
    return f"{cls[:4]} ({why.split(':')[0][:14]})"

def main():
    fz, cat, chrome_a = load(sys.argv[1])
    r7, _, chrome_b = load(sys.argv[2])
    assert chrome_a == chrome_b and len(chrome_a) == 1, f"chrome_ver differs or missing: {chrome_a} {chrome_b}"
    (pin,) = chrome_a
    runs = sorted({r for s in fz.values() for r in s})
    print(f"chrome_ver={pin} runs={len(runs)} sites={len(fz)} (cells: class + D, one per run)\n")
    print("| site | cat | frozen 1280x720 (r1 / r2 / r3) | 720 px ref (r1 / r2 / r3) | changed |")
    print("|---|---|---|---|---|")
    changed = 0
    tally = {"frozen": Counter(), "720": Counter()}
    per_run_bands = {"frozen": defaultdict(Counter), "720": defaultdict(Counter)}
    for sid in sorted(fz):
        a = [fz[sid].get(r) for r in runs]
        b = [r7.get(sid, {}).get(r) for r in runs]
        ca = [x[0] if x else "-" for x in a]
        cb = [x[0] if x else "-" for x in b]
        diff = ca != cb
        changed += diff
        for x in a:
            if x: tally["frozen"][x[0]] += 1
        for x in b:
            if x: tally["720"][x[0]] += 1
        fa = " / ".join(short(x) if x else "-" for x in a)
        fb = " / ".join(short(x) if x else "-" for x in b)
        print(f"| {sid} | {cat[sid]} | {fa} | {fb} | {'**yes**' if diff else ''} |")
    print()
    for k in ("frozen", "720"):
        t = tally[k]; n = sum(t.values())
        print(f"{k}: " + ", ".join(f"{c} {t[c]} ({100.0*t[c]/n:.1f}%)" for c in ("usable", "degraded", "broken", "noref") if n) + f"  [of {n} site-runs]")
    print(f"sites whose class sequence (over runs) differs between the columns: {changed} of {len(fz)}")

if __name__ == "__main__":
    main()
