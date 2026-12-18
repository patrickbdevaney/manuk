#!/usr/bin/env python3 -I
"""FL.P1.2 gate: a script-less tiny page, lazy realm (default) vs MANUK_LAZY_REALM=0 (eager), same binary, interleaved.

Per rep r in 1..R, for arm in (lazy, eager) [order alternates per rep]:
  latency: one manuk-mcp --backend engine --agent-profile=full process, 5 untimed warm-ups + N timed navigates (distinct URLs)
           of the tiny script-less page; client wall p50.
  memory:  5 agent processes (the N=5 proc arm), one navigate each to the same page, 0.5 s, PSS per agent (smaps_rollup).
PASS iff: lazy latency band (min-max of the R p50s) is disjoint from and >= 5 ms below the eager band (eager.min - lazy.max >= 5),
AND lazy PSS band max < 13.69 (below the W7.P2.b 13.75 [13.69-13.77] band) and below the eager PSS band.
--mutate=eager runs the "lazy" arm with MANUK_LAZY_REALM=0 too (the red case). Rows (TSV, chrome_ver first) on stdout.
usage: fl_p1_2_ab.py [R=3] [N=200] [--mutate=eager]"""
import os, sys, time, threading, statistics
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import harness
cv = harness.pin()
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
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
def env_of(arm): return {"MANUK_LAZY_REALM": "0"} if arm == "eager" or (arm == "lazy" and mut == "eager") else {"MANUK_LAZY_REALM": "1"}
def pss(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def latency(arm, r):
    c = harness.Stdio(CMD, env_of(arm)); c.hello(); walls = []
    try:
        for i in range(N + 5):
            t0 = time.perf_counter(); text, err = c.tool("navigate", {"url": f"{base}/{arm}{r}p{i}"}); walls.append((time.perf_counter() - t0) * 1000)
            if err: sys.exit(f"navigate failed: {text}")
    finally: c.close()
    return statistics.median(walls[5:])
def memory(arm):
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio(CMD, env_of(arm)); c.hello(); cl.append(c); c.tool("navigate", {"url": f"{base}/m{i}"})
        time.sleep(0.5)
        return sum(pss(c.p.pid) for c in cl) / 5
    finally:
        for c in cl: c.close()
lat, mem = {"lazy": [], "eager": []}, {"lazy": [], "eager": []}
print("chrome_ver\trep\tarm\tnavigate_p50_ms\tpss_mb_per_agent_n5")
for r in range(R):
    for arm in (("lazy", "eager") if r % 2 == 0 else ("eager", "lazy")):
        l = latency(arm, r); m = memory(arm); lat[arm].append(l); mem[arm].append(m)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'lazy' and mut else ''}\t{l:.3f}\t{m:.2f}", flush=True)
band = lambda v: f"{statistics.median(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
gap = min(lat["eager"]) - max(lat["lazy"])
ok_lat = gap >= 5.0
ok_mem = max(mem["lazy"]) < 13.69 and max(mem["lazy"]) < min(mem["eager"])
for k in ("lazy", "eager"): print(f"{cv}\tsummary\t{k}\tp50 {band(lat[k])} ms\tpss {band(mem[k])} MB")
print(f"{cv}\tlatency_gap_ms\t{gap:.3f}\t{'PASS' if ok_lat else 'FAIL'}")
print(f"{cv}\tpss_outside_13.75_band\t{max(mem['lazy']):.2f}\t{'PASS' if ok_mem else 'FAIL'}")
print("PASS" if ok_lat and ok_mem else "FAIL"); sys.exit(0 if ok_lat and ok_mem else 1)
