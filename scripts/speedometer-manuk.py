#!/usr/bin/env python3 -I
"""W7.H4 manuk arm for Speedometer 3.1: drive the engine via manuk-mcp, poll the runner, report steps done and score.
usage: speedometer-manuk.py [--url U] [--secs 60] [--runs 3]  -> rows appended to docs/sprint/w7/SPEEDOMETER.tsv; exit 1 if no score.
exit 2: refused, the run would not be an engine run (MANUK_BACKEND set to anything but engine, or a chrome.real child under manuk-mcp).
Gate can go red: a page with no score heading or a stalled run (score none, exit 1); a fixture page that publishes a score goes green."""
import os, re, sys, time, argparse
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
ap = argparse.ArgumentParser(); ap.add_argument("--url", default="http://localhost:8731/index.html?startAutomatically&iterationCount=3")
ap.add_argument("--secs", type=int, default=60); ap.add_argument("--runs", type=int, default=3)
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN") or open(os.path.join(HERE, "..", "docs/sprint/CHROME_PIN")).read().strip()
out = os.path.join(HERE, "..", "docs/sprint/w7/SPEEDOMETER.tsv"); bad = 0

def chrome_children(pid):
    """Names of processes whose parent is pid and whose command line mentions chrome (a stale Chrome-backed manuk-mcp spawns chrome.real)."""
    found = []
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            stat = open(f"/proc/{d}/stat").read()
            ppid = int(stat.rsplit(")", 1)[1].split()[1])
            if ppid != pid:
                continue
            cmd = open(f"/proc/{d}/cmdline").read().replace("\0", " ")
        except OSError:
            continue
        if "chrome" in cmd.lower():
            found.append(cmd.strip())
    return found

def refuse(why):
    print(f"REFUSED: {why}; this is not an engine run, no row written", file=sys.stderr)
    sys.exit(2)

backend = os.environ.get("MANUK_BACKEND", "engine")
if backend not in ("", "engine"):
    refuse(f"MANUK_BACKEND={backend}")
for run in range(1, a.runs + 1):
    steps, total, score, t0 = 0, 174, None, time.time()
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp"), "--backend", "engine"] + (["--jit-tier", os.environ["MANUK_JIT_MODE"]] if os.environ.get("MANUK_JIT_MODE") else [])) as m:
        m.call("navigate", url=a.url)
        kids = chrome_children(m.p.pid)
        if kids:
            refuse(f"manuk-mcp spawned a Chrome child: {kids[0][:120]}")
        while time.time() - t0 < a.secs and score is None:
            time.sleep(1); o = m.call("observe")
            # W7.H4.a.a: a bare 'generic "N.N"' also matches the runner's "3.1" version label, so the score is only
            # the number directly under "# Score". W7.H4.b.b.a: observe never prints "#summary"/"#running"; progress is
            # the runner's "N / 174" text (20 suites x iterationCount 3, less what it skips).
            p = re.search(r'(?<![\d.])(\d+) / (\d+)(?![\d.])', o)
            if p: steps, total = max(steps, int(p.group(1))), int(p.group(2))
            s = re.search(r'# Score\s*\n- generic "(\d+(?:\.\d+)?)"', o)
            if s: score = s.group(1); steps = total
    if score is None: bad += 1
    row = f"manuk\trun{run}\tsteps_reached={steps}/{total}\tscore={score or 'none'}\twall_s={time.time()-t0:.0f}\tchrome_ver={pin}\tjit={os.environ.get('MANUK_JIT_MODE') or 'default'}"
    print(row); open(out, "a").write(row + "\n")
sys.exit(1 if bad else 0)
