#!/usr/bin/env python3
"""PEAK.1: where does the engine's CPU time go, per page and per phase.

Usage: cpu-profile.py [--runs 3] [--bin target/release/manuk] [--prof-bin target/prof-cpu/release/manuk]
                      [--out docs/perf/cpu-profile-runs.json] [--only SUBSTR] [--no-sample]

perf is blocked on this host (perf_event_paranoid=4), so this uses: MANUK_RENDER_PHASES/CASCADE/LAYOUT
profile lines (per-stage wall + process cpu_ms), /proc/<pid>/task/*/stat polled every 25 ms (per-thread
CPU, thread count, cores busy), and a ptrace PC sampler (scripts/cpu-profile-samp.c) on an unstripped build
for the hot-function list. The sampler sees the MAIN thread only; off-main CPU is reported by thread name.
"""
import argparse, collections, json, os, re, subprocess, sys, time, glob, threading

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ANSI = re.compile(r"\x1b\[[0-9;]*m")
HEAVY = [
    "https://en.wikipedia.org/wiki/World_War_II",            # long article
    "https://www.bbc.com/news",                              # news front page
    "https://react.dev/",                                    # JS app
    "https://ja.wikipedia.org/wiki/%E6%97%A5%E6%9C%AC",      # CJK
    "https://en.wikipedia.org/wiki/List_of_countries_by_GDP_(nominal)",  # long table
]
CLK = os.sysconf("SC_CLK_TCK")


def urls():
    base = [l.strip() for l in open(f"{ROOT}/docs/sprint/BASELINE-URLS.txt") if l.strip()]
    return base + HEAVY


def thread_cpu(pid):
    """{tid: (comm, cpu_ms)} from /proc."""
    out = {}
    for t in glob.glob(f"/proc/{pid}/task/*/stat"):
        try:
            s = open(t).read()
        except OSError:
            continue
        m = re.match(r"(\d+) \((.*)\) (.*)", s, re.S)
        if not m:
            continue
        f = m.group(3).split()
        out[int(m.group(1))] = (m.group(2), (int(f[11]) + int(f[12])) * 1000.0 / CLK)
    return out


LIVE = False  # PEAK.1.4.b: --live switches MANUK_OFFLINE off for --fixtures (the red arm of the offline gate)


def run_once(binp, url, timeout=90):
    env = dict(os.environ, MANUK_RENDER_PHASES="1", MANUK_CASCADE_PROFILE="1", MANUK_LAYOUT_PROFILE="1")
    if url.startswith("http://127.0.0.1:") and not LIVE:
        env["MANUK_OFFLINE"] = "1"   # PEAK.1.4.b: fixture runs may not touch the network
    t0 = time.time()
    p = subprocess.Popen([binp, "render", url, "--gui-path"], env=env, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, text=True, errors="replace", bufsize=1)
    samples = []  # (t, {tid:(comm,cpu)})
    peak_threads = 0
    import threading
    lines = []
    def rd():
        for l in p.stdout:
            lines.append((time.time() - t0, l))
    th = threading.Thread(target=rd, daemon=True); th.start()
    last = {}
    while p.poll() is None:
        if time.time() - t0 > timeout:
            p.kill(); break
        cur = thread_cpu(p.pid)
        if cur:
            last = cur
            peak_threads = max(peak_threads, len(cur))
            samples.append((time.time() - t0, cur))
        time.sleep(0.025)
    th.join(5)
    wall = time.time() - t0
    return dict(wall=wall, rc=p.returncode, lines=lines, samples=samples, peak_threads=peak_threads)


def total(cur):
    return sum(v[1] for v in cur.values())


