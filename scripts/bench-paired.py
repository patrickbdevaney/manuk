#!/usr/bin/env python3
"""FL.M1 load-robust paired A/B. Runs arm A and arm B interleaved (order flips every pair) so host load
hits both arms in the same moment, and judges the PAIRED delta, never absolute numbers. Two metrics per run:
wall seconds and cpu seconds (user+sys of the child tree; far less load-sensitive than wall).

  python3 -I scripts/bench-paired.py --a 'cmd A' --b 'cmd B' [--pairs 5] [--metric cpu|wall] [--out f.tsv]
  python3 -I scripts/bench-paired.py --self 'cmd'          # A vs A self-agreement control
Env per arm: --env-a K=V ... / --env-b K=V ... (repeatable).
Band = max(2*MAD of the per-pair delta%, --floor-pct). delta is 'real' only if |median delta%| > band.
Exit 0 always for measurement; with --expect-within the exit is 1 if |median| is outside the band (self test).
Rows carry chrome_ver=$MANUK_CHROME_PIN; do not diff rows with different chrome_ver.
"""
import argparse, os, resource, statistics, subprocess, sys, time

ap = argparse.ArgumentParser()
ap.add_argument("--a"); ap.add_argument("--b"); ap.add_argument("--self", dest="selfcmd")
ap.add_argument("--env-a", action="append", default=[]); ap.add_argument("--env-b", action="append", default=[])
ap.add_argument("--pairs", type=int, default=5)
ap.add_argument("--metric", choices=("cpu", "wall"), default="cpu")
ap.add_argument("--floor-pct", type=float, default=1.0)
ap.add_argument("--timeout", type=float, default=600)
ap.add_argument("--out"); ap.add_argument("--label", default="")
ap.add_argument("--expect-within", action="store_true")
a = ap.parse_args()
if a.selfcmd:
    a.a = a.b = a.selfcmd
if not (a.a and a.b):
    sys.exit("need --a and --b (or --self)")
if a.pairs < 3:
    sys.exit("need >= 3 pairs")
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")

def run(cmd, envs):
    env = dict(os.environ)
    for kv in envs:
        k, _, v = kv.partition("="); env[k] = v
    r0 = resource.getrusage(resource.RUSAGE_CHILDREN); t0 = time.monotonic()
    subprocess.run(cmd, shell=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=a.timeout)
    wall = time.monotonic() - t0; r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
    return wall, (r1.ru_utime - r0.ru_utime) + (r1.ru_stime - r0.ru_stime)

rows = []
for i in range(a.pairs):
    order = ("A", "B") if i % 2 == 0 else ("B", "A")
    res = {}
    for arm in order:
        res[arm] = run(a.a if arm == "A" else a.b, a.env_a if arm == "A" else a.env_b)
    rows.append((i + 1, res["A"], res["B"], os.getloadavg()[0]))
k = 1 if a.metric == "cpu" else 0
deltas = [100.0 * (r[2][k] - r[1][k]) / r[1][k] for r in rows if r[1][k] > 0]
med = statistics.median(deltas)
mad = statistics.median([abs(d - med) for d in deltas])
band = max(2 * mad, a.floor_pct)
real = abs(med) > band
for r in rows:
    print(f"pair {r[0]}: A wall {r[1][0]:.3f} cpu {r[1][1]:.3f} | B wall {r[2][0]:.3f} cpu {r[2][1]:.3f} | load1 {r[3]:.1f}")
verdict = "REAL" if real else "WITHIN-BAND"
print(f"metric={a.metric} pairs={len(deltas)} median_delta={med:+.2f}% band=+-{band:.2f}% (MAD {mad:.2f}) range=[{min(deltas):+.1f},{max(deltas):+.1f}] -> {verdict} chrome_ver={pin}")
if a.out:
    new = not os.path.exists(a.out)
    with open(a.out, "a") as f:
        if new: f.write("label\tmetric\tpairs\tmedian_delta_pct\tband_pct\tverdict\tmax_load1\tchrome_ver\n")
        f.write(f"{a.label}\t{a.metric}\t{len(deltas)}\t{med:+.2f}\t{band:.2f}\t{verdict}\t{max(r[3] for r in rows):.1f}\t{pin}\n")
if a.expect_within and real:
    sys.exit(1)
