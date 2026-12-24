#!/usr/bin/env python3 -I
"""FL.P1.2.b.a.a gate: docs/sprint/fl/p1-2b/a2-dispatch.tsv has 3 pinned runs x click1/click2; per run and call the named dispatch
sub-stages (recomputed here) sum to dispatch_p50 within 0.5 ms. --mutate=<stage> drops a stage from the sum (red proof); --mutate=pin / runs break the pin / run count."""
import os, sys, collections
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
SUB = ["act_verify_landing", "act_pre_click", "act_click_event", "act_click_settle", "fetch_join_total",
       "pre_load", "load_async", "finish_loading", "service_websockets"]
rows = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-2b/a2-dispatch.tsv")][1:]
rows = [r for r in rows if r[1].isdigit()]
if mut == "pin": rows[0][0] = "145.0.7632.999"
if mut == "runs": rows = [r for r in rows if r[1] != "3"]
bad = []
if any(r[0] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
if sorted({int(r[1]) for r in rows}) != [1, 2, 3]: bad.append("need runs 1,2,3")
d = collections.defaultdict(dict)
for r in rows: d[(r[1], r[2])][r[3]] = float(r[4])
if sorted({k[1] for k in d}) != ["click1", "click2"]: bad.append("need click1 and click2")
for k, v in sorted(d.items()):
    miss = [s for s in SUB + ["dispatch_p50"] if s not in v]
    if miss: bad.append(f"{k}: missing {miss}"); continue
    sub = sum(v[s] for s in SUB if s != mut)
    if abs(v["dispatch_p50"] - sub) > 0.5: bad.append(f"{k}: dispatch {v['dispatch_p50']:.2f} vs subsum {sub:.2f}")
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
if "## 7.2." not in doc: bad.append("no section 7.2")
print("FAIL: " + "; ".join(bad) if bad else f"PASS ({len(d)} cells, sub-stages sum to dispatch within 0.5 ms, chrome_ver {pin})")
sys.exit(1 if bad else 0)