def analyse(r):
    """Per-stage rows with wall, cpu, cascade, layout and cores busy from the thread samples."""
    stages = []
    c = lay = 0.0
    prev_t = 0.0
    for t, line in r["lines"]:
        line = ANSI.sub("", line)
        if "CASCADE PHASES" in line or "LAYOUT PHASES" in line:
            m = re.search(r"total_ms=([\d.]+)", line)
            v = float(m.group(1)) if m else 0.0
            if "CASCADE" in line: c += v
            else: lay += v
        elif "RENDER PHASE name=" in line:
            m = re.search(r"name=(\S+) ms=([\d.]+) cpu_ms=([\d.]+)", line)
            if not m: continue
            stages.append(dict(name=m.group(1), ms=float(m.group(2)), cpu=float(m.group(3)),
                               cascade=c, layout=lay, t0=prev_t, t1=t))
            prev_t = t; c = lay = 0.0
    # cores busy in each stage window: delta process cpu over delta wall between sample points
    S = r["samples"]
    def cpu_at(t):
        best = None
        for ts, cur in S:
            if ts <= t: best = total(cur)
            else: break
        return best or 0.0
    for s in stages:
        dw = max(s["t1"] - s["t0"], 1e-3)
        s["cores"] = max(0.0, (cpu_at(s["t1"]) - cpu_at(s["t0"])) / 1000.0 / dw)
    # per thread-name CPU totals
    names = collections.Counter()
    if S:
        for tid, (comm, cpu) in S[-1][1].items():
            names[re.sub(r"\d+$", "", comm)] += cpu
    return stages, names


CATS = [
    ("network/prefetch+parse", lambda n: n in ("prefetch_document",)),
    ("paint/raster", lambda n: n.startswith("paint") or n in ("masks",)),
    ("images/css fetch+decode", lambda n: n in ("external_stylesheets", "images_fetch_decode_apply", "background_images")),
    ("startup/fonts", lambda n: n.startswith("startup")),
]


def phase_cpu(stages):
    """CPU ms by phase: cascade and layout from their own profile lines, the rest by stage kind."""
    out = collections.Counter()
    for s in stages:
        out["cascade (style)"] += s["cascade"]
        out["layout"] += s["layout"]
        rest = max(0.0, s["cpu"] - s["cascade"] - s["layout"])
        for name, f in CATS:
            if f(s["name"]):
                out[name] += rest; break
        else:
            out["script+other (blocking/deferred/settle/load)"] += rest
    return out


SUBSYS = [
    ("script engine (mozjs/ownjs/dom bindings)", ("js::", "JS::", "JSContext", "EnterJit", "mozilla::", "(script engine)", "mozjs", "ownjs", "JS_", "manuk_js", "spidermonkey", "jsapi")),
    ("html parse/tokenize", ("html5ever", "markup5ever", "tendril", "tokenizer", "tree_builder")),
    ("style (stylo/selectors/css)", ("stylo", "selectors::", "style::", "manuk_css", "cssparser", "cascade", "servo_arc")),
    ("layout (taffy/manuk_layout/text shaping)", ("taffy", "manuk_layout", "parley", "swash", "skrifa", "harfbuzz", "rustybuzz", "fontdb", "manuk_text", "fontique")),
    ("paint/raster (tiny-skia/manuk_paint)", ("tiny_skia", "manuk_paint", "fdeflate", "png::", "image::", "resvg")),
    ("memory (alloc/free/memcpy/memset)", ("memory)", "malloc", "free", "alloc::", "memcpy", "memmove", "memset", "realloc", "RawVec", "hashbrown")),
    ("net/tls/crypto", ("rustls", "ring::", "aws_lc", "hyper", "h2::", "tokio", "manuk_net", "brotli", "flate2", "miniz")),
]


def classify(F):
    out = collections.Counter()
    for f, n in F.items():
        for name, keys in SUBSYS:
            if any(k in f for k in keys):
                out[name] += n; break
        else:
            out["other / unattributed"] += n
    return out.most_common()


