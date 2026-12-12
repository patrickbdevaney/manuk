#!/usr/bin/env python3 -I
"""W7.P2.a ceiling check: can ANY decoded-image lever move engine-proc-full N=5 MB per agent (peak PSS / 5)?
Arms (one binary, 6 interleaved runs each): default, img1px (MANUK_IMG_MAX_PX=1: every raster decoded to one pixel, the most a
downscale/release policy could save), dedup0 (MANUK_STYLE_DEDUP=0: a known memory change, the instrument's positive control).
Exit 0 = the finding holds: img1px is NOT disjoint below default AND the control IS detected.
--mutate uses the control arm as the baseline and the default arm as the candidate (a real, measured effect): must exit 1."""
import csv, os, sys
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
rows = list(csv.DictReader(open(os.path.join(ROOT, "docs/sprint/w7/p2a/img-ceiling.tsv")), delimiter="\t"))
assert len({r["chrome_ver"] for r in rows}) == 1 and all(r["n"] == "5" and r["success"] == "1.0" for r in rows), "mixed chrome_ver / failed traces"
def arm(name):
    v = [float(r["peak_pss_mb"]) / 5 for r in rows if r["lever_arm"] == name]
    assert len(v) == 6, f"{name}: {len(v)} runs, need 6"
    return v
base, img, ctl = arm("default"), arm("img1px"), arm("dedup0")
for n, v in (("default", base), ("img1px", img), ("dedup0", ctl)):
    print("%-8s MB/agent mean %.1f [%.1f-%.1f]" % (n, sum(v) / 6, min(v), max(v)))
cand, ref = (base, ctl) if "--mutate" in sys.argv else (img, base)
moves = max(cand) < min(ref); detects = min(ctl) > max(base)
print("image ceiling moves the peak: %s; control detected: %s" % (moves, detects))
ok = not moves and detects; print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
