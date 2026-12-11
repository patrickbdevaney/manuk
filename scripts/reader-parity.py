#!/usr/bin/env python3 -I
"""W7.T2.a reader-corpus a11y/shape parity, Boa 0.22 (bench/own-engine-reader) vs SpiderMonkey (target/release/a11y-dump --deterministic).
usage: reader-parity.py [--break-binding] [--out FILE.tsv]
Per page: shape = [(role,state)] sequence; full = [(role,name,state)] sequence (a11y-dump's bbox/geometry is dropped: the Boa arm has no layout).
diff classes: ok | name_only (shape equal, names differ) | shape (role/state sequence differs) | arm_error. Prints a summary and TSV rows
(arm_pair, page, class, sm_nodes, boa_nodes, first_diff, chrome_ver). Exit 0; the gate is the count, read from the summary."""
import sys, os, json, subprocess
ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
brk = "--break-binding" in sys.argv
out = sys.argv[sys.argv.index("--out") + 1] if "--out" in sys.argv else None
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN must be set")
SM = os.path.join(ROOT, "target/release/a11y-dump"); BOA = os.path.join(ROOT, "bench/own-engine-reader/target/release/own-engine-reader")
pages = [l.strip() for l in open(os.path.join(ROOT, "docs/sprint/w7/reader-corpus.txt")) if l.strip() and not l.startswith("#")]
def run(cmd):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        return json.loads(r.stdout) if r.returncode == 0 and r.stdout.strip() else None
    except Exception: return None
rows = []; counts = {}
for p in pages:
    f = os.path.join(ROOT, p)
    sm = run([SM, "--deterministic", "file://" + f]); boa = run([BOA, f] + (["--break-binding"] if brk else []))
    if sm is None or boa is None: cls, fd = "arm_error", ("sm" if sm is None else "boa") + " produced no tree"
    else:
        sh = lambda t: [(n["role"], n["state"]) for n in t]; fl = lambda t: [(n["role"], n["name"], n["state"]) for n in t]
        if fl(sm) == fl(boa): cls, fd = "ok", ""
        else:
            cls = "name_only" if sh(sm) == sh(boa) else "shape"
            a, b = fl(sm), fl(boa)
            i = next((i for i in range(min(len(a), len(b))) if a[i] != b[i]), min(len(a), len(b)))
            fd = "i=%d sm=%s boa=%s" % (i, a[i] if i < len(a) else None, b[i] if i < len(b) else None)
    counts[cls] = counts.get(cls, 0) + 1
    rows.append("boa-0.22-vs-sm\t%s\t%s\t%s\t%s\t%s\t%s" % (p, cls, len(sm or []), len(boa or []), fd.replace("\t", " "), pin))
print("\n".join(rows)); 
n = len(pages); bad = n - counts.get("ok", 0)
print("SUMMARY pages=%d ok=%d name_only=%d shape=%d arm_error=%d diff_pages=%d shape_diff_pages=%d" % (n, counts.get("ok", 0), counts.get("name_only", 0), counts.get("shape", 0), counts.get("arm_error", 0), bad, counts.get("shape", 0) + counts.get("arm_error", 0)))
if out: open(out, "w").write("arm_pair\tpage\tclass\tsm_nodes\tboa_nodes\tfirst_diff\tchrome_ver\n" + "\n".join(rows) + "\n")
