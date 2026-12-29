#!/usr/bin/env python3 -I
"""FL.D1 dependency census. Emits docs/sprint/fl/DEPS.tsv (one row per runtime dependency).
Inputs are all measured here: cargo metadata/tree (graph), source scan (unsafe, C/C++ LoC),
RustSec advisory-db checkout (CVE history), nm -S on a built binary (size share).
Usage: census.py OUT.tsv [nm-binary]"""
import json, os, re, subprocess, sys, collections
OUT = sys.argv[1]; BIN = sys.argv[2] if len(sys.argv) > 2 else "target/debug/manuk-mcp"
PIN = os.environ.get("MANUK_CHROME_PIN", "145.0.7632.116")
def sh(c): return subprocess.run(c, shell=True, capture_output=True, text=True).stdout
meta = json.loads(sh("cargo metadata --format-version 1 --offline"))
pk = {p["id"]: p for p in meta["packages"]}
def tree(p):
    s = set()
    for l in sh(f"cargo tree -p {p} -e normal --prefix none -f '{{p}}' --offline 2>/dev/null").splitlines():
        m = re.match(r"(\S+) v(\S+)", l)
        if m: s.add((m.group(1), m.group(2)))
    return s
mcp, shell = tree("manuk-mcp"), tree("manuk-shell")
allp = mcp | shell
home = os.path.expanduser("~/.cargo/advisory-db/crates")
byname = collections.defaultdict(list)
for p in pk.values(): byname[(p["name"], p["version"])].append(p)
# size attribution: nm -S symbol sizes, crate = first known crate path segment in demangled name
libname = {}  # demangled path root -> package name
for q in pk.values():
    for t in q["targets"]:
        if any(k in ("lib", "proc-macro", "rlib") for k in t["kind"]): libname[t["name"].replace("-", "_")] = q["name"]
for n, _ in allp: libname.setdefault(n.replace("-", "_"), n)
CPP = {"js", "JS", "mozilla", "icu_78", "js_", "ProfilingStack", "Unified_cpp"}  # SpiderMonkey/ICU C++ namespaces -> mozjs_sys
names = set(libname) | CPP
size = collections.Counter(); total = 0
pat = re.compile(r"(?:^|[<\s:&(\[])([A-Za-z_][A-Za-z0-9_]*)::")
for l in sh(f"nm -S -C --size-sort {BIN}").splitlines():
    f = l.split(None, 3)
    if len(f) < 4 or f[2] not in "tTrRdD": continue
    try: sz = int(f[1], 16)
    except ValueError: continue
    total += sz
    owner = None
    for m in pat.finditer(f[3]):
        g = m.group(1)
        if g in CPP: owner = "mozjs_sys"; break
        if g in libname: owner = libname[g]; break
    if owner is None and not re.search(r"::", f[3]): owner = "(C/C++ or unnamed)"
    size[owner or "(std/core/alloc/other)"] += sz
