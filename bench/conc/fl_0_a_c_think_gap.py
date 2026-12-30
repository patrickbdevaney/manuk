#!/usr/bin/env python3 -I
"""FL.0.a.c: the A2 think-gap arm. Engine (engine-proc-full) and Lightpanda (lightpanda-mcp) on the SAME scripted 8-trace mix,
N=1, R interleaved reps, each rep run at think 0 ms (the zero-gap instrument, FL.0.a.a band) AND think 50 ms (a fixed untimed
gap before every tool call, for every arm). Each cell is a caged process (bench/conc/harness.py CAGE, 8 GB, no swap).

  python3 -I bench/conc/fl_0_a_c_think_gap.py [R=3] [OUTDIR=docs/sprint/fl/fl0ac] [--mutant]

--mutant re-runs one think-50 engine cell with CONC1_MUTATE=think-timed (the gap is billed to the call). Its row goes to
mutant-rows.tsv; bench/conc/fl_0_a_c_gate.py must go RED on fl0ac-rows.tsv + mutant-rows.tsv.
Rows: harness COLS + think_ms + actions (actions = tool calls in the cell, counted from CONC_CALLS_OUT).
No pass/fail bar here: the node gate is in fl_0_a_c_gate.py."""
import os, sys, json, subprocess, tempfile
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import harness
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
args = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(args[0]) if args else 3
OUT = args[1] if len(args) > 1 else os.path.join(harness.ROOT, "docs/sprint/fl/fl0ac")
os.makedirs(OUT, exist_ok=True)
COLS = harness.COLS + ["think_ms", "actions"]

def calls_file():
    fd, p = tempfile.mkstemp(prefix="fl0ac-calls-"); os.close(fd); os.remove(p); return p

def n_calls(p):
    return sum(1 for _ in open(p)) if os.path.exists(p) else 0

def engine_cell(think, run):
    os.environ["CONC_THINK_MS"] = str(think); cf = calls_file(); os.environ["CONC_CALLS_OUT"] = cf
    r = harness.caged_cell("engine-proc-full", 1, run)  # run = rep index (the harness 'run' column)
    if "infra" in r: raise SystemExit(f"INFRA engine think={think} run={run}: {r['infra']}")
    r["think_ms"] = think; r["actions"] = n_calls(cf)
    return {c: (json.dumps(r[c]) if isinstance(r[c], (dict, list)) else str(r[c])) for c in COLS}

def lp_cell(think, run):
    os.environ["CONC_THINK_MS"] = str(think); cf = calls_file(); os.environ["CONC_CALLS_OUT"] = cf
    tmp = tempfile.mkdtemp(prefix="fl0ac-lp-"); out = os.path.join(tmp, "lp.tsv")
    cmd = harness.CAGE + [sys.executable, "-I", os.path.join(HERE, "w7_lp_arm.py"), "--n", "1", "--runs", "1", "--out", out]
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=1500)
    rows = open(out).read().splitlines()[1:] if os.path.exists(out) else []
    if not rows: raise SystemExit(f"INFRA lightpanda think={think} run={run}: {(p.stderr or p.stdout)[-300:]}")
    vals = dict(zip(harness.COLS, rows[-1].split("\t")))
    vals["think_ms"] = str(think); vals["actions"] = str(n_calls(cf)); vals["run"] = str(run)  # w7_lp_arm numbers its single run 1
    return {c: vals.get(c, "") for c in COLS}

def write(path, rows):
    with open(path, "w") as f:
        f.write("\t".join(COLS) + "\n")
        for r in rows: f.write("\t".join(str(r.get(c, "")) for c in COLS) + "\n")

if __name__ == "__main__":
    mutant = "--mutant" in sys.argv
    rows = []
    for rep in range(1, R + 1):
        # arm and think order alternate per rep, so no arm always runs first or always at the same host phase
        plan = [("engine", 0), ("lightpanda", 0), ("engine", 50), ("lightpanda", 50)] if rep % 2 else \
               [("lightpanda", 50), ("engine", 50), ("lightpanda", 0), ("engine", 0)]
        for arm, think in plan:
            r = engine_cell(think, rep) if arm == "engine" else lp_cell(think, rep)
            rows.append(r)
            print(f"rep={rep} {arm} think={think} p50={r['p50_ms']} p95={r['p95_ms']} actions={r['actions']} wall={r['wall_s']} success={r['success']}", flush=True)
    write(os.path.join(OUT, "fl0ac-rows.tsv"), rows)
    if mutant:
        os.environ["CONC1_MUTATE"] = "think-timed"
        m = engine_cell(50, 1)
        write(os.path.join(OUT, "mutant-rows.tsv"), [m])
        print(f"MUTANT engine think=50 (gap billed to calls) p50={m['p50_ms']} wall={m['wall_s']}", flush=True)
