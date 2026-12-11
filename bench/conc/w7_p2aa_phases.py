#!/usr/bin/env python3 -I
"""W7.P2.a.a: PSS of ONE engine-proc-full process after each phase of the heavy trace (nav, snapshot, find, click).
Usage: w7_p2aa_phases.py [--page /heavy] [--reps 3]. chrome_ver=$MANUK_CHROME_PIN."""
import os, sys, time, threading, argparse
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE)
import harness, fixtures
def pss(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
ap = argparse.ArgumentParser(); ap.add_argument("--page", default="/heavy"); ap.add_argument("--reps", type=int, default=3)
a = ap.parse_args()
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
for rep in range(a.reps):
    arm = harness.Arm("engine-proc-full", 1); c = arm.connect(); pid = c.p.pid; row = {"idle": pss(pid)}
    def peak(f):
        mx = [0.0]; stop = threading.Event()
        def s():
            while not stop.is_set(): mx[0] = max(mx[0], pss(pid)); time.sleep(0.005)
        t = threading.Thread(target=s); t.start(); r = f(); stop.set(); t.join(); return r, mx[0]
    _, row["nav_peak"] = peak(lambda: c.tool("navigate", {"url": base + a.page})); row["after_nav"] = pss(pid)
    _, row["snap_peak"] = peak(lambda: c.tool("snapshot", {})); row["after_snap"] = pss(pid)
    out, _ = c.tool("find", {"query": "Pick 1337"}); 
    import re; m = re.search(r"\[(h\d+)\]", out or "")
    if m: _, row["click_peak"] = peak(lambda: c.tool("click", {"handle": m.group(1), "action": "click"})); row["after_click"] = pss(pid)
    print(f"rep={rep}\t" + "\t".join(f"{k}={v:.1f}" for k, v in row.items()) + f"\tchrome_ver={harness.pin()}", flush=True)
    c.close(); arm.stop()
