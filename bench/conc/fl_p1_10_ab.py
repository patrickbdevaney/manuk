#!/usr/bin/env python3 -I
"""FL.P1.10: the walk click's two act settles (`act_click_settle` + the `settle` stage), fold on vs off.

Runs bench/conc/fl_p1_2_b_a_attrib.py once per arm per round (R rounds, arms interleaved on ONE binary; off = MANUK_SETTLE_FOLD=off)
and prints TSV rows: chrome_ver, run, arm, call, act_click_settle, settle, sum (ms, p50 over K calls), load1.
usage: [R=3] [K=15]   env MANUK_MCP_BIN, MANUK_CHROME_PIN"""
import os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
cv = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
R = int(sys.argv[1]) if len(sys.argv) > 1 else 3; K = sys.argv[2] if len(sys.argv) > 2 else "15"
print("chrome_ver\trun\tarm\tcall\tact_click_settle_ms\tsettle_ms\tsum_ms\tload1", flush=True)
for r in range(1, R + 1):
    for arm in ("off", "on"):
        env = dict(os.environ, MANUK_SETTLE_FOLD="off" if arm == "off" else "default")
        load = os.getloadavg()[0]
        # The attrib exits 1 when its own wall-residual check fails under load; the stage rows are still complete.
        out = subprocess.run([sys.executable, "-I", os.path.join(HERE, "fl_p1_2_b_a_attrib.py"), "1", K], env=env, capture_output=True, text=True).stdout
        d = {(f[2], f[3]): float(f[4]) for f in (l.split("\t") for l in out.splitlines()) if len(f) == 5 and f[3] in ("settle", "act_click_settle")}
        if len(d) != 4: sys.exit(f"attrib run {r}/{arm} produced no settle rows:\n{out[-2000:]}")
        for call in ("click1", "click2"):
            a, s = d[(call, "act_click_settle")], d[(call, "settle")]
            print(f"{cv}\t{r}\t{arm}\t{call}\t{a:.3f}\t{s:.3f}\t{a + s:.3f}\t{load:.0f}", flush=True)
