#!/usr/bin/env python3
"""FL.H3.4 gate: docs/sprint/fl/ARTIFACTS.md must (a) have a PNG pair + eyeball row for each reference-artifact
site, and (b) carry H1 counts that equal a recomputation from docs/sprint/USABLE1-round3-scorecard.log.
Usage: python3 -I scripts/fl-h34-artifacts-check.py [--doc PATH]   (exit 0 = ok, 1 = mismatch)"""
import argparse, os, re, sys

SITES = ["h07", "h21", "h24", "h38"]
LOG = "docs/sprint/USABLE1-round3-scorecard.log"
ART = "docs/sprint/fl/artifacts"

def recompute(log, exclude):
    out = {}
    for r in ("r1", "r2", "r3"):
        c = {"usable": 0, "degraded": 0, "broken": 0, "noref": 0}
        for line in open(log):
            f = line.split()
            if len(f) < 4 or not re.fullmatch(r"h\d+", f[0]) or f[1] != r:
                continue
            if f[0] in exclude:
                continue
            c[f[3]] += 1
        s = c["usable"] + c["degraded"] + c["broken"]
        out[r] = (s, c["usable"], c["degraded"], c["broken"], c["noref"],
                  round(100 * c["usable"] / s, 1), round(100 * c["broken"] / s, 1))
    return out

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--doc", default="docs/sprint/fl/ARTIFACTS.md")
    a = ap.parse_args()
    errs = []
    for s in SITES:
        for kind in ("chrome", "manuk"):
            p = f"{ART}/{s}.{kind}.png"
            if not os.path.exists(p) or os.path.getsize(p) < 1000:
                errs.append(f"missing or empty {p}")
        if not re.search(rf"^\| {s} \|", open(a.doc).read(), re.M):
            errs.append(f"no eyeball row for {s} in {a.doc}")
    doc = open(a.doc).read()
    for label, exclude in (("all 52 (official)", set()), ("without h07 h21 h24 h38", set(SITES))):
        want = recompute(LOG, exclude)
        for r, (s, u, d, b, nr, up, bp) in want.items():
            pat = rf"^\| {re.escape(label)} \| {r} \| {s} \| {u} \| {d} \| {b} \| {nr} \| {up:.1f} \| {bp:.1f} \|$"
            if not re.search(pat, doc, re.M):
                errs.append(f"{label} {r}: doc row != log recompute (scored={s} usable={u} degraded={d} broken={b} noref={nr} usable%={up:.1f} broken%={bp:.1f})")
    for e in errs:
        print("MISMATCH", e)
    print(f"fl-h34 artifacts: {'FAIL' if errs else 'ok'} ({len(errs)} mismatches)")
    return 1 if errs else 0

if __name__ == "__main__":
    sys.exit(main())
