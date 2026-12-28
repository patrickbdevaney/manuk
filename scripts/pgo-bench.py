#!/usr/bin/env python3
"""PEAK.3: paired interleaved per-PHASE cpu_ms, base vs pgo, held-out fixtures only (not in the training set).
Usage: pgo-bench.py base=BIN pgo=BIN   (env PEAK3_RUNS=3). Prints min-max per phase; MOVED only if bands don't overlap.
A failing/absent binary prints FAILED (red control: pass /bin/false)."""
import os, re, subprocess, sys
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIX = ["bulma", "cloudflare", "vercel", "github"]   # = pgo-build.sh MEASURE
runs = int(os.environ.get("PEAK3_RUNS", "3"))
cfgs = [a.split("=", 1) for a in sys.argv[1:]]
rx = re.compile(r"RENDER PHASE name=(\S+) ms=([\d.]+) cpu_ms=(\d+)")
for f in FIX:
    d = {n: {} for n, _ in cfgs}; bad = set()
    for _ in range(runs):
        for n, b in cfgs:
            p = subprocess.run([b, "render", f"file://{ROOT}/demo/www/pages/{f}.html", "--gui-path", "-o", "/tmp/pgo-bench.png"],
                               capture_output=True, text=True, env=dict(os.environ, MANUK_RENDER_PHASES="1"))
            ph = rx.findall(p.stderr + p.stdout)
            if p.returncode != 0 or not ph: bad.add(n); continue
            tot = 0
            for name, ms, cpu in ph: d[n].setdefault(name, []).append(int(cpu)); tot += int(cpu)
            d[n].setdefault("TOTAL", []).append(tot)
    for n in bad: print(f"FAILED {f} {n}")
    if len(bad) or len(d) < 2: continue
    (a, _), (b, _) = cfgs[0], cfgs[1]
    for ph in d[a]:
        if ph not in d[b]: continue
        A, B = sorted(d[a][ph]), sorted(d[b][ph])
        if A[-1] < 30 and ph != "TOTAL": continue
        v = "MOVED" if (B[-1] < A[0] or B[0] > A[-1]) else "in band"
        print(f"{f:10s} {ph:36s} {a} {A[0]}-{A[-1]}  {b} {B[0]}-{B[-1]}  {v}")
