#!/usr/bin/env python3 -I
"""FL.J2.c.a analysis: count disjoint-band sites in docs/sprint/fl/JS-POLICY-settle-recheck.tsv.
usage: analyze_recheck.py docs/sprint/fl/JS-POLICY-settle-recheck.tsv
Disjoint-slower = min(baseline runs) > max(full runs); disjoint-faster = max(baseline) < min(full)."""
import sys, collections, statistics

d = collections.defaultdict(lambda: collections.defaultdict(list))
for line in open(sys.argv[1]).read().splitlines()[1:]:
    f = line.split("\t")
    d[f[2]][f[0]].append(f[4])
slow = fast = overlap = bad = 0
sf = sb = 0.0
ratios = []
flagged = []
for u, t in d.items():
    if len(t["full"]) != 5 or len(t["baseline"]) != 5:
        bad += 1
        continue
    if any(not x.replace(".", "").isdigit() for x in t["full"] + t["baseline"]):
        bad += 1
        continue
    f = [float(x) for x in t["full"]]
    b = [float(x) for x in t["baseline"]]
    mf, mb = statistics.median(f), statistics.median(b)
    sf += mf
    sb += mb
    ratios.append(mb / mf)
    if min(b) > max(f):
        slow += 1
        flagged.append((u, "SLOW", round(mf), round(mb)))
    elif max(b) < min(f):
        fast += 1
        flagged.append((u, "FAST", round(mf), round(mb)))
    else:
        overlap += 1
print(f"sites={len(d)} bad={bad} disjoint_baseline_slower={slow} disjoint_baseline_faster={fast} overlapping={overlap}")
if not ratios:
    sys.exit("FAIL: no site has 5 numeric runs per tier (red: every row TIMEOUT/ERR)")
print(f"sum of per-site medians full={sf:.0f} baseline={sb:.0f} ratio={sb / sf:.3f}; median per-site ratio={statistics.median(ratios):.3f}")
for r in flagged:
    print(*r)
