#!/usr/bin/env python3 -I
"""W7.P3.b gate: lean 40-task pass band not below full band; harness grid lean MB and p50 not above full outside bands.
Rows: SCOREBOARD runs 101-103 (arms manuk-lean / manuk, suite 69903c7d), docs/sprint/w7/p3b/grid-*.tsv. --mutate: lean loses 8 tasks' passes."""
import csv, os, sys, collections
ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.."))
PIN = os.environ["MANUK_CHROME_PIN"]; mutate = "--mutate" in sys.argv; bad = []
per = collections.defaultdict(lambda: collections.defaultdict(int)); n_ok = 0
for r in csv.DictReader(open(f"{ROOT}/docs/sprint/SCOREBOARD.tsv"), delimiter="\t"):
    if r["arm"] in ("manuk", "manuk-lean") and r["run"] in ("101", "102", "103") and r["suite_hash"][:8] == "69903c7d" and r["chrome_ver"] == PIN:
        p = int(r["pass"])
        if mutate and r["arm"] == "manuk-lean" and int(r["task"][1:]) % 5 == 0: p = 0
        per[r["arm"]][r["run"]] += p
band = {a: (min(v.values()), max(v.values())) for a, v in per.items()}
print("pass per-run bands (of 40):", band)
if band["manuk-lean"][1] < band["manuk"][0]: bad.append(f"lean pass band {band['manuk-lean']} entirely below full {band['manuk']}")
for f in ("scorecard", "imgheavy"):
    g = collections.defaultdict(list)
    for r in csv.DictReader(open(f"{ROOT}/docs/sprint/w7/p3b/grid-{f}.tsv"), delimiter="\t"):
        if r["chrome_ver"] != PIN: bad.append("chrome_ver mismatch"); continue
        g[(r["arm"], r["n"])].append(r)
    for n in ("1", "5"):
        for k in ("p50_ms", "peak_pss_mb"):
            fv = [float(r[k]) for r in g[("engine-proc-full", n)]]; lv = [float(r[k]) for r in g[("engine-proc-lean", n)]]
            if min(lv) > max(fv): bad.append(f"{f} N={n} {k}: lean {min(lv)}.. above full max {max(fv)}")
print("RED: " + "; ".join(bad) if bad else "GREEN"); sys.exit(1 if bad else 0)
