#!/usr/bin/env python3 -I
"""FL.J2.c.b: re-measure baseline vs none (jitless) settle on the sites that were disjoint-band slower under none in FL.J2.c.

usage: recheck_none.py --settle-tsv docs/sprint/fl/JS-POLICY-settle.tsv --runs 5 --out docs/sprint/fl/JS-POLICY-none-recheck.tsv [--timeout 120]
Selection (from the FL.J2.c settle rows, same rule as the policy doc): sites with 3 numeric rows in every tier whose
none 3-run band lies entirely above the baseline band (44 sites). Each recheck run visits every selected site once per
tier, alternating which tier goes first per site and per run (interleaved, so a time-window drift hits both tiers alike).
Rows: tier metric key run value unit chrome_ver  (value = wall ms, or ERR if a11y-dump exits non-zero, or TIMEOUT).
Requires MANUK_CHROME_PIN in the environment (stamped on every row). Network-bound; run it in its own systemd scope.
"""
import sys, os, subprocess, argparse, time, collections

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
ap = argparse.ArgumentParser()
ap.add_argument("--settle-tsv", required=True)
ap.add_argument("--runs", type=int, default=5)
ap.add_argument("--timeout", type=float, default=120)
ap.add_argument("--out", required=True)
ap.add_argument("--bin", default=os.path.join(ROOT, "target/release/a11y-dump"))
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN must be set")


def select(path):
    """Sites with 3 numeric rows in every tier and none band strictly above baseline band."""
    d = collections.defaultdict(lambda: collections.defaultdict(list))
    for line in open(path).read().splitlines()[1:]:
        f = line.split("\t")
        if len(f) < 6 or f[1] != "settle_ms":
            continue
        d[f[2]][f[0]].append(None if f[4] == "TIMEOUT" else float(f[4]))
    out = []
    for u, t in d.items():
        if not all(len(t[m]) == 3 and None not in t[m] for m in ("full", "baseline", "none")):
            continue
        if min(t["none"]) > max(t["baseline"]):
            out.append(u)
    return sorted(out)


def run(url, mode):
    """-> wall ms, or 'ERR' / 'TIMEOUT'."""
    env = dict(os.environ, MANUK_JIT_MODE=mode)
    t = time.time()
    try:
        r = subprocess.run([a.bin, url], capture_output=True, text=True, env=env, timeout=a.timeout)
    except subprocess.TimeoutExpired:
        return "TIMEOUT"
    ms = round((time.time() - t) * 1000, 1)
    return ms if r.returncode == 0 else "ERR"


sites = select(a.settle_tsv)
print(f"selected {len(sites)} sites (none band above baseline band)", flush=True)
rows = []
for r in range(1, a.runs + 1):
    for i, url in enumerate(sites):
        order = ["baseline", "none"] if (r + i) % 2 else ["none", "baseline"]
        for mode in order:
            v = run(url, mode)
            rows.append((mode, "settle_ms", url, r, v, "ms", pin))
            print("\t".join(str(x) for x in rows[-1]), flush=True)
    # write partial results after each run so a crash keeps finished runs
    with open(a.out, "w") as fh:
        fh.write("tier\tmetric\tkey\trun\tvalue\tunit\tchrome_ver\n")
        fh.write("\n".join("\t".join(str(x) for x in row) for row in rows) + "\n")
print("done", len(rows), "rows", flush=True)
