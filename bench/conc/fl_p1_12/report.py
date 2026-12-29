#!/usr/bin/env python3 -I
"""FL.P1.12 gate: name the holders of Pss_Anon at the peak sample from a run.py capture.
usage: report.py OUTDIR [--hide HOLDER|@largest] [--quiet]
PASS (exit 0) iff in EVERY run all of:
  G1 |sum(named holders) - Pss_Anon at the peak sample| <= 10% of it
  G2 the live-heap holders (named + unnamed) add up to glibc's own in-use bytes (mallinfo2) within 5%: the tracker missed nothing
     (without it, a missed allocation would silently count as "malloc free/retained", which is a remainder)
  G3 the "malloc free/retained" remainder is no larger than glibc's own free bytes + 10% of Pss_Anon
--hide drops one holder from the named set (the red case: G1 fails when that holder is > 10%)."""
import bisect, collections, glob, os, re, subprocess, sys
args = [a for a in sys.argv[1:]]; quiet = "--quiet" in args
hide = args[args.index("--hide") + 1] if "--hide" in args else None
out = args[0]
CV = os.environ.get("MANUK_CHROME_PIN", "?")

# first rule matching the INNERMOST frame that matches any rule wins
RULES = [
    ("computed styles (cascade)", r"cascade_node|MinimalCascade|intern_style|manuk_css::.*Cascade|ComputedStyle|manuk_css::.*(cascade|matching|apply_)"),
    ("stylesheets + selector index", r"manuk_css::|Stylesheet|parse_stylesheet|selectors::|cssparser::"),
    ("layout boxes", r"manuk_layout::|taffy::"),
    ("text shaping + fonts", r"manuk_text::|fontdb|swash|harfrust|skrifa|read_fonts|ttf_parser|FontContext"),
    ("MCP session element maps", r"manuk_mcp::session::"),
    ("agent + MCP, other", r"manuk_agent::|manuk_mcp::"),
    ("HTML parser", r"html5ever|markup5ever|manuk_html|tendril"),
    ("DOM arena + text", r"manuk_dom::"),
    ("paint / display list", r"manuk_paint::|manuk_compositor::|tiny_skia"),
    ("images", r"manuk_media::|image::|png::|zune"),
    ("SpiderMonkey JIT/IC", r"js::jit::"),
    ("SpiderMonkey parser/bytecode/source", r"js::frontend::|SharedImmutableStrings|js::ScriptSource|BytecodeStencil|CompilationStencil|ExtensibleCompilationStencil"),
    ("SpiderMonkey objects/atoms/GC malloc data", r"\bjs::|\bJS::|\bJS_[A-Z]|mozilla::|^mozjs|mozjs::|SpiderMonkey"),
    ("JS bindings (DOM reflectors, realm setup)", r"manuk_js::"),
    ("network + async runtime", r"manuk_net::|tokio::|hyper|h2::|rustls|reqwest|mio::"),
    ("page state (manuk_page)", r"manuk_page::"),
    ("unicode/ICU data", r"icu_|unicode_"),
    ("thread setup / libc / loader", r"pthread_|_dl_|std::thread"),
]
RULES = [(n, re.compile(p)) for n, p in RULES]
# owners are searched over the WHOLE stack first (only for functions that call nothing else of weight): these frames allocate through generic types (Box<ComputedStyle>,
# Vec clones) whose innermost frame would otherwise name the type's crate, not the structure that keeps it
OWNERS = [
    ("layout solve memo (per-node ComputedStyle copies)", r"solve_memo::begin"),
    ("a11y tree (built per snapshot)", r"manuk_a11y::"),
]
OWNERS = [(n, re.compile(p)) for n, p in OWNERS]
UNNAMED = "unnamed live heap"

