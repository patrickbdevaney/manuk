#!/usr/bin/env python3 -I
"""W7.H4 manuk arm for Speedometer 3.1: drive the engine via manuk-mcp, poll the runner, report steps done and score.
usage: speedometer-manuk.py [--url U] [--secs 60] [--runs 3]  -> rows appended to docs/sprint/w7/SPEEDOMETER.tsv; exit 1 if no score.
Gate can go red: the real page stalls at step 1/58 (score none, exit 1); a fixture page that publishes #result-number goes green."""
import os, re, sys, time, argparse
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
ap = argparse.ArgumentParser(); ap.add_argument("--url", default="http://localhost:8731/index.html?startAutomatically&iterationCount=3")
ap.add_argument("--secs", type=int, default=60); ap.add_argument("--runs", type=int, default=3)
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN") or open(os.path.join(HERE, "..", "docs/sprint/CHROME_PIN")).read().strip()
out = os.path.join(HERE, "..", "docs/sprint/w7/SPEEDOMETER.tsv"); bad = 0
for run in range(1, a.runs + 1):
    steps, score, t0 = 0, None, time.time()
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
        m.call("navigate", url=a.url)
        while time.time() - t0 < a.secs and score is None:
            m.call("wait_for", ms=1000); o = m.call("observe")
            # W7.H4.a.a: the old "(\d+) / (\d+)" and 'generic "N.N"' regexes matched the runner's own
            # "3.1" version label and read as a score; the score is only the number under "# Score" on #summary.
            if "#running" in o or "#summary" in o: steps = max(steps, 1)
            s = re.search(r'# Score\s*\n- generic "(\d+(?:\.\d+)?)"', o)
            if s and "#summary" in o: score = s.group(1); steps = 58
    if score is None: bad += 1
    row = f"manuk\trun{run}\tsteps_reached={steps}/58\tscore={score or 'none'}\twall_s={time.time()-t0:.0f}\tchrome_ver={pin}"
    print(row); open(out, "a").write(row + "\n")
sys.exit(1 if bad else 0)
