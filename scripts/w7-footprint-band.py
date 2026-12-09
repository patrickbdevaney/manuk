#!/usr/bin/env python3
"""W7.A0.a.a gate: is a w4e0-footprint summary.tsv within 2x of the 2026-10-31 band?
Usage: python3 -I scripts/w7-footprint-band.py <summary.tsv> | --selftest
Band (FOOTPRINT.md, 2026-10-31): manuk-fork N=10 fork 36-43 ms, per page 7.0 MB; cold 56 ms."""
import sys
BAND = {"fork_ms": 43.0, "fork_mb": 7.0, "cold_ms": 56.0}  # upper edges of the Oct band
FACTOR = 2.0

def parse(text):
    out = {}
    for line in text.splitlines():
        c = line.split("\t")
        if len(c) < 5: continue
        hi = lambda s: float(s.replace("MB/page", "").replace("MB", "").replace("ms", "").split("-")[-1].strip())
        if c[0] == "fork" and c[1] == "manuk-fork" and c[2] == "10": out["fork_ms"] = hi(c[3])
        if c[0] == "pages" and c[1] == "manuk-fork" and c[2] == "10": out["fork_mb"] = hi(c[4])
        if c[0] == "cold" and c[1] == "manuk-proc": out["cold_ms"] = hi(c[3])
    return out

def check(text):
    got = parse(text)
    bad = [k for k in BAND if k not in got or got[k] > FACTOR * BAND[k]]
    return got, bad

if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]:
        regressed = ("fork\tmanuk-fork\t10\t1600-2300 ms\t-\t-\nfork\tx\n"
                     "pages\tmanuk-fork\t10\t4000MB total\t386-404MB/page\t-\ncold\tmanuk-proc\t1\t1900-2000 ms\t-\t-\n")
        _, bad = check(regressed)
        assert set(bad) == set(BAND), bad
        print("selftest OK: the Oct->HEAD regression numbers go RED on", sorted(bad)); sys.exit(0)
    got, bad = check(open(sys.argv[1]).read())
    print(got, "RED " + ",".join(bad) if bad else "GREEN")
    sys.exit(1 if bad else 0)
