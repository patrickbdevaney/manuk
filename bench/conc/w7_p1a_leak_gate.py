#!/usr/bin/env python3 -I
"""W7.P1.a.a gate: PSS after 600 tiny-page navigations must be <= 2x the PSS after 100 (no per-navigation leak).
Runs w7_p1a_realm_probe.py 601. MANUK_NO_NAV_GC=1 is the red case (the release reverted: 1,278 vs 239 MB)."""
import os, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
if not os.environ.get("MANUK_CHROME_PIN"): sys.exit("MANUK_CHROME_PIN unset")
out = subprocess.run([sys.executable, "-I", f"{here}/w7_p1a_realm_probe.py", "601"], capture_output=True, text=True, env=os.environ).stdout
pss = {int(l.split("\t")[2]): int(l.split("\t")[4]) for l in out.splitlines() if "\tpss_after_navs\t" in l}
if 100 not in pss or 600 not in pss: print("FAIL no pss rows"); sys.exit(1)
a, b = pss[100] / 1024, pss[600] / 1024
ok = b <= 2 * a
print(f"{os.environ['MANUK_CHROME_PIN']}\tpss100_mb={a:.1f}\tpss600_mb={b:.1f}\tratio={b / a:.2f}\t{'PASS' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
