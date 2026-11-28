#!/usr/bin/env python3 -I
"""W7.A0: task pass + tokens per task for manuk vs cdp-layer from SCOREBOARD rows (own suite 69903c7d, pin only, Haiku).
Latest row per (arm, task, run) wins (a later partial re-run replaces earlier rows for that key). Raw pass, NOT engine-attributed:
SCOREBOARD rows carry no relay traces, so h1_attrib cannot run on them (follow-up W7.A0.a)."""
import csv, os, collections, statistics as st
ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.."))
PIN = os.environ["MANUK_CHROME_PIN"]; SUITE = "69903c7d"
last = {}
for r in csv.DictReader(open(f"{ROOT}/docs/sprint/SCOREBOARD.tsv"), delimiter="\t"):
    if r["chrome_ver"] != PIN or r["slice"] != "own" or r["kind"] in ("control", "summary") or r["suite_hash"][:8] != SUITE or r["model"] != "haiku": continue
    if r["arm"] not in ("manuk", "cdp-layer", "playwright"): continue
    k = (r["arm"], r["task"], r["run"])
    if k not in last or r["ts"] > last[k]["ts"]: last[k] = r
print("| arm | run1 | run2 | run3 | tasks passing >=2/3 | tokens/task (in+out+cache_create, mean) [per-run range] | cost USD/task | ts range of the rows |")
print("|---|---|---|---|---|---|---|---|")
for arm in ("manuk", "cdp-layer", "playwright"):
    per = {}; tok = {}; cost = {}; ts = []
    for (a, t, run), r in last.items():
        if a != arm: continue
        per.setdefault(run, {})[t] = r["pass"] == "1"; ts.append(r["ts"])
        tok.setdefault(run, []).append(sum(int(r[c] or 0) for c in ("input_tokens", "output_tokens", "cache_create_tokens"))); cost.setdefault(run, []).append(float(r["cost_usd"] or 0))
    runs = sorted(per)
    cnt = collections.Counter(t for run in runs for t, ok in per[run].items() if ok)
    tm = [st.mean(tok[r]) for r in runs]
    print(f"| {arm} | " + " | ".join(f"{sum(per[r].values())}/{len(per[r])}" for r in runs) + f" | {sum(1 for t in {t for run in runs for t in per[run]} if cnt[t] >= 2)}/{len({t for run in runs for t in per[run]})} | {st.mean(tm):,.0f} [{min(tm):,.0f}-{max(tm):,.0f}] | {st.mean(st.mean(cost[r]) for r in runs):.4f} | {min(ts)[:10]}..{max(ts)[:10]} |")
