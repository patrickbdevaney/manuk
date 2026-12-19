#!/usr/bin/env python3 -I
"""FL.D1.2 gate: cap the SpiderMonkey helper threads on the agent path. Arm "on" = MANUK_JS_HELPERS=1 (embedder
pool of one thread, forkpool.rs), arm "off" = MANUK_JS_HELPERS=0 (SpiderMonkey's stock pool, 8 "JS Helper" threads
on this box). Same binary, interleaved, R reps (alternating order). Three measurements, one row each per rep:
  threads   : threads of a live agent after one navigate (N=1), by name (/proc/PID/task/*/comm)
  mb        : PSS per agent, engine-proc-full N=5 on the /heavy fixture (as FL.P1.6)
  p50       : tiny script-less page, client-wall navigate p50 over N timed navigates (as FL.P1.3)
PASS iff: on threads <= 8 (max over reps) AND off threads are the stock count AND the mb bands are disjoint with
on below off AND the on p50 is not worse than off (the bands overlap, or on's mean is lower).
--mutate runs the "on" arm with MANUK_JS_HELPERS=0 as well (the red case: threads and MB must then fail the gate).
usage: fl_d1_2_ab.py [R=3] [N=200] [--mutate]
Rows: chrome_ver first."""
import os, sys, time, threading, statistics
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import harness, fixtures
cv = harness.pin()
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
tiny = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=tiny.serve_forever, daemon=True).start()
tiny_base = f"http://127.0.0.1:{tiny.server_address[1]}"
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
heavy_base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3; N = int(pos[1]) if len(pos) > 1 else 200
mut = "--mutate" in sys.argv
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]
def env_of(arm):
    if arm == "off" or (arm == "on" and mut):
        return {"MANUK_JS_HELPERS": "0"}
    return {"MANUK_JS_HELPERS": "1"}
def threads_by_name(pid):
    names = {}
    for t in os.listdir(f"/proc/{pid}/task"):
        try: n = open(f"/proc/{pid}/task/{t}/comm").read().strip()
        except OSError: continue
        names[n] = names.get(n, 0) + 1
    return sum(names.values()), names.get("JS Helper", 0)
def pss(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def cell_threads(arm):
    c = harness.Stdio(CMD, env_of(arm))
    try:
        c.hello()
        text, err = c.tool("navigate", {"url": tiny_base + f"/t{arm}"})
        if err: sys.exit(f"navigate failed: {text}")
        time.sleep(0.5)
        return threads_by_name(c.p.pid)
    finally: c.close()
def cell_mb(arm):
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio(CMD, env_of(arm)); c.hello(); cl.append(c)
            text, err = c.tool("navigate", {"url": heavy_base + "/heavy"})
            if err: sys.exit(f"navigate failed: {text}")
        time.sleep(0.5)
        return sum(pss(c.p.pid) for c in cl) / 5
    finally:
        for c in cl: c.close()
def cell_p50(arm, r):
    c = harness.Stdio(CMD, env_of(arm)); c.hello(); walls = []
    try:
        for i in range(N + 5):
            t0 = time.perf_counter(); text, err = c.tool("navigate", {"url": f"{tiny_base}/{arm}{r}p{i}"}); walls.append((time.perf_counter() - t0) * 1000)
            if err: sys.exit(f"navigate failed: {text}")
    finally: c.close()
    return statistics.median(walls[5:])
tag = lambda arm: f"{arm}(mutant)" if arm == "on" and mut else arm
order = lambda r: ("on", "off") if r % 2 == 0 else ("off", "on")
res = {"mb": {"on": [], "off": []}, "p50": {"on": [], "off": []}, "threads": {"on": [], "off": []}}
print("chrome_ver\trep\tmetric\tarm\tvalue")
for r in range(R * 2):
    for arm in order(r):
        tot, helpers = cell_threads(arm); res["threads"][arm].append((tot, helpers))
        print(f"{cv}\t{r+1}\tthreads\t{tag(arm)}\t{tot} (JS Helper {helpers})", flush=True)
    for arm in order(r):
        v = cell_mb(arm); res["mb"][arm].append(v)
        print(f"{cv}\t{r+1}\tmb_per_agent_n5_heavy\t{tag(arm)}\t{v:.2f}", flush=True)
    for arm in order(r):
        v = cell_p50(arm, r); res["p50"][arm].append(v)
        print(f"{cv}\t{r+1}\tnavigate_p50_ms_n{N}\t{tag(arm)}\t{v:.3f}", flush=True)
band = lambda v: f"{statistics.mean(v):.3f} [{min(v):.3f}-{max(v):.3f}]"
for arm in ("on", "off"):
    print(f"{cv}\tsummary\tmb_per_agent_n5_heavy\t{tag(arm)}\t{band(res['mb'][arm])} MB")
    print(f"{cv}\tsummary\tnavigate_p50_ms_n{N}\t{tag(arm)}\t{band(res['p50'][arm])} ms")
    print(f"{cv}\tsummary\tthreads_total\t{tag(arm)}\t{max(t for t, _ in res['threads'][arm])} max, {min(t for t, _ in res['threads'][arm])} min")
thr_ok = max(t for t, _ in res["threads"]["on"]) <= 8
off_stock = min(t for t, _ in res["threads"]["off"]) >= 14
mb_ok = max(res["mb"]["on"]) < min(res["mb"]["off"])
on50, off50 = res["p50"]["on"], res["p50"]["off"]
overlap = min(on50) <= max(off50) and min(off50) <= max(on50)
p50_ok = overlap or statistics.mean(on50) < statistics.mean(off50)
checks = {"threads_on_le_8": thr_ok, "threads_off_stock": off_stock, "mb_disjoint_lower": mb_ok, "p50_not_worse": p50_ok}
for k, v in checks.items(): print(f"{cv}\tcheck\t{k}\t{'PASS' if v else 'FAIL'}")
ok = all(checks.values())
print(f"{cv}\tverdict\tFL.D1.2\t{'PASS' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
