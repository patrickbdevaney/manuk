#!/usr/bin/env python3
"""Gate for USABLE.0.a.b.b.a.a.a.a.a.a: share of the CSSOM insertRule path
(`__splitRules` + `asArray` as innermost frame) in twitch's two generic
event-loop owners (task `p1.onmessage`, microtask `n5()`).

Usage: python3 -I scripts/twitch-rule-share.py [--max PCT] <run dir>...
Each run dir holds net.tsv from
  MANUK_JS_SAMPLE=1 MANUK_NET_TRACE=<d>/net.tsv manuk render https://www.twitch.tv/ ...
Exit 1 (RED) if any owner's share >= PCT (default 20) or an owner has no samples.
"""
import collections
import sys

HOT = ("__splitRules", "asArray")


def owner_key(owner):
    if "p1.onmessage" in owner:
        return "task p1.onmessage"
    if "n5()" in owner:
        return "micro n5"
    return None


def shares(path):
    tot, hit = collections.Counter(), collections.Counter()
    with open(path, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            f = line.rstrip("\n").split("\t")
            if len(f) < 7 or f[1] != "js_stack" or not f[2].isdigit():
                continue
            key = owner_key(f[5])
            if key is None:
                continue
            n = int(f[2])
            inner = f[6].split(" < ")[0].split("@")[0]
            tot[key] += n
            if inner.endswith(HOT):
                hit[key] += n
    return tot, hit


def main(argv):
    limit = 20.0
    if argv[:1] == ["--max"]:
        limit, argv = float(argv[1]), argv[2:]
    if not argv:
        print(__doc__)
        return 2
    red = []
    for run in argv:
        tot, hit = shares(run.rstrip("/") + "/net.tsv")
        for key in ("task p1.onmessage", "micro n5"):
            if not tot[key]:
                red.append(f"{run}: no samples for {key}")
                print(f"{run}\t{key}\t0/0")
                continue
            pct = 100.0 * hit[key] / tot[key]
            print(f"{run}\t{key}\t{hit[key]}/{tot[key]}\t{pct:.1f}%")
            if pct >= limit:
                red.append(f"{run}: {key} {pct:.1f}% >= {limit:g}%")
    if red:
        print("GATE RED:\n  " + "\n  ".join(red))
        return 1
    print(f"GATE GREEN: __splitRules+asArray < {limit:g}% of both owners in every run")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
