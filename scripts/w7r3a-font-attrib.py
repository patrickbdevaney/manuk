#!/usr/bin/env python3
"""W7.R3.a: attribute the unicode-range loss — webfonts on vs forced fallback (MANUK_NO_WEBFONT=1).

Reads tri-sweep results.tsv dirs (one per run per arm per site set) and reports, per run, the mean
per-site SHAPE delta (on minus forced-fallback, in shape points) over sites scored in both arms.

PRE-REGISTERED PASS RULE (fixed before any data was read; do not edit after the first SCOREBOARD-style row):
  • sign reproduced: on the unicode-range set, the mean delta has the SAME sign in all 3 runs, and the
    3-run band (min..max of the per-run means) excludes 0;
  • control is inert: on the no-@font-face control set every per-run |mean delta| <= CONTROL_TOL points.
  Exit 0 only if both hold; exit 1 otherwise (the red verdict is printed, never softened).

usage:
  w7r3a-font-attrib.py --on RUN1 RUN2 RUN3 --off RUN1 RUN2 RUN3 --control-on C1 C2 C3 --control-off D1 D2 D3
  w7r3a-font-attrib.py --selftest   (labels shuffled per site: the rule must go RED)
"""
import argparse, csv, os, random, statistics, sys

CONTROL_TOL = 1.0   # shape points; the control has no external @font-face, so the switch should be inert
MIN_SHIFT = 0.0     # band must exclude 0 strictly

def load(dirpath):
    # tri-sweep's results.tsv is HEADERLESS: tag, url, m1_status, cov, shape, vis, paths, ...
    p = os.path.join(dirpath, "results.tsv")
    out = {}
    for line in open(p, encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if len(f) < 5 or f[2] not in ("OK", "LOW_SAMPLE") or not f[4]:
            continue
        try:
            out[f[1]] = float(f[4])   # last row for a URL wins (HEAD/TAIL sections can repeat a site)
        except ValueError:
            pass
    return out

def per_run_deltas(on_dir, off_dir):
    on, off = load(on_dir), load(off_dir)
    both = sorted(set(on) & set(off))
    d = {u: on[u] - off[u] for u in both}
    return d

def summarize(label, on_dirs, off_dirs):
    runs = [per_run_deltas(a, b) for a, b in zip(on_dirs, off_dirs)]
    means = [statistics.mean(d.values()) if d else float("nan") for d in runs]
    ns = [len(d) for d in runs]
    return runs, means, ns

def verdict(on_dirs, off_dirs, c_on, c_off, selftest_shuffle=False):
    runs, means, ns = summarize("unicode-range", on_dirs, off_dirs)
    if selftest_shuffle:
        # deliberately broken input: swap each site's on/off label at random, so no real effect survives
        rng = random.Random(7)
        runs = []
        for a, b in zip(on_dirs, off_dirs):
            on, off = load(a), load(b)
            both = sorted(set(on) & set(off))
            d = {}
            for u in both:
                x, y = (on[u], off[u]) if rng.random() < 0.5 else (off[u], on[u])
                d[u] = x - y
            runs.append(d)
        means = [statistics.mean(d.values()) if d else float("nan") for d in runs]
    _, cmeans, cns = summarize("control", c_on, c_off)
    signs = [1 if m > 0 else -1 if m < 0 else 0 for m in means]
    same_sign = len(set(signs)) == 1 and signs[0] != 0
    band = (min(means), max(means))
    band_excludes_zero = band[0] > MIN_SHIFT or band[1] < -MIN_SHIFT
    control_inert = all(abs(m) <= CONTROL_TOL for m in cmeans)
    ok = same_sign and band_excludes_zero and control_inert
    return ok, runs, means, ns, cmeans, cns, band

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--on", nargs=3); ap.add_argument("--off", nargs=3)
    ap.add_argument("--control-on", nargs=3); ap.add_argument("--control-off", nargs=3)
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--out")
    a = ap.parse_args()
    if a.selftest:
        base = "/tmp/w7r3a"
        ok, *_ = verdict([f"{base}/out-{r}-unicode-range-on" for r in (1, 2, 3)],
                         [f"{base}/out-{r}-unicode-range-off" for r in (1, 2, 3)],
                         [f"{base}/out-{r}-control-nofontface-on" for r in (1, 2, 3)],
                         [f"{base}/out-{r}-control-nofontface-off" for r in (1, 2, 3)],
                         selftest_shuffle=True)
        print("selftest (shuffled labels): rule", "GREEN — the gate is blind" if ok else "RED — gate can go red")
        sys.exit(1 if ok else 0)
    ok, runs, means, ns, cmeans, cns, band = verdict(a.on, a.off, a.control_on, a.control_off)
    lines = ["# W7.R3.a font attribution (webfonts on vs forced fallback)", ""]
    lines.append("| set | run | sites scored (both arms) | mean delta on-off (shape pts) |")
    lines.append("|---|---|---|---|")
    for i, (n, m) in enumerate(zip(ns, means), 1):
        lines.append(f"| unicode-range | {i} | {n} | {m:+.2f} |")
    for i, (n, m) in enumerate(zip(cns, cmeans), 1):
        lines.append(f"| control (no @font-face) | {i} | {n} | {m:+.2f} |")
    lines += ["", f"unicode-range 3-run band of the mean delta: {band[0]:+.2f} .. {band[1]:+.2f}",
              f"control max |mean delta|: {max(abs(m) for m in cmeans):.2f} (tolerance {CONTROL_TOL})",
              f"verdict: {'GREEN — split reproduced' if ok else 'RED — split NOT reproduced'}"]
    text = "\n".join(lines) + "\n"
    print(text)
    if a.out:
        open(a.out, "w", encoding="utf-8").write(text)
    sys.exit(0 if ok else 1)

if __name__ == "__main__":
    main()
