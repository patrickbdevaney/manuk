#!/usr/bin/env python3 -I
"""FL.P1.2.b: the 81-call trace-mix p50 with the FL.P1.2 lazy realm (default) vs MANUK_LAZY_REALM=0 (eager), interleaved.

Each rep r in 1..R, arm order alternating per rep: one caged `harness.py run --arms engine-proc-full --ns 1 --runs 1` cell per arm
(one agent, the 8 frozen traces = the W7.P1 81-call mix). Per-call client wall ms comes from CONC_CALLS_OUT (one file per cell).
Per run: p50 of all calls, and p50 per op (observe/navigate/act/find/type). Bands are min-max over the R per-run p50s.
Rows (TSV, chrome_ver first) go to stdout and to OUTDIR/mix-ab.tsv; per-cell call files go to OUTDIR/calls/.
No pass/fail bar: this is a measurement (the node gate is 3-run bands, pinned chrome_ver, interleaved, per-call split).
usage: fl_p1_2_b_mix_ab.py [R=3] [OUTDIR=docs/sprint/fl/p1-2b]"""
import os, sys, subprocess, statistics, collections
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3
OUT = pos[1] if len(pos) > 1 else os.path.join(ROOT, "docs/sprint/fl/p1-2b")
CALLS = os.path.join(OUT, "calls"); os.makedirs(CALLS, exist_ok=True)
HARNESS = os.path.join(HERE, "harness.py")

def cell(arm, r):
    """One caged engine-proc-full N=1 cell with the given realm arm; returns the list of per-call ms and the call count."""
    env = dict(os.environ, MANUK_LAZY_REALM="0" if arm == "eager" else "1")
    f = os.path.join(CALLS, f"{arm}-r{r}.tsv")
    if os.path.exists(f): os.remove(f)
    env["CONC_CALLS_OUT"] = f
    rowf = os.path.join(OUT, f"cell-{arm}-r{r}.tsv")
    if os.path.exists(rowf): os.remove(rowf)
    # -I keeps bench/conc (which has a bisect.py) off sys.path so the stdlib random/bisect import wins; HERE is appended, not prepended.
    snippet = "import sys, runpy, statistics; sys.path.append(sys.argv[1]); sys.argv = sys.argv[2:]; runpy.run_path(sys.argv[0], run_name='__main__')"
    subprocess.run([sys.executable, "-I", "-c", snippet, HERE, HARNESS, "run", "--arms", "engine-proc-full", "--ns", "1", "--runs", "1", "--out", rowf],
                   env=env, check=True)
    rows = [l.rstrip("\n").split("\t") for l in open(f)]
    # columns: chrome_ver arm n run agent trace step_kind phase op ms
    return [(OPMAP.get(row[8], row[8]), float(row[9])) for row in rows]

OPS = ("observe", "navigate", "act", "find", "type")
# harness op names -> the W7.P1 mix names (27 calls per run: 11 observe, 9 navigate, 5 act, 1 find, 1 type; x3 runs = the 81)
OPMAP = {"snap": "observe", "nav": "navigate", "click": "act", "find": "find", "type": "type"}
per_run = {"lazy": [], "eager": []}; pooled = {"lazy": [], "eager": []}; per_op_run = {"lazy": collections.defaultdict(list), "eager": collections.defaultdict(list)}
n_calls = {}
lines = ["chrome_ver\trep\tarm\tcalls\tmix_p50_ms\t" + "\t".join(f"{o}_p50_ms" for o in OPS)]
for r in range(1, R + 1):
    for arm in (("lazy", "eager") if r % 2 == 1 else ("eager", "lazy")):
        calls = cell(arm, r)
        ms = [m for _, m in calls]
        n_calls.setdefault(arm, set()).add(len(ms))
        p = statistics.median(ms); per_run[arm].append(p); pooled[arm] += ms
        ops = collections.defaultdict(list)
        for op, m in calls: ops[op].append(m)
        split = [statistics.median(ops[o]) if ops.get(o) else None for o in OPS]
        for o, v in zip(OPS, split):
            if v is not None: per_op_run[arm][o].append(v)
        lines.append(f"{cv}\t{r}\t{arm}\t{len(ms)}\t{p:.3f}\t" + "\t".join(f"{v:.3f}" if v is not None else "-" for v in split))
        print(lines[-1], flush=True)

band = lambda v: f"{statistics.median(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
lines.append(f"{cv}\tsummary\tlazy\tmix\tp50 {band(per_run['lazy'])} ms (per-run, 27 calls each)")
lines.append(f"{cv}\tsummary\tlazy\tmix_pooled\tp50 {statistics.median(pooled['lazy']):.2f} ms over {len(pooled['lazy'])} calls")
lines.append(f"{cv}\tsummary\teager\tmix\tp50 {band(per_run['eager'])} ms (per-run, 27 calls each)")
lines.append(f"{cv}\tsummary\teager\tmix_pooled\tp50 {statistics.median(pooled['eager']):.2f} ms over {len(pooled['eager'])} calls")
for o in OPS:
    for arm in ("lazy", "eager"):
        if per_op_run[arm][o]: lines.append(f"{cv}\tsummary\t{arm}\t{o}\tp50 {band(per_op_run[arm][o])} ms")
lines.append(f"{cv}\tsummary\tcalls\tper_cell\t{sorted(n_calls.get('lazy', set()) | n_calls.get('eager', set()))}")
print("\n".join(lines[-(4 + 2 * len(OPS) + 1):]), flush=True)
open(os.path.join(OUT, "mix-ab.tsv"), "w").write("\n".join(lines) + "\n")
