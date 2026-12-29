#!/usr/bin/env python3 -I
"""FL.D1 gate (FL.D1.4: no stale rows, SpiderMonkey CVEs joined with source, no UNMEASURED in DEPS.md): DEPS.tsv has one row per runtime dependency (manuk-mcp + manuk-shell trees), every numeric
field parses, and >= 3 candidate rows FL.D1.* exist in GRAPH.tsv, each naming a finish-line row and none a crypto/codec crate."""
import re, subprocess, sys
tsv = sys.argv[1] if len(sys.argv) > 1 else "docs/sprint/fl/DEPS.tsv"
def tree(p):
    o = subprocess.run(f"cargo tree -p {p} -e normal --prefix none -f '{{p}}' --offline 2>/dev/null", shell=True, capture_output=True, text=True).stdout
    return {l.split()[0] for l in o.splitlines() if l.strip()}
want = tree("manuk-mcp") | tree("manuk-shell")
L = [l.rstrip("\n").split("\t") for l in open(tsv) if not l.startswith("#")]
h = L[0]; rows = [dict(zip(h, x)) for x in L[1:]]
have = {r["crate"] for r in rows}; bad = []
miss = sorted(want - have)
if miss: bad.append(f"{len(miss)} runtime deps without a row, e.g. {miss[:5]}")
for r in rows:
    for c in ("rust_loc", "c_cpp_loc", "unsafe_sites", "advisories_ever", "sym_bytes"):
        if not re.fullmatch(r"\d+", r.get(c, "")): bad.append(f"{r['crate']}: {c}={r.get(c)!r}")
    if not r.get("agent_path_time"): bad.append(f"{r['crate']}: agent_path_time empty")
g = [l.split("\t") for l in open("docs/sprint/GRAPH.tsv")]
cand = [x for x in g if re.fullmatch(r"FL\.D1\.\d+", x[0])]
if len(cand) < 3: bad.append(f"only {len(cand)} FL.D1.<n> candidate rows in GRAPH.tsv")
for x in cand:
    if not re.search(r"\b(H[1-3]|A[1-6]|J[12]|S1|D1)\b", x[7] + x[6]): bad.append(f"{x[0]} names no finish-line row")
    if re.search(r"\b(ring|rustls|sha2|blake3|aws-lc|openssl|crypto|av1|h264|hevc)\b", x[6].lower()): bad.append(f"{x[0]} targets crypto/codec")
# FL.D1.4: no stale rows (a crate that left the tree, e.g. rmcp after FL.D1.3, must not survive a re-run)
stale = sorted(have - want)
if stale: bad.append(f"{len(stale)} rows for crates no longer in the tree, e.g. {stale[:5]}")
# FL.D1.4: the C++ engine's CVE history is joined in, with its source (RustSec does not cover SpiderMonkey)
for r in rows:
    if r["crate"] in ("mozjs_sys", "mozjs"):
        if not re.fullmatch(r"[1-9]\d*", r.get("advisories_ever", "")) or not r.get("advisory_ids"): bad.append(f"{r['crate']}: SpiderMonkey CVE column empty")
        if not r.get("advisory_source", "").strip(): bad.append(f"{r['crate']}: advisory_source empty")
# FL.D1.4: no UNMEASURED cell left in the census write-up
md = tsv.rsplit("/", 1)[0] + "/DEPS.md"
try:
    if "UNMEASURED" in open(md).read(): bad.append(f"UNMEASURED left in {md}")
except OSError: bad.append(f"{md} missing")
print(f"{len(rows)} rows, {len(want)} runtime deps, {len(cand)} candidates")
if bad: print("FAIL"); [print(" ", b) for b in bad[:20]]; sys.exit(1)
print("PASS")
