#!/usr/bin/env python3 -I
"""W7.P1 gate: the per-document window-prelude values (navigator UA/platform/UA-CH, location) must be identical with the
compiled-prelude cache ON (default) and OFF (MANUK_NO_STENCIL=1), on two consecutive navigations in one process
(a cache that leaked the first page's URL into the second would fail). Prints PASS/FAIL; exit 1 on FAIL.
`--mutate` serves a stale URL on purpose to prove the gate can go red."""
import json, os, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PAGE = b"<!doctype html><title>t</title><body><p id=o>x</p><script>document.getElementById('o').textContent='R='+[location.pathname,navigator.platform,navigator.userAgentData&&navigator.userAgentData.platform,typeof window.__wpv].join('|')</script>"
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
def run(env):
    p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=dict(os.environ, **env), text=True)
    def w(o):
        p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == o["id"]: return json.dumps(v)
    w({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "x", "version": "0"}}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    outs = []
    for i, path in enumerate(["/first", "/second"]):
        time.sleep(0.3)  # FL.P1.1.b: idle gap, so the spare realm (built after 20 ms of quiet) is the one adopted
        r = json.loads(w({"jsonrpc": "2.0", "id": 2 + i, "method": "tools/call", "params": {"name": "navigate", "arguments": {"url": base + path}}}))
        if "result" not in r: print(r); sys.exit(2)
        t = "\n".join(b.get("text", "") for b in r["result"]["content"]); outs.append(next((l for l in t.splitlines() if "R=" in l), "NO-R-LINE:" + t[-200:]))
    p.kill(); return outs
on = run({}); off = run({"MANUK_NO_STENCIL": "1"})
if "--mutate" in sys.argv: on[1] = on[1].replace("/second", "/first")
print("stencil ON :", on); print("stencil OFF:", off)
ok = on == off and '/first' in on[0] and '/second' in on[1] and 'Linux x86_64|Linux|undefined' in on[0]
print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
