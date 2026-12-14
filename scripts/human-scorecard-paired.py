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

def capture_retry(chrome, url, png, win_h, crop, sid, variant, log):
    """W7.H5.4.d.a: Chrome sometimes writes no PNG (~13% of captures). One retry when the first capture is missing; logged."""
    got = capture(chrome, url, png, win_h, crop)
    if got: return got
    got = capture(chrome, url, png, win_h, crop)
    log.append((sid, variant, "recovered" if got else "failed"))
    print(f"{sid} {variant} ref-retry: {'recovered' if got else 'failed'} (no reference after first capture)", flush=True)
    return got

def main():
    corpus, fz_dir, r7_dir, out = sys.argv[1:5]
    os.makedirs(out, exist_ok=True)
    chrome = os.environ.get("CHROME_BIN") or "google-chrome"
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    sites = [l.rstrip("\n").split("\t") for l in open(corpus)][1:]
    retries = []  # (site, variant, "recovered" | "failed"): W7.H5.4.d.a one retry per missing reference, logged like the harness
    for sid, cat, url in sites:
        fz_ref = capture_retry(chrome, url, f"{out}/{sid}.frozen.png", H, False, sid, "frozen", retries)
        r7_ref = capture_retry(chrome, url, f"{out}/{sid}.720.png", H + hsc.CHROME_UI_PX, True, sid, "720", retries)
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
    if retries:
        rec = sum(1 for _, _, st in retries if st == "recovered")
        print(f"reference retries: {len(retries)} attempted, {rec} recovered; " + ", ".join(f"{a}/{b}={c}" for a, b, c in retries))
    # Missing reference PNGs after the retry: one per (site, variant) with no PNG on disk.
    missing = [(sid, v) for sid, _, _ in sites for v, f in (("frozen", f"{out}/{sid}.frozen.png"), ("720", f"{out}/{sid}.720.png")) if not os.path.exists(f)]
    print(f"missing reference PNGs after retry: {len(missing)} of {2 * len(sites)} paired captures" + (": " + ", ".join(f"{a}/{b}" for a, b in missing) if missing else ""))
    for sid, cat, url in sites:
        parts = []
        for ref_col in ("frozen", "720"):
            for eng in ("frozen", "720"):
                cs = [r["cls"] for r in out_rows if r["id"] == sid and r["ref"] == ref_col and r["engine_from"] == eng]
                parts.append(f"ref={ref_col} engine={eng}: {','.join(cs)}")
        print(f"{sid} {cat} | " + " | ".join(parts))

if __name__ == "__main__":
    main()
