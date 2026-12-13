#!/usr/bin/env python3 -I
"""W7.P2.b.a.a: per-navigation cost of the five uncached preludes (mse, xpath, iframe, collections, range).

Same binary, two env arms, interleaved: `default` (the five preludes compile from source per realm) and
`stencil_all` (MANUK_STENCIL_ALL=1, the five are cached as stencils). Tiny /form-style page, distinct URLs,
5 untimed warm-ups per run, client-side wall time of one tools/call navigate. Exit 0 when the two arms' p50s
differ by <= 1.0 ms (the lever stays), exit 1 otherwise (revert the lever). `--mutate` adds 3.0 ms to every
default sample, a deliberately-slowed baseline that must exit 1 (proves the gate can go red).

usage: w7_p2baa_stencil_ab.py BIN [runs=3] [N=200] [--mutate]
TSV (chrome_ver first) on stdout. Refuses to run without MANUK_CHROME_PIN."""
import json, os, statistics, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

cv = os.environ.get("MANUK_CHROME_PIN")
if not cv:
    sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
args = [a for a in sys.argv[1:] if not a.startswith("--")]
MUTATE = "--mutate" in sys.argv
BIN = args[0]
R = int(args[1]) if len(args) > 1 else 3
N = int(args[2]) if len(args) > 2 else 200
THRESH_MS = 1.0
MUTANT_ADD_MS = 3.0

PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(PAGE)))
        self.end_headers()
        self.wfile.write(PAGE)


srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"


def run(extra_env):
    env = dict(os.environ, RUST_LOG="off", **extra_env)
    if "MANUK_STENCIL_ALL" not in extra_env:
        env.pop("MANUK_STENCIL_ALL", None)  # the default arm must not inherit the lever from the caller's shell
    p = subprocess.Popen([BIN, "--backend", "engine", "--agent-profile=full"], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True)
    n = [0]

    def rpc(method, params):
        n[0] += 1
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n[0], "method": method, "params": params}) + "\n")
        p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == n[0]:
                return v

    def navigate(url):
        t0 = time.perf_counter()
        r = rpc("tools/call", {"name": "navigate", "arguments": {"url": url}})
        ms = (time.perf_counter() - t0) * 1000
        assert not r["result"].get("isError"), r
        return ms

    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                       "clientInfo": {"name": "p2baa", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
    p.stdin.flush()
    samples = [navigate(f"{base}/a{i}") for i in range(N + 5)][5:]
    p.kill()
    p.wait()
    return samples


arms = {"default": {}, "stencil_all": {"MANUK_STENCIL_ALL": "1"}}
print("chrome_ver\trun\tarm\tn\tnavigate_p50_ms\tnavigate_p95_ms\tload1")
res = {"default": [], "stencil_all": []}
for r in range(R):
    for arm in ("default", "stencil_all"):
        s = run(arms[arm])
        if MUTATE and arm == "default":
            s = [x + MUTANT_ADD_MS for x in s]
        p50 = statistics.median(s)
        p95 = sorted(s)[int(0.95 * (len(s) - 1))]
        res[arm].append(p50)
        print(f"{cv}\t{r+1}\t{arm}\t{len(s)}\t{p50:.3f}\t{p95:.3f}\t{os.getloadavg()[0]:.2f}", flush=True)

d_default = statistics.median(res["default"])
d_all = statistics.median(res["stencil_all"])
delta = d_all - d_default  # negative = stencil_all faster
ok = abs(delta) <= THRESH_MS
direction = "stencil_all_faster" if delta < 0 else ("stencil_all_slower" if delta > 0 else "equal")
print(f"{cv}\tall\tp50_default_ms\t{d_default:.3f}")
print(f"{cv}\tall\tp50_stencil_all_ms\t{d_all:.3f}")
print(f"{cv}\tall\tdelta_ms(stencil_all-default)\t{delta:+.3f}\t{direction}")
print(f"{cv}\tall\tgate_abs_delta_le_{THRESH_MS}ms\t{'PASS (keep lever)' if ok else 'FAIL (revert lever)'}{' [mutant]' if MUTATE else ''}")
sys.exit(0 if ok else 1)