def sample_hot(prof_bin, url, maxs=60, us=500):
    samp = f"{ROOT}/target/cpu-profile-samp"
    if not (os.path.exists(samp) and os.path.exists(prof_bin)):
        return None
    d = f"{ROOT}/target/prof-cpu-samples"; os.makedirs(d, exist_ok=True)
    out = f"{d}/s.txt"
    env = dict(os.environ)
    for f in (out, f"{d}/maps.txt"):
        if os.path.exists(f): os.remove(f)
    # PEAK.1.3: the child's RENDER PHASE lines come back through a pipe, stamped with time.monotonic() on arrival,
    # so each sample (stamped by the sampler on the same CLOCK_MONOTONIC) can be assigned to a stage window.
    env["MANUK_RENDER_PHASES"] = "1"
    sp = subprocess.Popen([samp, str(us), out, str(maxs), os.path.abspath(prof_bin), "render", url, "--gui-path"], cwd=d, env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", bufsize=1,
                          start_new_session=True)
    marks = []  # (monotonic s at line arrival, stage name)
    def rd():
        for l in sp.stdout:
            m = re.search(r"RENDER PHASE name=(\S+)", ANSI.sub("", l))
            if m: marks.append((time.monotonic(), m.group(1)))
    rth = threading.Thread(target=rd, daemon=True); rth.start()
    try:
        sp.wait(timeout=maxs + 30)
    except subprocess.TimeoutExpired:
        os.killpg(sp.pid, 9)  # the sampler and its traced child; keep whatever samples were written
        sp.wait()
    rth.join(5)
    try:
        mp = open(f"{d}/maps.txt").read().splitlines()
    except OSError:  # < 1000 samples: no maps snapshot, so no function attribution for this page
        return None
    base = None  # first mapping of the binary = file offset 0 (PIE load address), as an.py does
    for l in mp:
        if os.path.basename(prof_bin) in l:
            base = int(l.split("-")[0], 16); break
    if base is None:
        return None
    pcs = [(int(a) / 1e9, int(b, 16)) for a, b in (l.split() for l in open(out) if l.strip())]
    c = collections.Counter(pc for _, pc in pcs)
    # PCs outside the main binary: name them by their /proc/PID/maps region instead of lumping them as "other"
    regions = []
    for l in mp:
        f = l.split()
        if len(f) >= 6 and "x" in f[1]:
            lo, hi = (int(x, 16) for x in f[0].split("-"))
            regions.append((lo, hi, f[5]))
    def region(pc):
        for lo, hi, nm in regions:
            if lo <= pc < hi:
                nm = nm.rsplit("/", 1)[-1]
                return ("js::jit generated code (script engine)" if "js-executable" in nm else
                        "libc/libm/libstdc++ memcpy-malloc-math (memory)" if nm.startswith(("libc.", "libm.", "libstdc++", "libgcc")) else
                        f"(lib: {nm})")
        return "(kernel/unmapped)"
    tot = sum(c.values())
    addrs = [a for a in c if base <= a < base + 0x20000000]
    if not addrs: return dict(total=tot, funcs=[])
    res = subprocess.run(["addr2line", "-e", prof_bin, "-f", "-C", "-a"] + [hex(a - base) for a in addrs],
                         capture_output=True, text=True).stdout.split("\n")
    fn = {}
    i = 0
    while i + 2 < len(res) + 1 and i + 2 <= len(res) - 1:
        a = int(res[i], 16) + base
        fn[a] = re.sub(r"::h[0-9a-f]{16}$", "", res[i + 1])
        i += 3
    F = collections.Counter()
    for a, n in c.items():
        F[fn.get(a) or region(a)] += n
    # per-stage split: a stage's window is (previous stage's end line, its own end line]
    bounds = []; prev = 0.0
    for t, name in marks:
        bounds.append((prev, t, name)); prev = t
    per = collections.defaultdict(collections.Counter)
    for t, pc in pcs:
        for lo, hi, name in bounds:
            if lo < t <= hi:
                per[name][fn.get(pc) or region(pc)] += 1; break
        else:
            per["(after last stage / before first mark)"][fn.get(pc) or region(pc)] += 1
    stages = {name: dict(total=sum(Fs.values()), subsystems=classify(Fs), funcs=Fs.most_common(8)) for name, Fs in per.items()}
    return dict(total=tot, funcs=F.most_common(20), subsystems=classify(F), stage_split=stages)


