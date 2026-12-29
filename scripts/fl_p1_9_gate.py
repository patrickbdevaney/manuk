#!/usr/bin/env python3 -I
"""FL.P1.9 gate: docs/sprint/fl/p1-9/type-attrib.tsv is a pinned 3-run, two-arm per-stage attribution of the mix's `type` call. Recomputed here
from the per-call rows: for each call, wall - (named stages + the no-op floor), and type_dispatch - (engine sub-stages); the median over the calls
of each arm x run is within 0.5 ms (per call, because a sum of per-stage medians is not the median of the sums when a stage is bimodal). Paired A/B: the cut stage (type_keys) bands are disjoint, on below off (off = MANUK_NO_KEYDOWN_QUIET=1).
--mutate=<stage> drops that stage from the sums (the red proof); --mutate=ab swaps the arms; --mutate=pin|runs|doc break those."""
import os, sys, collections, statistics
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
TOP = ["ask_overhead", "type_pre_call", "type_post_call", "type_tree_resolve", "type_reach", "type_gate", "type_snapshot", "type_submit",
       "type_settle", "type_effect_diff", "webmcp_poll"]
SUB = ["type_focus", "type_select_all", "type_keys", "type_beforeinput", "type_input_event", "type_input_relayout",
       "type_trailing_events", "type_final_relayout"]
lines = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-9/type-attrib.tsv")]
head = lines[0]; rows = [dict(zip(head, l)) for l in lines[1:]]
if mut == "pin": rows[0]["chrome_ver"] = "145.0.7632.999"
if mut == "runs": rows = [r for r in rows if r["run"] != "3"]
if mut == "ab":
    for r in rows: r["arm"] = {"on": "off", "off": "on"}[r["arm"]]
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
if mut == "doc": doc = doc.replace("## 7.4.", "## 7.4x.")
bad = []
if any(r["chrome_ver"] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
missing = [s for s in TOP + SUB + ["type_dispatch", "wall"] if s not in head]
if missing: bad.append(f"missing columns {missing}")
d = collections.defaultdict(list)
for r in rows: d[(r["arm"], int(r["run"]))].append(r)
if sorted(d) != [(a, n) for a in ("off", "on") for n in (1, 2, 3)]: bad.append("need arms on/off x runs 1,2,3")
keys = collections.defaultdict(list); worst = 0.0
for k, calls in sorted(d.items()):
    if missing: break
    if len(calls) < 10: bad.append(f"{k}: only {len(calls)} calls")
    wres, dres = [], []
    for c in calls:
        sub = sum(float(c[s]) for s in SUB if s != mut)
        tot = sum(float(c[s]) for s in TOP if s != mut) + sub + 0.10
        wres.append(float(c["wall"]) - tot); dres.append(float(c["type_dispatch"]) - sub)
    w, x = statistics.median(wres), statistics.median(dres)
    worst = max(worst, abs(w), abs(x))
    if abs(w) > 0.5: bad.append(f"{k}: median per-call wall residual {w:.2f}")
    if abs(x) > 0.5: bad.append(f"{k}: median per-call dispatch residual {x:.2f}")
    keys[k[0]].append(statistics.median(float(c["type_keys"]) for c in calls))
on, off = keys["on"], keys["off"]
if not (on and off and max(on) < min(off)): bad.append(f"A/B: type_keys on {on} not wholly below off {off}")
if not any(l.startswith("## 7.4.") for l in doc.splitlines()): bad.append("LIGHTPANDA-GAP.md has no section 7.4")
if pin not in doc: bad.append("doc lacks chrome_ver")
print("FAIL: " + "; ".join(bad) if bad else f"PASS ({len(d)} arm x run cells, per-call residual medians <= {worst:.2f} ms, type_keys on {max(on):.2f} < off {min(off):.2f}, chrome_ver {pin})")
sys.exit(1 if bad else 0)
