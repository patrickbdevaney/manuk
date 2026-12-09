#!/usr/bin/env python3 -I
"""W7.P2.b gate: tiny-page (/form) PSS per agent at N=5 (proc arm) of the candidate binary must fall outside (below) the
band of a baseline binary. Usage: w7_p2b_check.py BASE_BIN [--mutate]   (--mutate uses BASE_BIN as the candidate too -> must FAIL)"""
import os, sys, re, subprocess
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
def run(binp):
    env = dict(os.environ, MANUK_MCP_BIN=binp)
    out = subprocess.run([sys.executable, "-I", f"{HERE}/w7_p2b_form.py", "--reps", "3", "--arms", "engine-proc-full"], capture_output=True, text=True, env=env).stdout
    return [float(x) for x in re.findall(r"MB_per_agent=([\d.]+)", out)]
base_bin = sys.argv[1]; cand = base_bin if "--mutate" in sys.argv else f"{ROOT}/target/release/manuk-mcp"
b = run(base_bin); c = run(cand)
print(f"base band {min(b):.2f}-{max(b):.2f}; candidate band {min(c):.2f}-{max(c):.2f} MB/agent")
ok = max(c) < min(b); print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
