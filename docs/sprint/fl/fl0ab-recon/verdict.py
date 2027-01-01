#!/usr/bin/env python3 -I
"""FL.0.a.b.a gate. Reads grid.tsv (harness), recon.tsv and timeline.tsv from this directory.
GREEN iff (a) the grid figure (mean peak PSS/agent) is within 5 MB of the largest single-trace peak (fresh agents),
(b) that trace is not /heavy and beats the /heavy-navigate figure by >= gap - 5 MB, and (c) in every grid run the
peak sample has most agents on the named pages. All rows must share one commit and chrome_ver.
`--drop w3c,mdn` removes the named cause from the data and must turn the gate RED."""
import collections, os, statistics as st, sys
HERE = os.path.dirname(os.path.abspath(__file__))
PIN = "145.0.7632.116"
drop = set(sys.argv[sys.argv.index("--drop") + 1].split(",")) if "--drop" in sys.argv else set()


def rows(name):
    lines = open(os.path.join(HERE, name)).read().splitlines()
    return [dict(zip(lines[0].split("\t"), l.split("\t"))) for l in lines[1:]]


grid, rec = rows("grid.tsv"), rows("recon.tsv")
assert {r["chrome_ver"] for r in grid + rec} == {PIN}, "mixed chrome_ver"
assert {r["commit"] for r in grid} == {r["commit"] for r in rec}, "grid and recon are at different commits"
assert len({r["bin_sha"] for r in rec}) == 1, "more than one binary"
assert all(r["success"] == "1.0" for r in grid) and all(r["ok"] == "5/5" for r in rec), "a cell failed"

G = st.mean(float(r["peak_pss_mb"]) / 5 for r in grid)
H = st.mean(float(r["settled_mb_per_agent"]) for r in rec if r["mode"] == "nav")
alone = collections.defaultdict(list)
for r in rec:
    if r["mode"] == "alone" and r["trace"] not in drop:
        alone[r["trace"]].append(float(r["peak_mb_per_agent"]))
top = max(alone, key=lambda k: st.mean(alone[k]))
W = st.mean(alone[top])
big = {"w3c", "mdn"} - drop

peaks = {}
for l in open(os.path.join(HERE, "timeline.tsv")):
    cv, _, _, run, _, tot, _, where = l.rstrip("\n").split("\t")
    if run not in peaks or float(tot) > peaks[run][0]:
        peaks[run] = (float(tot), where.split(","))
on_big = {run: sum(t in big for t in p[1]) for run, p in sorted(peaks.items())}

a = abs(G - W) <= 5
b = top != "heavy" and W - H >= (G - H) - 5
c = bool(on_big) and all(n >= 3 for n in on_big.values())
print(f"chrome_ver={PIN} commit={grid[0]['commit']} bin={rec[0]['bin_sha']}")
print(f"grid {G:.1f} MB/agent; /heavy navigate {H:.1f}; gap {G - H:.1f}; largest single trace '{top}' {W:.1f}; residual {G - W:+.1f}")
print(f"agents on {sorted(big)} at each grid run's peak sample (of 5): {on_big}")
print(f"residual<=5={a} trace-explains-gap={b} peak-on-big-pages={c}")
print("GREEN" if a and b and c else "RED")
sys.exit(0 if a and b and c else 1)