# ---- PEAK.1.4: fixture mode (--fixtures): the recorded pages, served locally, timed as a regression instrument ----
FIXTURE_ROOT = f"{ROOT}/target/cpu-fixtures"          # recorded by scripts/cpu-fixtures-record.py (not committed)
FIXTURE_MANIFEST = f"{ROOT}/docs/perf/cpu-fixtures.tsv"
FIXTURE_BASELINE = f"{ROOT}/docs/perf/cpu-fixtures-baseline.json"
EXPECT_PAGES = 15          # the 10 baseline + 5 heavy pages
BAND_PCT = 5.0             # per-page wall band (max-min)/median over one pass's runs
MIN_RED_PAGES = 3          # a comparison is red when at least this many pages sit above the baseline band


def fixture_pages():
    out = []
    for l in open(FIXTURE_MANIFEST):
        if l.startswith("#") or not l.strip():
            continue
        origin, rel, status = l.rstrip("\n").split("\t")
        if status == "ok":
            out.append((origin, rel))
    return out


def serve_fixtures(port):
    p = subprocess.Popen([sys.executable, "-m", "http.server", str(port), "--bind", "127.0.0.1",
                          "--directory", FIXTURE_ROOT], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    import urllib.request
    for _ in range(100):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=1).read()
            return p
        except Exception:
            time.sleep(0.1)
    p.kill()
    sys.exit("cpu-profile --fixtures: local fixture server did not come up")


