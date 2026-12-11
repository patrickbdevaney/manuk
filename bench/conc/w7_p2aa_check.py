#!/usr/bin/env python3 -I
"""W7.P2.a.a gate: engine-proc-full N=5 MB per agent (peak PSS / 5), 3 runs per arm: style dedup ON (candidate) vs
MANUK_STYLE_DEDUP=0 (baseline). Exit 0 = candidate band entirely below the baseline band. --mutate hands the baseline
rows to the candidate (the env arm off) and must exit 1.  Inputs: docs/sprint/w7/p2a/grid-dedup{1,0}.tsv (harness `run`)."""
import csv, os, sys
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
def band(f):
    r = list(csv.DictReader(open(os.path.join(ROOT, "docs/sprint/w7/p2a", f)), delimiter="\t"))
    assert len({x["chrome_ver"] for x in r}) == 1 and all(x["n"] == "5" and x["success"] == "1.0" for x in r)
    v = [float(x["peak_pss_mb"]) / 5 for x in r]; return min(v), sum(v) / len(v), max(v)
cand = band("grid-dedup0.tsv" if "--mutate" in sys.argv else "grid-dedup1.tsv"); base = band("grid-dedup0.tsv")
print("candidate MB/agent min/mean/max %.1f/%.1f/%.1f  baseline %.1f/%.1f/%.1f" % (cand + base))
ok = cand[2] < base[0]; print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
