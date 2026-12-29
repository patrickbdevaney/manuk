#!/usr/bin/env python3 -I
"""FL.P1.9.a gate: docs/sprint/fl/p1-9/quiet-input.tsv (bench/conc/fl_p1_9_type_attrib.py with FL_P19_OFF=MANUK_NO_QUIET_INPUT) is a pinned
3-run two-arm A/B of the mix's `type` call. Per arm x run the median over calls of type_input_event + type_beforeinput + type_focus: every on run
is below every off run (disjoint bands) and the median on run is <= 50% of the median off run.
--mutate=ab swaps the arms (red), --mutate=half puts the on arm at 60% of off (red), --mutate=pin|runs break those."""
import os, sys, collections, statistics
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
CUT = ["type_input_event", "type_beforeinput", "type_focus"]
lines = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-9/quiet-input.tsv")]
rows = [dict(zip(lines[0], l)) for l in lines[1:]]
if mut == "pin": rows[0]["chrome_ver"] = "145.0.7632.999"
if mut == "runs": rows = [r for r in rows if r["run"] != "3"]
if mut == "ab":
    for r in rows: r["arm"] = {"on": "off", "off": "on"}[r["arm"]]
bad = []
if any(r["chrome_ver"] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
d = collections.defaultdict(list)
for r in rows: d[(r["arm"], int(r["run"]))].append(sum(float(r[s]) for s in CUT))
if sorted(d) != [(a, n) for a in ("off", "on") for n in (1, 2, 3)]: bad.append("need arms on/off x runs 1,2,3")
if any(len(v) < 10 for v in d.values()): bad.append("fewer than 10 calls in a cell")
on = sorted(statistics.median(v) for k, v in d.items() if k[0] == "on")
off = sorted(statistics.median(v) for k, v in d.items() if k[0] == "off")
if mut == "half" and off: on = [0.6 * x for x in off]
if not (on and off and max(on) < min(off)): bad.append(f"A/B bands overlap: on {on} off {off}")
if on and off and statistics.median(on) > 0.5 * statistics.median(off):
    bad.append(f"fall below 50%: on {statistics.median(on):.2f} off {statistics.median(off):.2f}")
print("FAIL: " + "; ".join(bad) if bad else
      f"PASS (input+beforeinput+focus on {statistics.median(on):.2f} [{on[0]:.2f}-{on[-1]:.2f}] vs off {statistics.median(off):.2f} [{off[0]:.2f}-{off[-1]:.2f}] ms, chrome_ver {pin})")
sys.exit(1 if bad else 0)
