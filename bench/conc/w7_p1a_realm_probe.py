#!/usr/bin/env python3 -I
"""W7.P1.a: per-navigation realm-setup attribution + PSS per navigation, on one tiny page.

Runs N navigations (distinct URLs; --same for one URL) in one manuk-mcp --backend engine with MANUK_PHASE_TIMING on and
prints, as TSV, the median of every `phase <name> <ms>` stage line (first 5 navigations dropped as warm-up), then the
process PSS every 100 navigations. Stage names: realm.install_inner / realm.window_prelude / realm.event_loop_install
(dom_bindings PageContext), el:<file> (each prelude inside event_loop::install), b_navigate_total, load_async, ...
usage: w7_p1a_realm_probe.py [N=30] [--same]   (MANUK_MCP_BIN overrides the binary; MANUK_CHROME_PIN labels rows)"""
import collections, json, os, re, subprocess, sys, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
args = [a for a in sys.argv[1:] if not a.startswith("--")]; N = int(args[0]) if args else 30; same = "--same" in sys.argv
errf = tempfile.NamedTemporaryFile("w+", delete=False)
p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=errf, env=dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1"), text=True)
def w(o):
    p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
    while True:
        v = json.loads(p.stdout.readline())
        if v.get("id") == o.get("id"): return v
def pss_kb():
    return int(next(l for l in open(f"/proc/{p.pid}/smaps_rollup") if l.startswith("Pss:")).split()[1])
w({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1a", "version": "0"}}})
p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
cv = os.environ.get("MANUK_CHROME_PIN", "unset"); pss = []
for i in range(N):
    if i % 100 == 0: pss.append((i, pss_kb()))
    w({"jsonrpc": "2.0", "id": 10 + i, "method": "tools/call", "params": {"name": "navigate", "arguments": {"url": f"{base}/{'same' if same else 'p%d' % i}"}}})
pss.append((N, pss_kb())); p.kill(); errf.flush()
d = collections.defaultdict(list)
for l in open(errf.name):
    m = re.match(r"phase (\S+) ([\d.]+)", l)
    if m: d[m.group(1)].append(float(m.group(2)))
print("chrome_ver\tkind\tname\tn\tmedian_ms_or_pss_kb")
for k, v in sorted(d.items(), key=lambda kv: -sorted(kv[1][5:] or kv[1])[len(kv[1][5:] or kv[1]) // 2]):
    v = sorted(v[5:] or v); print(f"{cv}\tstage\t{k}\t{len(v)}\t{v[len(v) // 2]:.3f}")
for i, kb in pss: print(f"{cv}\tpss_after_navs\t{i}\t1\t{kb}")
