#!/usr/bin/env python3 -I
"""FL.P1.12: capture the peak-moment heap on the /heavy trace (navigate + click, one manuk-mcp agent, engine, full profile).
Per run: one agent under peakheap.so (writes OUT/runK/{peak,now}.{live,smaps}) and one without it, whose Pss_Anon is
sampled from outside, to show what the tracker itself changes. usage: run.py OUTDIR [R=3]   MANUK_MCP_BIN=<unstripped -p build>"""
import os, signal, subprocess, sys, threading, time, types
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.append(os.path.dirname(HERE))  # append: bench/conc/bisect.py shadows the stdlib
import harness, fixtures
out = os.path.abspath(sys.argv[1]); R = int(sys.argv[2]) if len(sys.argv) > 2 else 3
cv = harness.pin()
so = os.path.join(out, "peakheap.so"); os.makedirs(out, exist_ok=True)
subprocess.run(["gcc", "-O2", "-Wall", "-shared", "-fPIC", "-o", so, os.path.join(HERE, "peakheap.c"), "-ldl", "-lpthread"], check=True)
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]

def rollup(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss_Anon:"): return int(l.split()[1])
    return 0

def trace(c):
    """the scorecard's own /heavy trace (fixtures.TRACES["heavy"]) through the harness's own Agent."""
    a = harness.Agent(types.SimpleNamespace(surface="manuk", shared_proc=None), 0, base, None, [])
    a.cli = c
    if not a.run_trace(fixtures.TRACES["heavy"]): sys.exit("heavy trace expectation unmet")

def arm(env):
    c = harness.Stdio(CMD, env); c.hello()
    return c

print("chrome_ver\trun\tarm\tpeak_pss_anon_kb\tafter_pss_anon_kb")
for r in range(1, R + 1):
    d = os.path.join(out, f"run{r}"); os.makedirs(d, exist_ok=True)
    for f in os.listdir(d): os.unlink(os.path.join(d, f))
    c = arm({}); hi = [0]; stop = threading.Event()
    def watch():
        while not stop.is_set():
            hi[0] = max(hi[0], rollup(c.p.pid)); time.sleep(0.001)
    t = threading.Thread(target=watch); t.start()
    try:
        trace(c); time.sleep(0.5); after = rollup(c.p.pid)
    finally:
        stop.set(); t.join(); c.close()
    print(f"{cv}\t{r}\tplain\t{hi[0]}\t{after}", flush=True)
    c = arm({"LD_PRELOAD": so, "PEAKHEAP_OUT": d})
    try:
        trace(c); time.sleep(0.5)
        os.kill(c.p.pid, signal.SIGUSR2)
        for _ in range(600):
            if os.path.exists(os.path.join(d, "done")): break
            time.sleep(0.05)
        else: sys.exit("tracker never dumped")
    finally:
        c.close()
    m = {k: open(os.path.join(d, k + ".live")).readline() for k in ("peak", "now")}
    kv = {k: dict(x.split("=") for x in v.split()[1:]) for k, v in m.items()}
    print(f"{cv}\t{r}\ttracked\t{int(kv['peak']['anon_kb']) - int(kv['peak']['own_kb'])}\t{int(kv['now']['anon_kb']) - int(kv['now']['own_kb'])}", flush=True)
