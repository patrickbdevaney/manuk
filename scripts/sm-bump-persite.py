#!/usr/bin/env python3
"""Per-site gate for an SM bump tri-band (W7.S4.c.b.a): the raw 3-run band includes the apple.com-EMPTY mode
(W7.S4.a.c), wide enough to hide the loss of a site, so compare each site against itself where it was reached.

RED if, for any (site, metric) measured on the old pin: the site is reached in none of the new runs, or the
median of the new reached runs is more than --tol below the old pin's minimum.

usage: python3 -I scripts/sm-bump-persite.py OLD_TRIBAND.tsv OLD_SM_PREFIX NEW_RUN.tsv NEW_RUN.tsv NEW_RUN.tsv
"""
import collections, csv, statistics, sys

METRICS, TOL = ("shape", "m2_rate", "a11y_f1"), 0.5
old_path, sm, *runs = sys.argv[1:]
if len(runs) != 3:
    sys.exit("need exactly 3 new run files")

def add(into, row):
    if row["m1_status"] == "OK":
        for m in METRICS:
            if row[m]:
                into[(row["cat"], m)].append(float(row[m]))

old, new, vers = collections.defaultdict(list), collections.defaultdict(list), set()
for r in csv.DictReader(open(old_path), delimiter="\t"):
    if r["sm"].startswith(sm):
        vers.add(r["chrome_ver"]); add(old, r)
for p in runs:
    for r in csv.DictReader(open(p), delimiter="\t"):
        vers.add(r["chrome_ver"]); add(new, r)
if len(vers) != 1:
    sys.exit(f"mixed chrome_ver {sorted(vers)}")
if not old:
    sys.exit(f"no rows for sm {sm}")
red = 0
for k in sorted(old):
    got = new.get(k)
    bad = not got or statistics.median(got) < min(old[k]) - TOL
    red += bad
    print(f"{'RED ' if bad else 'ok  '}{k[0]:8} {k[1]:8} old[{min(old[k]):.1f},{max(old[k]):.1f}] new {got}")
print(f"{'RED' if red else 'GREEN'}: {red} of {len(old)} (site, metric) pairs below; chrome_ver={vers.pop()}")
sys.exit(1 if red else 0)
