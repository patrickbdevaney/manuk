#!/usr/bin/env python3
"""FL.P1.10 gate over the committed rows in docs/sprint/fl/p1-10/.

settle-ab.tsv: every `on` row's settle sum <= 0.3 ms and every `off` row above it (3 runs x 2 clicks).
grid.tsv: with the fold on the `late` trace (and every trace) passes in full; under the fold-with-pending-work
mutant (`always`) `late` fails. c1-late.tsv: the same for the late-fetch fixture.
--mutate=pin|sum|runs|grid|mutant drops or corrupts one input and must turn the gate red."""
import csv, os, sys

D = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs/sprint/fl/p1-10")
PIN, BAR = "145.0.7632.116", 0.3
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)


def rows(name):
    with open(os.path.join(D, name)) as f:
        return list(csv.DictReader(f, delimiter="\t"))


ab, grid, c1 = rows("settle-ab.tsv"), rows("grid.tsv"), rows("c1-late.tsv")
if mut == "pin":
    ab[0]["chrome_ver"] = "0"
elif mut == "sum":
    next(r for r in ab if r["arm"] == "on")["sum_ms"] = "1.2"
elif mut == "runs":
    ab = [r for r in ab if r["run"] != "3"]
elif mut == "grid":
    next(r for r in grid if r["fold"] == "default" and r["trace"] == "late")["pass"] = "0/1"
elif mut == "mutant":
    for r in grid:
        if r["fold"] == "always":
            r["pass"] = "{0}/{0}".format(r["n"])

bad = []
if any(r["chrome_ver"] != PIN for r in ab + grid + c1):
    bad.append("a row is not on the pinned chrome_ver")
for arm in ("on", "off"):
    got = [r for r in ab if r["arm"] == arm]
    if len(got) != 6:
        bad.append(f"{arm}: {len(got)} rows, want 3 runs x 2 clicks")
    for r in got:
        if (float(r["sum_ms"]) <= BAR) != (arm == "on"):
            bad.append(f"{arm} run {r['run']} {r['call']}: settle sum {r['sum_ms']} ms against bar {BAR}")


def full(v):
    a, b = v.split("/")
    return a == b and int(b) > 0


for n in ("1", "5"):
    on = [r for r in grid if r["fold"] == "default" and r["n"] == n]
    if "late" not in {r["trace"] for r in on} or not all(full(r["pass"]) for r in on):
        bad.append(f"grid N={n} fold on: not every trace passes")
    red = [r for r in grid if r["fold"] == "always" and r["n"] == n and r["trace"] == "late"]
    if not red or full(red[0]["pass"]):
        bad.append(f"grid N={n}: the fold-with-pending-work mutant did not fail `late`")
late = lambda fold: [r["content_in_act_result"] for r in c1 if r["fold"] == fold and r["fixture"].startswith(("late-", "fetch-"))]
if not late("default") or set(late("default")) != {"1"} or set(late("always")) != {"0"}:
    bad.append("c1 late fixtures: want all landed with the fold on and none under the mutant")

print("\n".join(bad) if bad else "PASS")
sys.exit(1 if bad else 0)
