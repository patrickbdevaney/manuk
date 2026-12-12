#!/usr/bin/env python3 -I
"""W7.P1.b.a.a: tiny-page navigate, and navigate + observe, client wall p50 for two manuk-mcp binaries, interleaved.

usage: w7_p1baa_ab.py BEFORE_BIN AFTER_BIN [runs=3] [N=200]. 5 untimed warm-ups per run, distinct URLs, no phase
timing. `observe` is measured too because the skipped poll's page settle is paid by the next read, so the pair is
what an agent that reads after every navigate saves. Exit 1 unless every after run's navigate p50 is at least 2.0 ms
below the lowest before run's. TSV (chrome_ver first) on stdout."""
import json, os, statistics, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
before, after = sys.argv[1], sys.argv[2]
R = int(sys.argv[3]) if len(sys.argv) > 3 else 3; N = int(sys.argv[4]) if len(sys.argv) > 4 else 200
def run(binary):
    p = subprocess.Popen([binary, "--backend", "engine", "--agent-profile=full"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, env=dict(os.environ, RUST_LOG="off"), text=True)
    n = [0]
    def rpc(method, params):
        n[0] += 1
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n[0], "method": method, "params": params}) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == n[0]: return v
    def tool(name, args):
        t0 = time.perf_counter(); r = rpc("tools/call", {"name": name, "arguments": args}); ms = (time.perf_counter() - t0) * 1000
        assert not r["result"].get("isError"), r
        return ms
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1baa", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    nav = [tool("navigate", {"url": f"{base}/a{i}"}) for i in range(N + 5)][5:]
    pair = [tool("navigate", {"url": f"{base}/b{i}"}) + tool("observe", {}) for i in range(N + 5)][5:]
    p.kill(); p.wait()
    return statistics.median(nav), statistics.median(pair)
print("chrome_ver\trun\tarm\tnavigate_p50_ms\tnavigate_observe_p50_ms\tload1")
res = {"before": [], "after": []}
for r in range(R):
    for arm, b in (("before", before), ("after", after)):
        nav, pair = run(b); res[arm].append(nav)
        print(f"{cv}\t{r+1}\t{arm}\t{nav:.3f}\t{pair:.3f}\t{os.getloadavg()[0]:.2f}", flush=True)
drop = min(res["before"]) - max(res["after"])
print(f"{cv}\tall\tworst_case_drop_ms\t{drop:.3f}\t{'PASS' if drop >= 2.0 else 'FAIL'}")
sys.exit(0 if drop >= 2.0 else 1)