def symbolize(pairs):
    by = collections.defaultdict(list)
    for m, o in pairs: by[m].append(o)
    res = {}
    for m, offs in by.items():
        for i in range(0, len(offs), 2000):
            ch = offs[i:i + 2000]
            p = subprocess.run(["addr2line", "-a", "-i", "-f", "-C", "-e", m] + ch, capture_output=True, text=True).stdout.splitlines()
            cur, k = None, 0
            for l in p:
                if l.startswith("0x"): cur = ch[k]; k += 1; res[(m, cur)] = []; fn = True; continue
                if fn: res[(m, cur)].append(l)
                fn = not fn
    return res

def load(path):
    meta, stacks, allocs, owns, ranges = {}, {}, [], [], []
    for l in open(path):
        f = l.split()
        if f[0] == "META": meta = {k: int(v) for k, v in (x.split("=") for x in f[1:])}
        elif f[0] == "OWN": owns.append((int(f[1], 16), int(f[2], 16)))
        elif f[0] == "S": stacks[int(f[1])] = [tuple(x.rsplit("!", 1)) for x in f[2:]]
        elif f[0] == "R": ranges.append((int(f[1], 16), int(f[2], 16), f[3]))
        elif f[0] == "A": allocs.append((int(f[1], 16), int(f[2]), int(f[3]), int(f[4])))
    ranges.sort()
    starts = [r[0] for r in ranges]
    def resident(a, b):
        """bytes of [a,b) on present pages"""
        r, pg = 0, a & ~4095
        while pg < b:
            i = bisect.bisect_right(starts, pg) - 1
            if i >= 0 and pg < ranges[i][1] and ranges[i][2][(pg - ranges[i][0]) >> 12] == "1": r += min(pg + 4096, b) - max(pg, a)
            pg += 4096
        return r
    # the 8-byte size word ahead of the user pointer belongs to the chunk (usable includes it)
    return meta, stacks, [(p, req, us, resident(p - 8, p - 8 + us), sid) for p, req, us, sid in allocs], owns

def maps(path):
    ms = []
    for l in open(path):
        m = re.match(r"^([0-9a-f]+)-([0-9a-f]+) (\S+) \S+ \S+ \S+\s*(.*)$", l.rstrip("\n"))
        if m: ms.append(dict(a=int(m[1], 16), b=int(m[2], 16), perm=m[3], name=m[4], anon=0)); continue
        if l.startswith("Anonymous:"): ms[-1]["anon"] = int(l.split()[1])
    return ms

cache = {}
def classify(frames):
    syms = [s for fr in frames for s in cache.get(fr, [])]
    for n, rx in OWNERS:
        if any(rx.search(s) for s in syms): return n
    for s in syms:
        if "peakheap" in s: continue
        for n, rx in RULES:
            if rx.search(s): return n
    return UNNAMED

