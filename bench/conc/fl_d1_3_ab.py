#!/usr/bin/env python3 -I
"""FL.D1.3 gate: own MCP JSON-RPC loop ("own") vs the rmcp build ("rmcp"), two binaries, interleaved, R reps.
  size : bytes of each binary
  mb   : PSS per agent, engine-proc-full N=5 on the /heavy fixture (as FL.P1.6)
  p50  : tiny script-less page, client-wall navigate p50 over N timed navigates (as FL.P1.3)
Reports 3-run bands only; no pass/fail on MB (the node's note: resident share may be ~0, report honestly).
usage: fl_d1_3_ab.py <rmcp-bin> <own-bin> [R=3] [N=200]   Rows: chrome_ver first."""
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
BIN = {"rmcp": pos[0], "own": pos[1]}
R = int(pos[2]) if len(pos) > 2 else 3; N = int(pos[3]) if len(pos) > 3 else 200
CMDS = {a: [BIN[a], "--backend", "engine", "--agent-profile=full"] for a in BIN}
def env_of(arm): return {}
def pss(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def cell_mb(arm):
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio(CMDS[arm], env_of(arm)); c.hello(); cl.append(c)
            text, err = c.tool("navigate", {"url": heavy_base + "/heavy"})
            if err: sys.exit(f"navigate failed: {text}")
        time.sleep(0.5)
        return sum(pss(c.p.pid) for c in cl) / 5
    finally:
        for c in cl: c.close()
def cell_p50(arm, r):
    c = harness.Stdio(CMDS[arm], env_of(arm)); c.hello(); walls = []
    try:
        for i in range(N + 5):
            t0 = time.perf_counter(); text, err = c.tool("navigate", {"url": f"{tiny_base}/{arm}{r}p{i}"}); walls.append((time.perf_counter() - t0) * 1000)
            if err: sys.exit(f"navigate failed: {text}")
    finally: c.close()
    return statistics.median(walls[5:])
order = lambda r: ("own", "rmcp") if r % 2 == 0 else ("rmcp", "own")
res = {"mb": {"own": [], "rmcp": []}, "p50": {"own": [], "rmcp": []}}
print("chrome_ver\trep\tmetric\tarm\tvalue")
for arm in ("rmcp", "own"): print(f"{cv}\t-\tbinary_bytes\t{arm}\t{os.path.getsize(BIN[arm])}")
for r in range(R):
    for arm in order(r):
        v = cell_mb(arm); res["mb"][arm].append(v)
        print(f"{cv}\t{r+1}\tmb_per_agent_n5_heavy\t{arm}\t{v:.2f}", flush=True)
    for arm in order(r):
        v = cell_p50(arm, r); res["p50"][arm].append(v)
        print(f"{cv}\t{r+1}\tnavigate_p50_ms_n{N}\t{arm}\t{v:.3f}", flush=True)
band = lambda v: f"{statistics.mean(v):.3f} [{min(v):.3f}-{max(v):.3f}]"
for arm in ("rmcp", "own"):
    print(f"{cv}\tsummary\tmb_per_agent_n5_heavy\t{arm}\t{band(res['mb'][arm])} MB")
    print(f"{cv}\tsummary\tnavigate_p50_ms_n{N}\t{arm}\t{band(res['p50'][arm])} ms")
