#!/usr/bin/env python3 -I
"""FL.P1.15 / FL.P1.15.a: allocator A/B for manuk-mcp: glibc vs jemalloc (decay 0, 2 arenas).
(FL.P1.15 also ran a mimalloc arm, rejected at +10 MB/agent; that version is in git at dda5c04e9.)
Two binaries, each `cargo build --release -p manuk-mcp`, in MANUK_AB_DIR (default target/fl-p1-15a) as manuk-mcp-<arm>:
  glibc     (no feature: the shipped default)
  jemalloc  --features alloc-jemalloc
usage: fl_p1_15_ab.py [R=3] [N_NAV=200] [--mutate=swap]
Per run, arms interleaved:
  /heavy at N=5: five agents alive at once run the /heavy trace; each process's Pss is sampled every ~1 ms and its own peak
    kept (peak_pss = mean of the 5 peaks); settled_pss = mean Pss 1 s after all traces finished, processes still alive.
    heavy_cpu = server CPU ms per agent from after the handshake to that point (HEAVY rounds per run, mean).
  real pages /f/rfc, /f/w3c, /f/mdn (frozen snapshots): one process per arm, navigating in blocks of 5, arms' blocks
    alternating, REAL navigations per arm per run: server CPU ms per navigate and client wall p50.
  tiny-nav: same, on a script-less page and on the scripted /form page, blocks of 20, N_NAV per arm.
Server CPU is the process CPU clock (every thread, exited ones included), ns resolution.
Exit 1 (red) if an arm is not running the allocator it is labelled with, if a trace or navigate fails, or the pin is unset.
--mutate=swap runs the glibc binary under the jemalloc label: the red case.
Adoption rule (FL.P1.15.a, fixed before the first run): jemalloc becomes the default iff none of the four CPU metrics
(heavy, rfc, w3c, mdn) has a min-max band wholly above glibc's AND the /heavy peak PSS band is wholly below glibc's."""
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
HEAVY, REAL, RBLOCK = 3, 40, 5
REALPAGES = ["rfc", "w3c", "mdn"]
ARMS = ["glibc", "jemalloc"]
DIR = os.environ.get("MANUK_AB_DIR") or os.path.join(ROOT, "target/fl-p1-15a")
BIN = {a: harness.check_mcp_bin(os.path.join(DIR, f"manuk-mcp-{'glibc' if mut and a == 'jemalloc' else a}")) for a in ARMS}
ENV = {"glibc": {}, "jemalloc": {}}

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
    env = dict(os.environ, **ENV[arm], _RJEM_MALLOC_CONF="confirm_conf:true", RUST_LOG="off")
    p = subprocess.run(cmd(arm), input="", env=env, capture_output=True, text=True, timeout=120)
    e = p.stderr
    if "<jemalloc>" in e: return "jemalloc", "dirty_decay_ms:0" in e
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
        cpu0 = [cpu_s(c.p.pid) for c in cl]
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
        time.sleep(1.0); settled = [harness.pss_kb(c.p.pid) for c in cl]
        cpu = sum(cpu_s(c.p.pid) - c0 for c, c0 in zip(cl, cpu0)); stop.set(); w.join()
        if failed: sys.exit(f"FAIL: heavy trace failed in arm {arm}: {failed}")
        return sum(peak) / N / 1024, sum(settled) / N / 1024, cpu * 1000 / N
    finally:
        for c in cl: c.close()


def cpu_s(pid):
    """The process CPU clock of `pid` (CPUCLOCK_SCHED: all threads, exited ones included), seconds."""
    return time.clock_gettime(((~pid) << 3) | 2)


def nav(path, order, total=NNAV, block_n=BLOCK):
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
        for b in range(total // block_n):
            for a in order[b % len(order):] + order[:b % len(order)]:
                c0 = cpu_s(cl[a].p.pid); block(a, block_n, True); cpu[a] += cpu_s(cl[a].p.pid) - c0
        return {a: (statistics.median(walls[a]), cpu[a] * 1000 / len(walls[a])) for a in order}
    finally:
        for c in cl.values(): c.close()


CPU = ["heavy_cpu_ms"] + [f"{p}_cpu_ms" for p in REALPAGES]
METRICS = ["peak_pss_mb", "settled_pss_mb", "heavy_cpu_ms"] + [f"{p}_{m}" for p in REALPAGES for m in ("p50_ms", "cpu_ms")] + \
          ["tiny_p50_ms", "tiny_cpu_ms", "form_p50_ms", "form_cpu_ms"]
res = {a: {m: [] for m in METRICS} for a in ARMS}
print("chrome_ver\trun\tarm\t" + "\t".join(METRICS) + "\tload1", flush=True)
for r in range(R):
    order = ARMS[r % 2:] + ARMS[:r % 2]
    mem = {a: [] for a in ARMS}
    for h in range(HEAVY):
        for a in order[h % 2:] + order[:h % 2]: mem[a].append(heavy(a))
    pages = [nav(f"/f/{p}", order, REAL, RBLOCK) for p in REALPAGES]
    tiny = nav("/tiny", order); form = nav("/form", order)
    for a in ARMS:
        row = [statistics.mean(x) for x in zip(*mem[a])] + [v for p in pages for v in p[a]] + [*tiny[a], *form[a]]
        for m, v in zip(METRICS, row): res[a][m].append(v)
        print(f"{cv}\t{r+1}\t{a}\t" + "\t".join(f"{v:.3f}" for v in row) + f"\t{os.getloadavg()[0]:.1f}", flush=True)

for a in ARMS:
    print(f"{cv}\tband\t{a}\t" + "\t".join(f"{m}={statistics.median(v):.3f} [{min(v):.3f}-{max(v):.3f}]" for m, v in res[a].items()))
below = lambda m: max(res["jemalloc"][m]) < min(res["glibc"][m])
above = lambda m: min(res["jemalloc"][m]) > max(res["glibc"][m])
for m in METRICS:
    ratios = [j / g for j, g in zip(res["jemalloc"][m], res["glibc"][m])]
    print(f"{cv}\tpaired\t{m}\tjemalloc/glibc=" + " ".join(f"{x:.3f}" for x in ratios) +
          f"\t{'below' if below(m) else 'above' if above(m) else 'in-band'}")
adopt = below("peak_pss_mb") and not any(above(m) for m in CPU)
print(f"{cv}\tverdict\tjemalloc\t{'ADOPT' if adopt else 'KEEP-GLIBC'}")