def analyze(d, tag):
    meta, stacks, allocs, owns = load(os.path.join(d, tag + ".live"))
    need = {fr for s in stacks.values() for fr in s if fr not in cache and "peakheap" not in fr[0]}
    cache.update(symbolize(sorted(need)))
    ms = maps(os.path.join(d, tag + ".smaps"))
    klass = {sid: classify(fr) for sid, fr in stacks.items()}
    live = collections.Counter(); usable = 0; chunks = collections.Counter()
    starts = [m["a"] for m in ms]; hit = set()
    for addr, req, us, res, sid in allocs:
        live[klass[sid]] += res; chunks[klass[sid]] += 1; usable += us
        hit.add(bisect.bisect_right(starts, addr) - 1)
    other = collections.Counter(); malloc_kb = 0; prev = None
    for i, m in enumerate(ms):
        own = sum(max(0, min(m["b"], y) - max(m["a"], x)) for x, y in owns) // 1024
        kb = m["anon"] - own; n = m["name"]
        guarded = prev is not None and prev["perm"].startswith("---") and prev["b"] == m["a"] and prev["b"] - prev["a"] <= 65536
        prev = m
        if not kb: continue
        if "peakheap" in n: continue
        if "js-gc-heap" in n: other["SpiderMonkey GC heap (mmap)"] += kb
        elif "js-executable" in n: other["SpiderMonkey JIT code (mmap)"] += kb
        elif i in hit or n == "[heap]": malloc_kb += kb
        elif n == "[stack]" or (not n and guarded): other["thread stacks"] += kb
        elif "manuk-mcp" in n: other["binary writable data (relocations, .data/.bss)"] += kb
        elif ".so" in n: other["shared libraries' writable data"] += kb
        elif not n and m["a"] % (1 << 26) == 0: malloc_kb += kb  # an empty glibc arena
        else: other["other anonymous (unnamed)"] += kb
    # the kernel often merges a binary's .bss into an anonymous neighbour; it lands in whichever class holds that mapping
    holders = {k: v / 1024 for k, v in live.items()}
    retained = malloc_kb - sum(live.values()) / 1024
    holders["malloc free/retained + chunk slack (remainder of malloc mappings)"] = retained
    holders.update(other)
    pss = meta["anon_kb"] - meta["own_kb"]
    inuse = (meta["uordblks"] + meta["hblkhd"]) / 1024
    return dict(holders=holders, pss=pss, usable=usable / 1024, inuse=inuse, retained=retained, fordblks=meta["fordblks"] / 1024, chunks=chunks)

runs = sorted(glob.glob(os.path.join(out, "run*")))
assert runs, "no runs"
R = [(analyze(d, "peak"), analyze(d, "now")) for d in runs]
unnamed = lambda k: k == UNNAMED or k.startswith("other anonymous")
if hide == "@largest": hide = max((k for k in R[0][0]["holders"] if not unnamed(k)), key=lambda k: R[0][0]["holders"][k])
ok = True
for d, (p, _) in zip(runs, R):
    named = sum(v for k, v in p["holders"].items() if not unnamed(k) and k != hide)
    g1 = abs(named - p["pss"]) <= 0.10 * p["pss"]
    g2 = abs(p["usable"] - p["inuse"]) <= 0.05 * p["inuse"]
    g3 = p["retained"] <= p["fordblks"] + 0.10 * p["pss"]
    ok &= g1 and g2 and g3
    print(f"{CV}\t{os.path.basename(d)}\tpss_anon_kb={p['pss']}\tnamed_kb={named:.0f}\tnamed/pss={named/p['pss']:.3f}\tG1={'ok' if g1 else 'RED'}"
          f"\ttracked_usable_kb={p['usable']:.0f}\tglibc_inuse_kb={p['inuse']:.0f}\tG2={'ok' if g2 else 'RED'}"
          f"\tretained_kb={p['retained']:.0f}\tglibc_free_kb={p['fordblks']:.0f}\tG3={'ok' if g3 else 'RED'}")
if hide: print(f"hidden holder: {hide}")
if not quiet:
    keys = sorted({k for p, n in R for k in list(p["holders"]) + list(n["holders"])}, key=lambda k: -sum(p["holders"].get(k, 0) for p, _ in R))
    def band(v): return f"{sum(v)/len(v)/1024:6.2f} [{min(v)/1024:.2f}-{max(v)/1024:.2f}]"
    print(f"\nchrome_ver={CV}; {len(R)} runs; MB, mean [min-max]")
    print("| holder | at peak | after load | transient (peak - after) |\n|---|---|---|---|")
    for k in keys:
        a = [p["holders"].get(k, 0) for p, _ in R]; b = [n["holders"].get(k, 0) for _, n in R]
        print(f"| {k} | {band(a)} | {band(b)} | {band([x - y for x, y in zip(a, b)])} |")
    a = [p["pss"] for p, _ in R]; b = [n["pss"] for _, n in R]
    print(f"| **Pss_Anon (smaps)** | {band(a)} | {band(b)} | {band([x - y for x, y in zip(a, b)])} |")
print("PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
