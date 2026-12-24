#!/usr/bin/env python3 -I
"""FL.P1.1.b: tiny-page navigate client wall with the spare realm ON vs OFF (MANUK_SPARE_REALM=0), interleaved, plus
the a11y digest on vs off and the spare's PSS at N=5.

usage: fl_p1_1_b_ab.py [runs=3] [N=200] [--page=eager|script] [--think=100] [--mutate=nospare] [--pss]
  --page=eager  the node's own page (tiny form page, no script) with MANUK_LAZY_REALM=0 in BOTH arms: the realm is built on
                the navigate path, which is the condition the 13.9 ms baseline was taken under (FL.P1.2 later made the
                default script-less navigate skip the realm; that is not what this node moves).
  --page=script the same page plus one inline <script>: the realm is needed at load under the default settings.
  --think=MS    untimed idle gap between calls (default 100 ms; a model's think time is far longer, the spare is built
                after 20 ms of quiet). The gap is identical in both arms and is not part of any measured wall.
  --mutate=nospare  the 'on' arm is run with the spare switched off: the gap closes and the gate must FAIL.
  --pss         instead of timing: PSS of 5 concurrent agents, spare on vs off, after 3 navigates + 600 ms idle each.
Rows (TSV, chrome_ver first) on stdout. Exit 1 when the gate fails."""
import hashlib, json, os, statistics, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
args = sys.argv[1:]
pos = [a for a in args if not a.startswith("--")]
opt = {a[2:].split("=")[0]: (a.split("=", 1)[1] if "=" in a else "1") for a in args if a.startswith("--")}
R = int(pos[0]) if pos else 3; N = int(pos[1]) if len(pos) > 1 else 200
page_kind = opt.get("page", "eager"); think = float(opt.get("think", "100")) / 1000; mut = opt.get("mutate")
BODY = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
PAGE = BODY + (b"<script>document.title='s'</script>" if page_kind == "script" else b"")
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
MCP = os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp")
def start(spare):
    env = dict(os.environ, RUST_LOG="off", MANUK_SPARE_REALM="1" if spare else "0")
    if page_kind == "eager": env["MANUK_LAZY_REALM"] = "0"
    p = subprocess.Popen([MCP, "--backend", "engine", "--agent-profile=full"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, env=env, text=True)
    def w(o):
        p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == o.get("id"): return v
    w({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p11b", "version": "0"}}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    return p, w
def call(w, i, name, a):
    t0 = time.perf_counter()
    r = w({"jsonrpc": "2.0", "id": 10 + i, "method": "tools/call", "params": {"name": name, "arguments": a}})
    ms = (time.perf_counter() - t0) * 1000
    assert not r["result"].get("isError"), r
    return ms, "\n".join(b.get("text", "") for b in r["result"]["content"])
def pss_mb(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def timed(spare):
    p, w = start(spare); walls = []; dig = hashlib.sha256()
    for i in range(N + 5):
        time.sleep(think)
        ms, _ = call(w, 2 * i, "navigate", {"url": f"{base}/p{i}"})
        if i >= 5: walls.append(ms)
        if i < 25: dig.update(call(w, 2 * i + 1, "observe", {})[1].encode())
    p.kill(); p.wait()
    return statistics.median(walls), dig.hexdigest()
print("chrome_ver\tpage\trun\tarm\tp50_ms")
if "pss" in opt:
    ons, offs = [], []
    for rep in range(5):  # one rep's delta moves +-0.5 MB with allocator state: gate on the median of 5 interleaved reps
        res = {}
        for spare in ((True, False) if rep % 2 == 0 else (False, True)):
            procs = [start(spare) for _ in range(5)]
            for i in range(3):
                for k, (p, w) in enumerate(procs): call(w, 100 + i, "navigate", {"url": f"{base}/q{k}-{i}"})
            time.sleep(0.8)
            res[spare] = [pss_mb(p.pid) for p, _ in procs]
            for p, _ in procs: p.kill(); p.wait()
        ons.append(statistics.mean(res[True])); offs.append(statistics.mean(res[False]))
        print(f"{cv}\t{page_kind}\tpss_n5\trep{rep+1}_delta_mb\t{ons[-1]-offs[-1]:.2f}")
    on, off = statistics.median(ons), statistics.median(offs)
    print(f"{cv}\t{page_kind}\tpss_n5\tspare_on_median_mb\t{on:.2f}"); print(f"{cv}\t{page_kind}\tpss_n5\tspare_off_median_mb\t{off:.2f}")
    print(f"{cv}\t{page_kind}\tpss_n5\tdelta_per_agent_mb\t{statistics.median(a-b for a, b in zip(ons, offs)):.2f}\t{'PASS' if statistics.median(a-b for a, b in zip(ons, offs)) <= 3.0 else 'FAIL'}")
    sys.exit(0 if statistics.median(a-b for a, b in zip(ons, offs)) <= 3.0 else 1)
on_w, off_w, digs = [], [], set()
for r in range(R):
    for arm in (("on", "off") if r % 2 == 0 else ("off", "on")):
        spare = (arm == "on") and mut != "nospare"
        m, d = timed(spare)
        (on_w if arm == "on" else off_w).append(m); digs.add((arm, d))
        print(f"{cv}\t{page_kind}\t{r+1}\t{arm}\t{m:.3f}")
on_d = {d for a, d in digs if a == "on"}; off_d = {d for a, d in digs if a == "off"}
same_digest = len(on_d | off_d) == 1
lo_on, hi_on, lo_off, hi_off = min(on_w), max(on_w), min(off_w), max(off_w)
disjoint = hi_on < lo_off
p50_on, p50_off = statistics.median(on_w), statistics.median(off_w)
ok = p50_on <= 8.2 and disjoint and same_digest
print(f"{cv}\t{page_kind}\tsummary\ton_p50[min-max]\t{p50_on:.2f} [{lo_on:.2f}-{hi_on:.2f}]")
print(f"{cv}\t{page_kind}\tsummary\toff_p50[min-max]\t{p50_off:.2f} [{lo_off:.2f}-{hi_off:.2f}]")
print(f"{cv}\t{page_kind}\tsummary\ta11y_digest_equal\t{same_digest}")
print(f"{cv}\t{page_kind}\tsummary\tgate(on<=8.2 & disjoint & digest)\t{'PASS' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