def scan(d):
    u = rs = c = 0; forbid = False
    for root, ds, fs in os.walk(d):
        ds[:] = [x for x in ds if x not in ("tests", "benches", "examples", "target", ".git")]
        for fn in fs:
            p = os.path.join(root, fn)
            try:
                if fn.endswith(".rs"):
                    t = open(p, errors="ignore").read()
                    rs += t.count("\n")
                    u += len(re.findall(r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b|extern\b)", t))
                    forbid |= "forbid(unsafe_code)" in t
                elif fn.endswith((".c", ".cc", ".cpp", ".S", ".s", ".h", ".hpp")):
                    c += open(p, errors="ignore").read().count("\n")
            except OSError: pass
    return u, rs, c, forbid
rows = []
for (n, v) in sorted(allp):
    ps = byname.get((n, v)) or []
    p = ps[0] if ps else None
    d = os.path.dirname(p["manifest_path"]) if p else ""
    src = "path" if (p and p["source"] is None) else "registry"
    u, rs, c, fb = scan(d) if d and os.path.isdir(d) else (0, 0, 0, False)
    adv = []
    ad = os.path.join(home, n)
    if os.path.isdir(ad): adv = sorted(f[:-3] for f in os.listdir(ad) if f.endswith(".md"))
    rows.append(dict(crate=n, version=v, source=src, in_mcp=int(((n, v) in mcp)), in_shell=int((n, v) in shell),
        rust_loc=rs, c_cpp_loc=c, unsafe_sites=u, forbid_unsafe=int(fb), advisories_ever=len(adv),
        advisory_ids=";".join(adv), sym_bytes=size.get(n, 0), sym_share_pct=round(100 * size.get(n, 0) / total, 2) if total else 0))
# one row per crate NAME (several versions share the same symbols in the size column: count it once)
agg = collections.OrderedDict()
for r in rows:
    a = agg.get(r["crate"])
    if a is None: agg[r["crate"]] = dict(r); continue
    a["version"] += "," + r["version"]
    for k in ("rust_loc", "c_cpp_loc", "unsafe_sites"): a[k] += r[k]
    a["forbid_unsafe"] = a["forbid_unsafe"] & r["forbid_unsafe"]
    a["in_mcp"] |= r["in_mcp"]; a["in_shell"] |= r["in_shell"]
    a["advisory_ids"] = ";".join(sorted(set(filter(None, (a["advisory_ids"] + ";" + r["advisory_ids"]).split(";")))))
    a["advisories_ever"] = len(a["advisory_ids"].split(";")) if a["advisory_ids"] else 0
# Agent-path time/memory that WAS measured (tiny-page navigate, N=1/N=5); every other crate: "n/m" (not measured per crate)
AGENT = {
 "mozjs_sys": ("9.0 of 13.9 ms navigate = realm build (65%), docs/sprint/fl/p1/attrib-now.tsv + LIGHTPANDA-GAP s2", "js-gc-heap 3.8 MB + js-exec 0.1 MB PSS at N=1, DEPS-live.tsv; 8 'JS Helper' threads"),
 "mozjs": ("(included in the realm 9.0 ms above)", "(included above)"),
 "manuk-js": ("(prelude run inside the realm: 16 event-loop preludes 5.0 + window prelude 2.9 + bindings 1.1 ms)", "n/m"),
 "tokio": ("fetch_join_total 0.50-0.54 ms (4%, loopback, includes hyper/http)", "3.6 MB live at /heavy (W7.P2.a.a); 4 tokio-rt-worker threads, DEPS-live.tsv"),
 "stylo": ("cascade+layout of a 15-node page 0.06-0.18 ms (<=1.3%)", "computed styles ~1 MB at /heavy after dedup (LIGHTPANDA-GAP s3)"),
 "manuk-layout": ("(see stylo: 0.06-0.18 ms)", "LayoutBox vecs ~7 MB at /heavy"),
}
rows = list(agg.values())
# FL.D1.4: SpiderMonkey CVE history (C/C++ is not in RustSec). Source: docs/sprint/fl/JS-POLICY-CVE.tsv (FL.J2.a: 529
# Mozilla MFSA advisory pages 2020-2026 parsed per CVE). JS-engine CVEs = every class except excluded-* and
# UNLABELLED-memory-safety (component not public); the unlabelled ones are reported in the source string, not counted.
SM_TSV = "docs/sprint/fl/JS-POLICY-CVE.tsv"
_sm = [x.split("\t") for x in open(SM_TSV).read().splitlines()[1:] if x.strip()]
sm_ids = sorted({x[1] for x in _sm if not x[4].startswith("excluded") and x[4] != "UNLABELLED-memory-safety"})
sm_unl = sum(1 for x in _sm if x[4] == "UNLABELLED-memory-safety")
SM_SRC = (f"Mozilla MFSA 2020-2026 via {SM_TSV}: {len(sm_ids)} JS-engine CVEs (lower bound; "
          f"{sm_unl} more memory-safety CVEs have no public component)")
for r in rows:
    r["agent_path_time"], r["agent_path_mem"] = AGENT.get(r["crate"], ("n/m", "n/m"))
    r["advisory_source"] = "RustSec advisory-db (~/.cargo/advisory-db, checkout 2026-12-11)"
    if r["crate"] in ("mozjs_sys", "mozjs"):  # the wrapper and the engine carry the same CVEs (not summed)
        r["advisory_ids"] = ";".join(sm_ids); r["advisories_ever"] = len(sm_ids)
        r["advisory_source"] = SM_SRC
rows.sort(key=lambda r: -r["sym_bytes"])
cols = list(rows[0]); 
with open(OUT, "w") as f:
    f.write("# chrome_ver=%s; sym_bytes = nm -S bytes in %s (total %d), attributed by demangled crate path (relative size only)\n" % (PIN, BIN, total))
    f.write("\t".join(cols) + "\n")
    for r in rows: f.write("\t".join(str(r[c]) for c in cols) + "\n")
    f.write("# unattributed: " + "; ".join(f"{k}={v}" for k, v in size.items() if k.startswith("(")) + "\n")
print(sorted(size.items(), key=lambda kv:-kv[1])[:12]); print(len(rows), "rows; total sym bytes", total, {k: v for k, v in size.items() if k.startswith("(")})
