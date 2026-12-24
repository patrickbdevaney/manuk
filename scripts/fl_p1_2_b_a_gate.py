#!/usr/bin/env python3 -I
"""FL.P1.2.b.a gate: docs/sprint/fl/p1-2b/a-attrib.tsv is a pinned 3-run per-stage attribution of the walk click (CLICK1/CLICK2) and, per run
and call, the named stages + the no-op floor sum to the client wall within 1 ms (recomputed here from the stage rows, not trusted from the
residual row). LIGHTPANDA-GAP.md section 7.1 cites it. --mutate=<stage> drops a stage from the recomputed sum (the red proof);
--mutate=doc / --mutate=pin / --mutate=runs break the doc / the pin / the run count."""
import os, sys, collections
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
rows = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-2b/a-attrib.tsv")][1:]
rows = [r for r in rows if r[1].isdigit()]
if mut == "pin": rows[0][0] = "145.0.7632.999"
if mut == "runs": rows = [r for r in rows if r[1] != "3"]
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
if mut == "doc": doc = doc.replace("## 7.1.", "## 7.1x.")
META = {"wall_p50", "sum_named+floor", "residual_p50", "worst_single_call_residual"}
bad = []
if any(r[0] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
if sorted({int(r[1]) for r in rows}) != [1, 2, 3]: bad.append("need runs 1,2,3")
d = collections.defaultdict(dict)
for r in rows: d[(r[1], r[2])][r[3]] = float(r[4])
if sorted({k[1] for k in d}) != ["click1", "click2"]: bad.append("need click1 and click2")
for k, v in sorted(d.items()):
    named = {s: x for s, x in v.items() if s not in META}
    if len(named) < 10: bad.append(f"{k}: only {len(named)} stages"); continue
    tot = sum(x for s, x in named.items() if s != mut) + 0.10
    if abs(v["wall_p50"] - tot) > 1.0: bad.append(f"{k}: wall {v['wall_p50']:.2f} vs named+floor {tot:.2f}")
if not any(l.startswith("## 7.1.") for l in doc.splitlines()): bad.append("LIGHTPANDA-GAP.md has no section 7.1")
if pin not in doc: bad.append("doc lacks chrome_ver")
print("FAIL: " + "; ".join(bad) if bad else f"PASS ({len(d)} run x call cells, stages sum to wall within 1 ms, chrome_ver {pin})")
sys.exit(1 if bad else 0)
