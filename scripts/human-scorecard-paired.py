#!/usr/bin/env python3
"""W7.H5.4.d paired control for the reference-viewport measurement (measurement only; rubric untouched).
The two scorecard passes captured their Chrome references at different times, so bot walls and live content can
move a site between columns. This script captures BOTH reference variants back-to-back per site
(frozen = --window-size=1280,720 as the harness does; 720 = --window-size=1280,807 cropped to 1280x720), then
classifies the engine PNGs already rendered by each pass (r1..r3) against each paired reference with the frozen
classify() from scripts/human-scorecard.py. Engine output is therefore the only thing that varies across columns.
Usage: scripts/human-scorecard-paired.py <corpus.tsv> <frozen-pass-dir> <720-pass-dir> <paired-out-dir>
Writes <paired-out-dir>/paired-rows.json."""
import importlib.util, json, os, subprocess, sys
from PIL import Image
spec = importlib.util.spec_from_file_location("hsc", os.path.join(os.path.dirname(os.path.abspath(__file__)), "human-scorecard.py"))
hsc = importlib.util.module_from_spec(spec); spec.loader.exec_module(hsc)
W, H = hsc.W, hsc.H

def capture(chrome, url, png, win_h, crop):
    if os.path.exists(png): os.remove(png)
    hsc.sh([chrome, "--headless=new", "--disable-gpu", f"--window-size={W},{win_h}", f"--screenshot={png}",
            "--hide-scrollbars", "--virtual-time-budget=8000", url], 45)
    if crop and os.path.exists(png):
        Image.open(png).convert("RGB").crop((0, 0, W, H)).save(png)
    return png if os.path.exists(png) else None

def main():
    corpus, fz_dir, r7_dir, out = sys.argv[1:5]
    os.makedirs(out, exist_ok=True)
    chrome = os.environ.get("CHROME_BIN") or "google-chrome"
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    sites = [l.rstrip("\n").split("\t") for l in open(corpus)][1:]
    for sid, cat, url in sites:
        fz_ref = capture(chrome, url, f"{out}/{sid}.frozen.png", H, False)
        r7_ref = capture(chrome, url, f"{out}/{sid}.720.png", H + hsc.CHROME_UI_PX, True)
    out_rows = []
    for sid, cat, url in sites:
        for run in (1, 2, 3):
            for ref_col, ref in (("frozen", f"{out}/{sid}.frozen.png"), ("720", f"{out}/{sid}.720.png")):
                for col, d in (("frozen", fz_dir), ("720", r7_dir)):
                    eng = f"{d}/{sid}.r{run}.png"
                    e = None if os.path.exists(eng) else "missing-engine-png"
                    cls, why, D = hsc.classify(eng, ref if os.path.exists(ref) else None, e)
                    out_rows.append(dict(id=sid, cat=cat, run=run, ref=ref_col, engine_from=col, cls=cls, why=why, chrome_ver=pin))
    json.dump(out_rows, open(f"{out}/paired-rows.json", "w"), indent=1)
    print("paired rows:", len(out_rows))

if __name__ == "__main__":
    main()
