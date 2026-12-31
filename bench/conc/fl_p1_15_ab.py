#!/usr/bin/env python3 -I
"""FL.P1.15: allocator A/B for manuk-mcp: glibc (as shipped) vs mimalloc (purge delay 0) vs jemalloc (decay 0, 2 arenas).
Three binaries, each `cargo build --release -p manuk-mcp [--features alloc-mimalloc|alloc-jemalloc]`, in MANUK_AB_DIR
(default target/fl-p1-15) as manuk-mcp-<arm>.
usage: fl_p1_15_ab.py [R=3] [N_NAV=200] [--mutate=swap]
Per run, arms interleaved:
  /heavy at N=5: five agents alive at once run the /heavy trace; each process's Pss is sampled every ~1 ms and its own peak
    kept (peak_pss = mean of the 5 peaks); settled_pss = mean Pss 1 s after all traces finished, processes still alive.
  tiny-nav: one process per arm, navigating a script-less page (and, separately, the scripted /form page) in blocks of 20,
    the arms' blocks alternating; client wall p50 and the server's CPU ms per navigate.
Exit 1 (red) if an arm is not running the allocator it is labelled with, if a trace or navigate fails, or the pin is unset.
--mutate=swap runs the glibc binary under the mimalloc label: the red case.
Adoption rule (fixed before the first run): an arm is worth making default iff one of peak PSS / tiny-nav p50 has a
min-max band wholly below glibc's and the other's band is not wholly above glibc's."""
import os, shutil, statistics, subprocess, sys, tempfile, threading, time, types
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE)  # append: bench/conc/bisect.py shadows the stdlib
import harness, fixtures

cv = harness.pin()
mut = "--mutate=swap" in sys.argv
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3
NNAV = int(pos[1]) if len(pos) > 1 else 200
N, BLOCK = 5, 20
ARMS = ["glibc", "mimalloc", "jemalloc"]
DIR = os.environ.get("MANUK_AB_DIR") or os.path.join(ROOT, "target/fl-p1-15")
BIN = {a: harness.check_mcp_bin(os.path.join(DIR, f"manuk-mcp-{'glibc' if mut and a == 'mimalloc' else a}")) for a in ARMS}
ENV = {"glibc": {}, "mimalloc": {"MIMALLOC_PURGE_DELAY": "0"}, "jemalloc": {}}

TINY = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"  # fl_p1_3_ab.py's page


class H(fixtures.H):
    def do_GET(self):
        if not self.path.startswith("/tiny"): return super().do_GET()
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(TINY)))
        self.send_header("Connection", "close"); self.end_headers(); self.wfile.write(TINY)


srv = ThreadingHTTPServer(("127.0.0.1", 0), H); srv.daemon_threads = True; srv.request_queue_size = 512
threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"


def cmd(arm): return [BIN[arm], "--backend", "engine", "--agent-profile=full"]


def client(arm):
    c = harness.Stdio(cmd(arm), ENV[arm]); c.hello(); return c


def live_allocator(arm):
    """What the binary actually reports: each allocator announces itself on stderr when asked."""
    env = dict(os.environ, **ENV[arm], MIMALLOC_VERBOSE="1", _RJEM_MALLOC_CONF="confirm_conf:true", RUST_LOG="off")
    p = subprocess.run(cmd(arm), input="", env=env, capture_output=True, text=True, timeout=120)
    e = p.stderr
    if "<jemalloc>" in e: return "jemalloc", "dirty_decay_ms:0" in e
    if "mimalloc:" in e: return "mimalloc", any("purge_delay" in l and l.rstrip().split()[-1] == "0" for l in e.splitlines())
    return "glibc", True


bad = []
for a in ARMS:
    got, tuned = live_allocator(a)
    print(f"{cv}\tpreflight\t{a}\tlive={got}\tfast_decay_or_default={tuned}\tbytes={os.path.getsize(BIN[a])}", flush=True)
    if got != a or not tuned: bad.append(f"arm {a} runs {got} (tuned={tuned})")
if bad: sys.exit("FAIL: " + "; ".join(bad))


