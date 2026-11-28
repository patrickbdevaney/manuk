#!/usr/bin/env python3 -I
"""W7.A0: 3-run bands per (arm, N) from the scripted grid + the Lightpanda arm, as markdown rows."""
import csv, statistics as st, sys, collections
rows = []
for f in sys.argv[1:]:
    rows += list(csv.DictReader(open(f), delimiter="\t"))
g = collections.defaultdict(list)
for r in rows: g[(r["arm"], int(r["n"]))].append(r)
def band(rs, k, nd=1):
    v = [float(r[k]) for r in rs if r[k] not in ("None", "")]
    return "n/a" if not v else f"{st.mean(v):.{nd}f} [{min(v):.{nd}f}-{max(v):.{nd}f}]"
print("| arm | N | runs | success | p50 ms/call | p95 ms/call | cold first-call p50 ms | ok traces/min | peak PSS MB | PSS MB per agent | chrome_ver |")
print("|---|---|---|---|---|---|---|---|---|---|---|")
for (arm, n), rs in sorted(g.items(), key=lambda x: (x[0][1], x[0][0])):
    pa = [dict(peak=float(r["peak_pss_mb"]) / n) for r in rs]
    v = [p["peak"] for p in pa]
    print(f"| {arm} | {n} | {len(rs)} | {band(rs,'success',2)} | {band(rs,'p50_ms')} | {band(rs,'p95_ms')} | {band(rs,'cold_p50_ms')} | {band(rs,'ok_per_min')} | {band(rs,'peak_pss_mb')} | {st.mean(v):.1f} [{min(v):.1f}-{max(v):.1f}] | {rs[0]['chrome_ver']} |")
