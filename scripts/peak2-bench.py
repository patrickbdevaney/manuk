#!/usr/bin/env python3
"""PEAK.2: paired, interleaved CPU-ms comparison of release-build configs on local fixtures.
Usage: peak2-bench.py name=binary [name=binary ...]   (env PEAK2_RUNS, default 3)
Per fixture and config: process user+sys CPU ms and RENDER PHASES total wall, min-max over runs.
Runs interleave configs (a,b,c,a,b,c,...) so drift hits every arm alike."""
import os, re, resource, subprocess, sys, json
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIX = ["bulma", "cloudflare", "vercel", "github"]
runs = int(os.environ.get("PEAK2_RUNS", "3"))
cfgs = [a.split("=", 1) for a in sys.argv[1:]]
res = {(f, n): [] for f in FIX for n, _ in cfgs}
for f in FIX:
    url = f"file://{ROOT}/demo/www/pages/{f}.html"
    for r in range(runs):
        for n, b in cfgs:
            before = resource.getrusage(resource.RUSAGE_CHILDREN)
            p = subprocess.run([b, "render", url, "--gui-path", "-o", "/tmp/peak2.png"], capture_output=True, text=True,
                               env=dict(os.environ, MANUK_RENDER_PHASES="1"))
            after = resource.getrusage(resource.RUSAGE_CHILDREN)
            m = re.search(r"total_ms=([\d.]+)", p.stderr + p.stdout)
            if p.returncode != 0 or not m:
                print("FAILED", f, n, p.returncode, file=sys.stderr); continue
            cpu = (after.ru_utime - before.ru_utime + after.ru_stime - before.ru_stime) * 1000
            res[(f, n)].append((cpu, float(m.group(1))))
out = {}
for f in FIX:
    for n, _ in cfgs:
        v = res[(f, n)]
        if v:
            c = sorted(x[0] for x in v); w = sorted(x[1] for x in v)
            out[f"{f}/{n}"] = dict(cpu=[c[0], c[len(c)//2], c[-1]], wall=[w[0], w[len(w)//2], w[-1]], n=len(v))
            print(f"{f:11s} {n}: cpu_ms {c[0]:.0f}-{c[-1]:.0f} (med {c[len(c)//2]:.0f})  wall_ms {w[0]:.0f}-{w[-1]:.0f}  n={len(v)}")
json.dump(out, open(os.environ.get("PEAK2_OUT", "/tmp/peak2-bench.json"), "w"), indent=1)