def heavy(arm):
    cl = []
    try:
        for _ in range(N): cl.append(client(arm))
        peak = [0] * N; stop = threading.Event(); failed = []
        def watch():
            while not stop.is_set():
                for i, c in enumerate(cl): peak[i] = max(peak[i], harness.pss_kb(c.p.pid))
                time.sleep(0.001)
        def run(i):
            try:
                ag = harness.Agent(types.SimpleNamespace(surface="manuk", shared_proc=None), i, base, None, [])
                ag.cli = cl[i]
                if not ag.run_trace(fixtures.TRACES["heavy"]): failed.append(i)
            except Exception as e: failed.append(f"{i}: {e}")
        w = threading.Thread(target=watch); w.start()
        ts = [threading.Thread(target=run, args=(i,)) for i in range(N)]
        for t in ts: t.start()
        for t in ts: t.join()
        time.sleep(1.0); settled = [harness.pss_kb(c.p.pid) for c in cl]; stop.set(); w.join()
        if failed: sys.exit(f"FAIL: heavy trace failed in arm {arm}: {failed}")
        return sum(peak) / N / 1024, sum(settled) / N / 1024
    finally:
        for c in cl: c.close()


def cpu_s(pid):
    """utime+stime of every thread, seconds (exited threads included)."""
    f = open(f"/proc/{pid}/stat").read().rsplit(") ", 1)[1].split()
    return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")


def tiny_nav(path, order):
    cl = {}
    try:
        for a in order: cl[a] = client(a)
        walls = {a: [] for a in order}; cpu = {a: 0.0 for a in order}; k = {a: 0 for a in order}
        def block(a, n, keep):
            for _ in range(n):
                k[a] += 1; t0 = time.perf_counter()
                text, err = cl[a].tool("navigate", {"url": f"{base}{path}?{a}{k[a]}"})
                if err: sys.exit(f"FAIL: navigate failed in arm {a}: {text}")
                if keep: walls[a].append((time.perf_counter() - t0) * 1000)
        for a in order: block(a, 5, False)
        for b in range(NNAV // BLOCK):
            for a in order[b % 3:] + order[:b % 3]:
                c0 = cpu_s(cl[a].p.pid); block(a, BLOCK, True); cpu[a] += cpu_s(cl[a].p.pid) - c0
        return {a: (statistics.median(walls[a]), cpu[a] * 1000 / len(walls[a])) for a in order}
    finally:
        for c in cl.values(): c.close()


METRICS = ["peak_pss_mb", "settled_pss_mb", "tiny_p50_ms", "tiny_cpu_ms", "form_p50_ms", "form_cpu_ms"]
res = {a: {m: [] for m in METRICS} for a in ARMS}
print("chrome_ver\trun\tarm\t" + "\t".join(METRICS) + "\tload1", flush=True)
for r in range(R):
    order = ARMS[r % 3:] + ARMS[:r % 3]
    mem = {a: heavy(a) for a in order}
    tiny = tiny_nav("/tiny", order); form = tiny_nav("/form", order)
    for a in ARMS:
        row = [*mem[a], *tiny[a], *form[a]]
        for m, v in zip(METRICS, row): res[a][m].append(v)
        print(f"{cv}\t{r+1}\t{a}\t" + "\t".join(f"{v:.3f}" for v in row) + f"\t{os.getloadavg()[0]:.1f}", flush=True)

for a in ARMS:
    print(f"{cv}\tband\t{a}\t" + "\t".join(f"{statistics.median(v):.3f} [{min(v):.3f}-{max(v):.3f}]" for v in res[a].values()))
below = lambda a, m: max(res[a][m]) < min(res["glibc"][m])
above = lambda a, m: min(res[a][m]) > max(res["glibc"][m])
for a in ARMS[1:]:
    moved = " ".join(f"{m}={'below' if below(a, m) else 'above' if above(a, m) else 'in-band'}" for m in METRICS)
    adopt = (below(a, "peak_pss_mb") and not above(a, "tiny_p50_ms")) or (below(a, "tiny_p50_ms") and not above(a, "peak_pss_mb"))
    print(f"{cv}\tverdict\t{a}\t{'ADOPT' if adopt else 'KEEP-GLIBC'}\t{moved}")
