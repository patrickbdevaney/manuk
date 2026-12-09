#!/usr/bin/env python3 -I
"""W7.P2.b: tiny-page (/form) PSS per agent at N=5, proc arm vs zygote arm. One navigate each, then PSS of every agent
process (+ the zygote parent shared over N for the zygote arm). Usage: w7_p2b_form.py [--reps 3] [--env K=V ...] [--tag label]
Prints a TSV row per arm per rep. chrome_ver = $MANUK_CHROME_PIN (recorded, not used: no Chrome here)."""
import os, sys, time, subprocess, threading, argparse, statistics, tempfile
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, "scripts"))
import harness, fixtures
def pss(pid):
    try:
        for l in open(f"/proc/{pid}/smaps_rollup"):
            if l.startswith("Pss:"): return int(l.split()[1]) / 1024
    except OSError: return 0.0
def kids(pid):
    out = subprocess.run(["pgrep", "-P", str(pid)], capture_output=True, text=True).stdout.split()
    return [int(x) for x in out]
def cell(arm_name, n, base):
    arm = harness.Arm(arm_name, n); cl = []
    try:
        for _ in range(n):
            c = arm.connect(); cl.append(c)
            c.tool("navigate", {"url": base + "/form"})
        time.sleep(0.5)
        if arm_name == "engine-fork":
            pids = kids(arm.zy.pid); zy = pss(arm.zy.pid)
            tot = sum(pss(p) for p in pids) + zy
        else:
            pids = [c.p.pid for c in cl]; tot = sum(pss(p) for p in pids)
        return tot / n, len(pids)
    finally:
        for c in cl: c.close()
        arm.stop()
def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--reps", type=int, default=3); ap.add_argument("--n", type=int, default=5)
    ap.add_argument("--tag", default="base"); ap.add_argument("--arms", default="engine-proc-full,engine-fork")
    a = ap.parse_args()
    pin = harness.pin()
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    res = {}
    for r in range(a.reps):
        for arm in a.arms.split(","):
            v, k = cell(arm, a.n, base); res.setdefault(arm, []).append(v)
            print(f"row\t{a.tag}\t{arm}\tN={a.n}\trep={r}\tMB_per_agent={v:.2f}\tprocs={k}\tchrome_ver={pin}", flush=True)
    for arm, v in res.items():
        print(f"summary\t{a.tag}\t{arm}\tN={a.n}\tmean={statistics.mean(v):.2f}\tmin={min(v):.2f}\tmax={max(v):.2f}\tchrome_ver={pin}")
main()
