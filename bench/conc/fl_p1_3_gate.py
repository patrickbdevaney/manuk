#!/usr/bin/env python3 -I
"""FL.P1.3 gate (latency half): tiny page (--page=script: the 1.1-1.2 ms pre_load page; --page=plain: script-less), navigate client-wall p50 with the GC deferred to idle time (default)
vs MANUK_IDLE_GC=0 (eager per-navigation JS_GC), with a 60 ms think gap after each navigate (idle time), same binary, R reps interleaved, N timed navigates each.
PASS iff the skip band (min-max of R p50s) is disjoint from and >= 0.5 ms below the always band. Memory half is
bench/conc/w7_p2_check.py (drop-first steady PSS). --mutate=always runs the "skip" arm eager too (red).
usage: fl_p1_3_gate.py [R=3] [N=200] [--page=script|plain] [--mutate=always]"""
import os, sys, time, threading, statistics
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import harness
cv = harness.pin()
PAGEARG = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--page=")), "script")
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>" + (b"<script>document.title='x'</script>" if PAGEARG == "script" else b"")
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3; N = int(pos[1]) if len(pos) > 1 else 200
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]
def env_of(arm): return {"MANUK_IDLE_GC": "0"} if arm == "always" or (arm == "skip" and mut == "always") else {}
def latency(arm, r):
    c = harness.Stdio(CMD, env_of(arm)); c.hello(); walls = []
    try:
        for i in range(N + 5):
            t0 = time.perf_counter(); text, err = c.tool("navigate", {"url": f"{base}/{arm}{r}p{i}"}); walls.append((time.perf_counter() - t0) * 1000); time.sleep(0.06)
            if err: sys.exit(f"navigate failed: {text}")
    finally: c.close()
    return statistics.median(walls[5:])
lat = {"skip": [], "always": []}
print(f"chrome_ver\trep\tarm\tnavigate_p50_ms\tpage={PAGEARG}")
for r in range(R):
    for arm in (("skip", "always") if r % 2 == 0 else ("always", "skip")):
        l = latency(arm, r); lat[arm].append(l)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'skip' and mut else ''}\t{l:.3f}", flush=True)
band = lambda v: f"{statistics.median(v):.3f} [{min(v):.3f}-{max(v):.3f}]"
gap = min(lat["always"]) - max(lat["skip"])
for k in lat: print(f"{cv}\tsummary\t{k}\tp50 {band(lat[k])} ms")
ok = gap >= 0.5
print(f"{cv}\tlatency_gap_ms\t{gap:.3f}\t{'PASS' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
