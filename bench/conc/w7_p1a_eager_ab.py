#!/usr/bin/env python3 -I
"""W7.P1.a.a.a: latency A/B of the stencil delazification default, arms interleaved.
`unset` is whatever the binary ships; `0` forces lazy stencils (on a binary whose default is eager), `1` forces eager.
Two instruments per run: engine-proc-full N=1 p50 ms/call (harness), and the median engine-side navigate
(`b_navigate_total`, w7_p1a_realm_probe.py 200), which is far less noisy.
PASS (exit 0) only if every trace passed, the unset arm's ms/call is no worse than `--against` (min, median and max all
<=), and its navigate band is disjoint-below. With `--against 0` the last condition makes it go red if the default is
flipped back to lazy.
usage: w7_p1a_eager_ab.py --out FILE.tsv [--against 0] [--runs 3]"""
import argparse, os, random, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness

COLS = ["stencil_env", "chrome_ver", "commit", "arm", "n", "run", "host_load1", "p50_ms", "p95_ms", "actions", "success", "peak_pss_mb", "wall_s", "navigate_ms"]
PROBE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "w7_p1a_realm_probe.py")


def navigate_ms():
    out = subprocess.run([sys.executable, "-I", PROBE, "200"], capture_output=True, text=True, env=os.environ, check=True).stdout
    return next(float(l.split("\t")[4]) for l in out.splitlines() if "\tb_navigate_total\t" in l)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--against", default="0", choices=["0", "1"])
    ap.add_argument("--runs", type=int, default=3)
    a = ap.parse_args()
    harness.pin()
    arms = ["unset", a.against]
    res = {v: [] for v in arms}
    new = not os.path.exists(a.out)
    with open(a.out, "a") as f:
        if new: f.write("\t".join(COLS) + "\n")
        for run in range(1, a.runs + 1):
            order = arms[:]; random.Random(f"eager-{run}").shuffle(order)
            for v in order:
                if v == "unset": os.environ.pop("MANUK_STENCIL_EAGER", None)
                else: os.environ["MANUK_STENCIL_EAGER"] = v
                r = harness.caged_cell("engine-proc-full", 1, run)
                if "infra" in r: sys.exit(f"INFRA {r['infra']}")
                r["stencil_env"] = v; r["navigate_ms"] = navigate_ms()
                f.write("\t".join(str(r[c]) for c in COLS) + "\n"); f.flush()
                print(f"{v} run={run} p50={r['p50_ms']} p95={r['p95_ms']} nav={r['navigate_ms']} pss={r['peak_pss_mb']} success={r['success']} load={r['host_load1']:.2f}", flush=True)
                res[v].append(r)
    d, o = (sorted(r["p50_ms"] for r in res[v]) for v in arms)
    dn, on = (sorted(r["navigate_ms"] for r in res[v]) for v in arms)
    call_ok = all(x <= y for x, y in zip(d, o))
    nav_ok = dn[-1] < on[0]
    ok = call_ok and nav_ok and all(r["success"] == 1.0 for v in arms for r in res[v])
    print(f"ms/call p50 unset {d} vs {a.against} {o}: {'no worse' if call_ok else 'WORSE'}")
    print(f"navigate ms unset {dn} vs {a.against} {on}: {'disjoint-below' if nav_ok else 'NOT below'}")
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
