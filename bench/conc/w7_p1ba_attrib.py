#!/usr/bin/env python3 -I
"""W7.P1.b.a: where a tiny-page navigate call's wall time goes, stage by stage, and the sum check.

R runs x N timed tiny-page navigates (distinct URLs, 5 untimed warm-ups per run) against manuk-mcp --backend engine with
MANUK_PHASE_TIMING on. Per call: client wall ms, and the server's directly-timed stage lines (phase_log) read from stderr.
Disjoint named stages: fetch_join_total, pre_load (drop previous page + GC + malloc_trim), load_async, finish_loading,
service_websockets, settled, nav_fit (cumulative tree+seed+lines+fit), webmcp_poll (= call_total - call_ask: the post-call
tool-list signature round trip). The check, per run, on p50s: |wall - (sum(named) + NOOP_FLOOR)| <= 1 ms, where NOOP_FLOOR is the
bare `unknown tool` round trip (W7.P1.b: 0.08-0.10 ms). Exit 1 on a failed check.
--mutate=<stage> drops that stage from the sum (the red case). usage: w7_p1ba_attrib.py [runs=3] [N=200] [--mutate=stage]
Rows (TSV, chrome_ver first) go to stdout."""
import json, os, re, subprocess, sys, tempfile, threading, time, statistics
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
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
NOOP_FLOOR = 0.10; TOL = 1.0
NAMED = ["fetch_join_total", "pre_load", "load_async", "finish_loading", "service_websockets", "settled", "nav_fit", "webmcp_poll"]
def run_once():
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine", "--agent-profile=full"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errf, env=dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1"), text=True)
    def w(o):
        p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == o.get("id"): return v
    w({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1ba", "version": "0"}}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    walls = []
    for i in range(N + 5):
        t0 = time.perf_counter()
        r = w({"jsonrpc": "2.0", "id": 10 + i, "method": "tools/call", "params": {"name": "navigate", "arguments": {"url": f"{base}/p{i}"}}})
        walls.append((time.perf_counter() - t0) * 1000)
        assert not r["result"].get("isError"), r
    p.kill(); p.wait(); errf.flush()
    calls, cur = [], {}
    for l in open(errf.name):
        m = re.match(r"phase (\S+) ([\d.]+)", l)
        if not m: continue
        k, v = m.group(1), float(m.group(2)); cur[k] = cur.get(k, 0) + v
        if k == "call_total": calls.append(cur); cur = {}
    if len(calls) != N + 5: sys.exit(f"expected {N+5} call_total lines, got {len(calls)}")
    return walls[5:], calls[5:]
med = statistics.median
print("chrome_ver\trun\tstage\tp50_ms")
ok = True
for r in range(R):
    walls, calls = run_once()
    for c in calls: c["webmcp_poll"] = c["call_total"] - c["call_ask"]
    stages = {k: med(c.get(k, 0.0) for c in calls) for k in NAMED}
    used = [k for k in NAMED if k != mut]
    wall = med(walls); named = sum(stages[k] for k in used)
    per_call = med(abs(w_ - (sum(c.get(k, 0.0) for k in used) + NOOP_FLOOR)) for w_, c in zip(walls, calls))
    sess_other = med(c["call_ask"] - c["b_navigate_total"] - c["settled"] - c["nav_fit"] for c in calls)
    eng_other = med(c["b_navigate_total"] - sum(c.get(k, 0) for k in ("fetch_join_total", "pre_load", "load_async", "finish_loading", "service_websockets")) for c in calls)
    transport = med(w_ - c["call_total"] for w_, c in zip(walls, calls))
    for k in NAMED: print(f"{cv}\t{r+1}\t{k}\t{stages[k]:.3f}")
    for k, v in (("session_other(derived)", sess_other), ("engine_other(derived)", eng_other), ("transport_after_call_total(derived)", transport),
                 ("sum_named", named), ("client_wall", wall), ("sum_gap_p50_of_abs_per_call", per_call)):
        print(f"{cv}\t{r+1}\t{k}\t{v:.3f}")
    gap = abs(wall - (named + NOOP_FLOOR))
    print(f"{cv}\t{r+1}\tsum_check_gap\t{gap:.3f}\t{'PASS' if gap <= TOL else 'FAIL'}")
    ok &= gap <= TOL
sys.exit(0 if ok else 1)
