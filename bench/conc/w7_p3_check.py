#!/usr/bin/env python3 -I
"""W7.P3 gate (lean agent profile, SVG sizes): a page of padded SVG <img>s read under --agent-profile=lean must (a) rasterise
nothing (no IMGLOG decode lines), (b) cost ONE request per SVG at the server (the old probe ladder cost 3: 2 KB range, 32 KB
range, whole body), (c) lay the page out exactly as the full profile does (navigate text identical).
`--mutate` turns the candidate back into the old ladder (MANUK_LEAN_SVG_PROBE=0) and must therefore FAIL. Exit 0 = PASS."""
import os, re, sys, json, subprocess, threading, collections
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(os.path.join(ROOT, "scripts"))
from mcp_readline import readline as _rl
N = 4
def svg(i): return ("<svg xmlns='http://www.w3.org/2000/svg' width='%d' height='%d' viewBox='0 0 %d %d'><!--%s--><rect width='10' height='10' fill='red'/></svg>" % (40 + i, 30 + i, 40 + i, 30 + i, "x" * 40000)).encode()
PAGE = ("<!doctype html><title>t</title><body><h1>Svgs</h1>" + "".join("<p><img src='/i%d.svg' alt='pic%d'></p>" % (i, i) for i in range(N)) + "<button>After</button>").encode()
hits = collections.Counter()
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path.endswith(".svg"):
            hits[self.path] += 1; body, ct = svg(int(self.path[2])), "image/svg+xml"
            rng = self.headers.get("Range")
            if rng and rng.startswith("bytes=0-"):
                end = int(rng[8:]); body = body[:end + 1]
        else: body, ct = PAGE, "text/html"
        self.send_response(200); self.send_header("Content-Type", ct); self.send_header("Content-Length", str(len(body))); self.send_header("Connection", "close"); self.end_headers()
        try: self.wfile.write(body)
        except Exception: pass
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
def run(profile, extra):
    hits.clear()
    p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine", "--agent-profile=" + profile],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=dict(os.environ, MANUK_IMG_LOG="1", RUST_LOG="off", **extra), text=True)
    i = [0]
    def rpc(m, params):
        i[0] += 1; p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i[0], "method": m, "params": params}) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(_rl(p))
            if v.get("id") == i[0]: return v
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p3", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    r = rpc("tools/call", {"name": "navigate", "arguments": {"url": base + "/"}})
    txt = re.sub(r"page: p[0-9a-f]+:", "page: P:", "".join(b.get("text", "") for b in r["result"]["content"])); p.kill(); err = p.stderr.read()
    return txt, sum(hits.values()), err.count("IMGLOG")
mutate = "--mutate" in sys.argv
full_txt, full_hits, full_dec = run("full", {})
lean_txt, lean_hits, lean_dec = run("lean", {"MANUK_LEAN_SVG_PROBE": "0"} if mutate else {})
print(f"full: server svg requests {full_hits}, raster decodes {full_dec}; lean{' (MUTANT old ladder)' if mutate else ''}: requests {lean_hits}, raster decodes {lean_dec}; same text: {lean_txt == full_txt}")
ok = lean_dec == 0 and lean_hits <= N and lean_txt == full_txt and full_dec == N
if "--show" in sys.argv:
    import difflib; print("\n".join(difflib.unified_diff(full_txt.splitlines(), lean_txt.splitlines(), lineterm="")))
print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
