#!/usr/bin/env python3 -I
"""FL.J2.c.b analysis: count disjoint-band sites in docs/sprint/fl/JS-POLICY-none-recheck.tsv (baseline vs none).
usage: analyze_none_recheck.py docs/sprint/fl/JS-POLICY-none-recheck.tsv
Disjoint-slower under none = min(none runs) > max(baseline runs); disjoint-faster = max(none) < min(baseline).
Exits 1 when no site has 5 numeric runs per tier (red: every row TIMEOUT/ERR)."""
import sys, collections, statistics

d = collections.defaultdict(lambda: collections.defaultdict(list))
for line in open(sys.argv[1]).read().splitlines()[1:]:
    f = line.split("\t")
    d[f[2]][f[0]].append(f[4])
slow = fast = overlap = bad = 0
sb = sn = 0.0
ratios = []
flagged = []
for u, t in d.items():
    if len(t["baseline"]) != 5 or len(t["none"]) != 5:
        bad += 1
        continue
    if any(not x.replace(".", "", 1).isdigit() for x in t["baseline"] + t["none"]):
        bad += 1
        continue
    b = [float(x) for x in t["baseline"]]
    n = [float(x) for x in t["none"]]
    mb, mn = statistics.median(b), statistics.median(n)
    sb += mb
    sn += mn
    ratios.append(mn / mb)
    if min(n) > max(b):
        slow += 1
        flagged.append((u, "SLOW", round(mb), round(mn)))
    elif max(n) < min(b):
        fast += 1
        flagged.append((u, "FAST", round(mb), round(mn)))
    else:
        overlap += 1
print(f"sites={len(d)} bad={bad} disjoint_none_slower={slow} disjoint_none_faster={fast} overlapping={overlap}")
if not ratios:
    sys.exit("FAIL: no site has 5 numeric runs per tier (red: every row TIMEOUT/ERR)")
print(f"sum of per-site medians baseline={sb:.0f} none={sn:.0f} ratio={sn / sb:.3f} (+{(sn / sb - 1) * 100:.1f}%); median per-site ratio={statistics.median(ratios):.3f}")
for r in flagged:
    print(*r)
