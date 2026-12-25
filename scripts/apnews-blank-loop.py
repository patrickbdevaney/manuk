#!/usr/bin/env python3
"""Repeat `manuk render https://apnews.com/ --gui-path` at 1280x1024 and classify each PNG.

Used by sprint node USABLE.1.b.a.a.a.d.a.a (the 1-in-21 blank apnews viewport).
Each run writes OUT/r<i>.png and OUT/r<i>.log (stderr+stdout). A run is:
  - challenge: the log contains 'Just a moment' (Cloudflare interstitial), not counted in the streak;
  - blank:     the PNG has fewer than 1000 distinct colours; the loop stops at the first one so the
               html/body state dumped by MANUK_RENDER_EVAL is preserved;
  - low:       1000-9999 colours; not blank, resets the >=10000 streak.
  - painted:   >= 10000 colours; extends the consecutive streak.
The loop stops when the streak reaches TARGET (default 40) or a blank is seen.

Usage: apnews-blank-loop.py OUT_DIR [MAX_RUNS] [TARGET_STREAK]
Run from the repo root with target/release/manuk built.
"""
import json
import os
import subprocess
import sys
import time

from PIL import Image

EVAL_JS = (
    "var h=document.documentElement,b=document.body;"
    "function d(e){var s=getComputedStyle(e);return e.tagName+' cls='+e.className+' op='+s.opacity"
    "+' vis='+s.visibility+' disp='+s.display+' h='+e.getBoundingClientRect().height}"
    "console.warn('EVAL '+d(h)+' | '+d(b)+' | title='+document.title+' | nodes='+document.getElementsByTagName('*').length)"
)
BIN = "./target/release/manuk"
URL = "https://apnews.com/"


def main():
    out = sys.argv[1]
    max_runs = int(sys.argv[2]) if len(sys.argv) > 2 else 60
    target = int(sys.argv[3]) if len(sys.argv) > 3 else 40
    os.makedirs(out, exist_ok=True)
    env = {**os.environ, "MANUK_RENDER_EVAL": EVAL_JS, "MANUK_RENDER_DIAG": "1"}
    streak = 0
    rows = []
    for i in range(max_runs):
        png = os.path.join(out, f"r{i}.png")
        t = time.time()
        try:
            p = subprocess.run(
                [BIN, "render", URL, "-o", png, "--width", "1280", "--height", "1024", "--gui-path"],
                capture_output=True, text=True, timeout=300, env=env,
            )
            log = p.stderr + p.stdout
            rc = p.returncode
        except subprocess.TimeoutExpired:
            log, rc = "", "TIMEOUT"
        with open(os.path.join(out, f"r{i}.log"), "w") as f:
            f.write(log)
        challenge = "Just a moment" in log
        try:
            im = Image.open(png).convert("RGB")
            colours = len(im.getcolors(1 << 24) or [])
        except Exception:
            colours = -1
        wall = time.time() - t
        if challenge:
            kind = "challenge"
        elif colours < 0:
            kind = "nopng"
        elif colours < 1000:
            kind = "BLANK"
        elif colours < 10000:
            kind = "low"
        else:
            kind = "painted"
        evals = [l for l in log.splitlines() if "EVAL" in l]
        row = {"run": i, "kind": kind, "colours": colours, "wall_s": round(wall, 1), "rc": rc, "eval": evals}
        rows.append(row)
        print(json.dumps(row), flush=True)
        if kind == "challenge":
            continue
        if kind == "painted":
            streak += 1
            if streak >= target:
                print(f"STREAK {streak} non-challenge runs >=10000 colours; stop", flush=True)
                break
            continue
        if kind == "low":
            # 1000-9999 colours: not blank, but breaks the >=10000 streak; keep going
            streak = 0
            continue
        # BLANK or nopng: stop so the state is preserved
        print(f"STOP at run {i}: {kind} (colours={colours}); streak was {streak}", flush=True)
        break
    with open(os.path.join(out, "summary.json"), "w") as f:
        json.dump(rows, f, indent=1)


if __name__ == "__main__":
    main()
