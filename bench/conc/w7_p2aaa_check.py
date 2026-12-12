#!/usr/bin/env python3 -I
"""W7.P2.a.a.a gate: engine-proc-full N=5 MB per agent (peak PSS / 5), 3 runs x 2 invocations per arm, one binary:
layout-box Vec trim ON vs MANUK_BOX_TRIM=0. Prints both verdicts: the same-binary one (candidate band entirely below the
off-arm band; decides the exit code) and the node row's written band 46.1 [43.3-48.7] (reported, NOT the exit code).
--mutate hands the off-arm rows to the candidate and must exit 1. Inputs: docs/sprint/w7/p2aaa/grid-trim{1,0}[-repeat].tsv."""
import csv, os, sys
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
def band(arm):
    r = []
    for f in (f"grid-trim{arm}.tsv", f"grid-trim{arm}-repeat.tsv"):
        r += list(csv.DictReader(open(os.path.join(ROOT, "docs/sprint/w7/p2aaa", f)), delimiter="\t"))
    assert len(r) == 6 and len({x["chrome_ver"] for x in r}) == 1 and all(x["n"] == "5" and x["success"] == "1.0" for x in r)
    v = [float(x["peak_pss_mb"]) / 5 for x in r]; return min(v), sum(v) / len(v), max(v)
cand = band(0 if "--mutate" in sys.argv else 1); base = band(0)
print("candidate MB/agent min/mean/max %.1f/%.1f/%.1f  off-arm %.1f/%.1f/%.1f" % (cand[0], cand[1], cand[2], *base))
print("vs the node row's band 43.3-48.7: %s" % ("outside" if cand[1] < 43.3 else "INSIDE (row's gate not met)"))
ok = cand[2] < base[0]; print("PASS (same binary)" if ok else "FAIL (same binary)"); sys.exit(0 if ok else 1)