def fixtures(a):
    import random, statistics as st, urllib.parse
    pages = fixture_pages()
    port = random.randint(20000, 39000)
    srv = serve_fixtures(port)
    passes = []  # one dict per pass: origin -> {walls, ok}
    try:
        for rnd in range(a.rounds):
            row = {}
            for origin, rel in pages:
                url = f"http://127.0.0.1:{port}/" + urllib.parse.quote(rel)
                walls, oks = [], []
                for _ in range(a.runs):
                    r = run_once(a.bin, url)
                    ok = r["rc"] == 0 and any(s["name"] == "paint_raster" for s in analyse(r)[0])
                    walls.append(round(r["wall"], 3)); oks.append(ok)
                row[origin] = dict(walls=walls, ok=all(oks))
                print(f"pass{rnd+1} {origin} walls={walls} ok={all(oks)}", file=sys.stderr, flush=True)
            passes.append(row)
    finally:
        srv.kill()
    # verdict 1: every page recorded, OK, and inside the band on each of the consecutive passes
    band = {o: [] for o, _ in pages}
    for row in passes:
        for o, _ in pages:
            w = row[o]["walls"]
            band[o].append((max(w) - min(w)) / st.median(w) * 100.0)
    all_walls = {o: [w for row in passes for w in row[o]["walls"]] for o, _ in pages}
    band_ok = len(pages) == EXPECT_PAGES and all(
        passes[i][o]["ok"] and band[o][i] < BAND_PCT for i in range(len(passes)) for o, _ in pages)
    out = dict(chrome_ver=os.environ.get("MANUK_CHROME_PIN", ""), rounds=a.rounds, runs=a.runs,
               pages_recorded=len(pages), pages_expected=EXPECT_PAGES, band_pct=band, walls=all_walls,
               median={o: st.median(w) for o, w in all_walls.items()})
    # verdict 2 (optional): the comparison against the checked-in baseline band
    red_pages = []
    if a.baseline:
        base = json.load(open(a.baseline))
        for o, med in out["median"].items():
            b = base["pages"].get(o)
            if b and med > b["max"] * (1 + BAND_PCT / 100.0):
                red_pages.append(o)
        out["baseline"] = a.baseline
        out["red_pages"] = red_pages
    if a.write_baseline:
        json.dump(dict(chrome_ver=out["chrome_ver"], pages_expected=EXPECT_PAGES,
                       pages={o: dict(min=min(w), max=max(w), median=st.median(w)) for o, w in all_walls.items()}),
                  open(a.write_baseline, "w"), indent=1)
        print(f"wrote baseline {a.write_baseline}", file=sys.stderr)
    json.dump(out, open(f"{ROOT}/target/cpu-fixtures-runs.json", "w"), indent=1)
    for o, _ in pages:
        print(f"{o:70s} median={out['median'][o]:7.3f}s band%={[round(x, 2) for x in band[o]]}")
    verdict = band_ok and not (a.baseline and len(red_pages) >= MIN_RED_PAGES)
    print(f"pages {len(pages)}/{EXPECT_PAGES}; wall bands < {BAND_PCT}% on {a.rounds} consecutive passes: "
          f"{'yes' if band_ok else 'no'}; baseline regressions: {len(red_pages) if a.baseline else 'n/a'}")
    print("FIXTURE GATE: " + ("GREEN" if verdict else "RED"))
    sys.exit(0 if verdict else 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixtures", action="store_true", help="PEAK.1.4: time the recorded local fixtures (no network)")
    ap.add_argument("--live", action="store_true", help="--fixtures: leave MANUK_OFFLINE off (uncaptured resources hit the network)")
    ap.add_argument("--rounds", type=int, default=3, help="--fixtures: consecutive passes over all pages")
    ap.add_argument("--baseline", help="--fixtures: compare medians with this checked-in band file")
    ap.add_argument("--write-baseline", help="--fixtures: write the band file from this run")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--bin", default=f"{ROOT}/target/release/manuk")
    ap.add_argument("--prof-bin", default=f"{ROOT}/target/prof-cpu/release/manuk")
    ap.add_argument("--out", default=f"{ROOT}/docs/perf/cpu-profile-runs.json")
    ap.add_argument("--only")
    ap.add_argument("--no-sample", action="store_true")
    ap.add_argument("--sample-only", action="store_true", help="keep the runs in --out, redo only the hot-function sampling")
    a = ap.parse_args()
    if a.fixtures:
        global LIVE
        LIVE = a.live
        return fixtures(a)
    if a.sample_only:
        results = json.load(open(a.out))
        for p in results:
            if a.only and a.only not in p["url"]: continue
            wall = max(r["wall"] for r in p["runs"] if r["ok"]) if any(r["ok"] for r in p["runs"]) else 0
            p["hot"] = sample_hot(a.prof_bin, p["url"], maxs=3 * wall + 10) if any(r["ok"] for r in p["runs"]) else None
            print("sampled", p["url"], (p["hot"] or {}).get("total"), file=sys.stderr, flush=True)
            json.dump(results, open(a.out, "w"), indent=1)
        return
    results = []
    for url in urls():
        if a.only and a.only not in url: continue
        runs = []
        for i in range(a.runs):
            r = run_once(a.bin, url)
            st, names = analyse(r)
            ok = r["rc"] == 0 and any(s["name"] == "paint_raster" for s in st)
            runs.append(dict(ok=ok, wall=r["wall"], rc=r["rc"], peak_threads=r["peak_threads"], stages=st,
                             phase_cpu=dict(phase_cpu(st)), thread_cpu=dict(names)))
            print(f"{url} run{i+1} ok={ok} wall={r['wall']:.2f}s threads={r['peak_threads']}", file=sys.stderr, flush=True)
        okw = [r["wall"] for r in runs if r["ok"]]
        hot = None if a.no_sample or not okw else sample_hot(a.prof_bin, url, maxs=3 * max(okw) + 10)
        results.append(dict(url=url, chrome_ver=os.environ.get("MANUK_CHROME_PIN", ""), runs=runs, hot=hot))
        json.dump(results, open(a.out, "w"), indent=1)


if __name__ == "__main__":
    main()
