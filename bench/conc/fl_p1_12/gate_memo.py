#!/usr/bin/env python3 -I
"""FL.P1.12.a gate: the solve memo no longer keeps its own style copies.
usage: gate_memo.py BASE.md CHG.md   (two `report.py OUTDIR` stdouts: pre-change binary, changed binary)
PASS (exit 0) iff both reports PASS and carry one chrome_ver, and over their 3+ runs:
  the changed 'layout solve memo' holder is <= 3 MB (band max), peak Pss_Anon fell >= 8 MB (means), and the
  bands are disjoint (changed max < base min) for both."""
import re, sys

CELL = r"\s*([\d.]+) \[([\d.]+)-([\d.]+)\] \|"

def load(path):
    t = open(path).read()
    head = re.search(r"chrome_ver=(\S+?); (\d+) runs", t)
    memo = re.search(r"^\| layout solve memo[^|]*\|" + CELL, t, re.M)
    pss = re.search(r"^\| \*\*Pss_Anon[^|]*\|" + CELL, t, re.M)
    if not (head and pss):
        sys.exit(f"{path}: not a report.py output")
    # a holder that is gone altogether has no row
    band = lambda m: tuple(float(x) for x in m.groups()) if m else (0.0, 0.0, 0.0)
    return dict(cv=head[1], runs=int(head[2]), memo=band(memo), pss=band(pss), ok=t.rstrip().endswith("PASS"))

b, c = load(sys.argv[1]), load(sys.argv[2])
checks = {
    "reports PASS": b["ok"] and c["ok"],
    "same chrome_ver": b["cv"] == c["cv"] and b["cv"] != "?",
    "3+ runs": min(b["runs"], c["runs"]) >= 3,
    "memo <= 3 MB": c["memo"][2] <= 3.0,
    "memo bands disjoint": c["memo"][2] < b["memo"][1],
    "Pss_Anon fell >= 8 MB": b["pss"][0] - c["pss"][0] >= 8.0,
    "Pss_Anon bands disjoint": c["pss"][2] < b["pss"][1],
}
for k, v in checks.items():
    print(f"{'ok ' if v else 'RED'}  {k}")
print(f"chrome_ver={c['cv']} memo {b['memo'][0]:.2f} -> {c['memo'][0]:.2f} MB; Pss_Anon {b['pss'][0]:.2f} -> {c['pss'][0]:.2f} MB")
print("PASS" if all(checks.values()) else "FAIL")
sys.exit(0 if all(checks.values()) else 1)
