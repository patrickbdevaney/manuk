#!/usr/bin/env python3 -I
"""FL.0.a.c gate: fl_0_a_c_gate.py ROWS.tsv [MUTANT.tsv]  (rows written by fl_0_a_c_think_gap.py).

Green only if all of:
  1. every row carries chrome_ver == MANUK_CHROME_PIN (no unpinned or mixed-version comparison);
  2. 3+ interleaved reps, each arm at think 0 and think 50 once per rep, every trace passing (success == 1);
  3. DRIFT REPORT (not a pass/fail check): the think-0 rows are compared with the FL.0.a.a zero-gap band (engine 13.5-17.3 ms,
     Lightpanda 2.4-3.5 ms, docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md) and printed. A non-overlap means that band is STALE at
     HEAD, not that this pair is invalid; it is a follow-up (re-band), so it is printed as DRIFT;
  4. the gap is UNTIMED: for every rep, p50(think-50) - p50(think-0) < 25 ms (a gap billed to calls adds ~50 ms);
  5. the gap is APPLIED: median over reps of (wall_50 - wall_0) >= 0.8 * 0.05 s * actions_50.
MUTANT.tsv (optional) replaces the engine think-50 row of rep 1 before the checks: it must turn the gate RED on check 4.
The mutant file's row keeps its own chrome_ver, so check 1 also sees it.
Exit 0 only if every check passes. Prints the zero-gap and think-gap p50 bands for AGENT-SCORECARD / FINISH-LINE."""
import os, sys, statistics as st, collections
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
args = [a for a in sys.argv[1:] if not a.startswith("--")]
if not args: sys.exit("usage: fl_0_a_c_gate.py ROWS.tsv [MUTANT.tsv]")

def load(p):
    L = [l.rstrip("\n").split("\t") for l in open(p)]
    hdr = L[0]; return [dict(zip(hdr, r)) for r in L[1:] if r and r[0]]

rows = load(args[0])
if len(args) > 1:  # the mutant: its engine think-50 cell is swapped into rep 1 (same arm, same rep, same think)
    mut = load(args[1])[0]
    rows = [mut if (r["arm"] == "engine-proc-full" and r["think_ms"] == "50" and r["run"] == "1") else r for r in rows]

bad = []
ARM = {"engine-proc-full": "engine", "lightpanda-mcp": "lightpanda"}
BAND = {"engine": (13.5, 17.3), "lightpanda": (2.4, 3.5)}  # FL.0.a.a zero-gap re-band (AGENT-SCORECARD-N1.md)
if any(r["chrome_ver"] != pin for r in rows): bad.append("a row is not at MANUK_CHROME_PIN")
for r in rows:
    if r["arm"] not in ARM: bad.append(f"unknown arm {r['arm']}")
by = collections.defaultdict(list)
for r in rows: by[(ARM.get(r["arm"], r["arm"]), int(float(r["think_ms"])))].append(r)
for arm in ("engine", "lightpanda"):
    for think in (0, 50):
        cell = by.get((arm, think), [])
        reps = sorted(r["run"] for r in cell)
        if len(cell) < 3 or len(set(reps)) != len(cell): bad.append(f"{arm} think={think}: need 3+ distinct reps, have {reps}")
        if any(float(r["success"]) != 1.0 for r in cell): bad.append(f"{arm} think={think}: a trace failed (success < 1)")

def p50s(arm, think): return [float(r["p50_ms"]) for r in by.get((arm, think), [])]
for arm in ("engine", "lightpanda"):
    z = p50s(arm, 0)
    if not z: continue
    lo, hi = BAND[arm]
    if max(z) < lo or min(z) > hi: print(f"DRIFT: {arm} zero-gap p50 {min(z):.2f}-{max(z):.2f} does not overlap the FL.0.a.a band {lo}-{hi} (stale band at this HEAD)")
    zr = {r["run"]: float(r["p50_ms"]) for r in by.get((arm, 0), [])}; tr = {r["run"]: float(r["p50_ms"]) for r in by.get((arm, 50), [])}
    paired = [tr[k] - zr[k] for k in sorted(set(zr) & set(tr))]  # every rep, not the median: one billed rep must not hide
    if paired and max(paired) >= 25: bad.append(f"{arm}: think-50 p50 is {max(paired):+.1f} ms over its zero-gap rep: the gap is billed to calls (not untimed)")

for arm in ("engine", "lightpanda"):
    z = {r["run"]: r for r in by.get((arm, 0), [])}; t = {r["run"]: r for r in by.get((arm, 50), [])}
    common = sorted(set(z) & set(t))
    if not common: continue
    deltas = [float(t[k]["wall_s"]) - float(z[k]["wall_s"]) for k in common]
    need = [0.8 * 0.05 * int(t[k]["actions"]) for k in common]
    if st.median(deltas) < st.median(need): bad.append(f"{arm}: the gap was not applied: wall grew {st.median(deltas):.2f} s, need >= {st.median(need):.2f} s")

def band(v): return f"{st.median(v):.2f} [{min(v):.2f}-{max(v):.2f}]" if v else "n/a"
print(f"chrome_ver {pin}")
for arm in ("engine", "lightpanda"):
    print(f"| {arm} | zero-gap (think 0) p50 ms | {band(p50s(arm, 0))} |")
    print(f"| {arm} | think-gap (think 50) p50 ms | {band(p50s(arm, 50))} |")
print("GATE", "RED: " + "; ".join(bad) if bad else "GREEN")
sys.exit(1 if bad else 0)
