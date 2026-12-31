#!/usr/bin/env python3
"""FL.J1.d.c gate: every intrinsic area's test262 pass count is up against a baseline results file.
usage: area-gate.py <baseline.txt> <new.txt>   exit 1 if any area is not strictly up."""
import sys
AREAS = "Object Function Array String Number Math JSON Error NativeErrors".split()

def passes(path):
    n = dict.fromkeys(AREAS, 0)
    for line in open(path):
        state, rest = line.rstrip("\n").split(" ", 1)
        parts = rest.split(" :: ")[0].split("/")
        if state == "PASS" and parts[1] == "built-ins" and parts[2] in n:
            n[parts[2]] += 1
    return n

base, new = passes(sys.argv[1]), passes(sys.argv[2])
bad = [a for a in AREAS if new[a] <= base[a]]
for a in AREAS:
    print("%-13s %5d -> %5d%s" % (a, base[a], new[a], "  NOT UP" if a in bad else ""))
sys.exit(1 if bad else 0)
