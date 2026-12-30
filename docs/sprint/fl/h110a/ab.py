#!/usr/bin/env python3
"""FL.H1.10.a paired A/B: h26 + the FL.H1.10 controls, 3 runs, arms interleaved, one frozen-mode reference per site.
usage (from repo root): ab.py BASE_BIN NEW_BIN OUTDIR ID..."""
import importlib.util, os, re, sys
s = importlib.util.spec_from_file_location("h", "scripts/human-scorecard.py"); h = importlib.util.module_from_spec(s); s.loader.exec_module(h)
base, new, out, ids = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
os.makedirs(out, exist_ok=True)
pin = open("docs/sprint/CHROME_PIN").read().strip()
urls = {l.split("\t")[0]: l.rstrip("\n").split("\t")[2] for l in open("docs/sprint/w7/human-corpus.tsv")}
print("arm\tid\trun\tclass\twhy\tcold_s\tchrome_ver", flush=True)
for sid in ids:
    ref = f"{out}/{sid}.ref.png"
    h.capture_ref("google-chrome", urls[sid], ref, "frozen")
    for run in (1, 2, 3):
        for arm, binp in (("base", base), ("new", new)) if run % 2 else (("new", new), ("base", base)):
            png = f"{out}/{sid}.{arm}{run}.png"
            if os.path.exists(png): os.remove(png)
            rc, o, e, wall = h.sh([binp, "render", urls[sid], "-o", png, "--width", str(h.W), "--height", str(h.H), "--gui-path"])
            err = None if rc == 0 and os.path.exists(png) else ("timeout" if rc == 124 else f"rc={rc}")
            cls, why, _ = h.classify(png, ref, err)
            print(f"{arm}\t{sid}\t{run}\t{cls}\t{why}\t{wall:.2f}\t{pin}", flush=True)
