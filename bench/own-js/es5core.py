#!/usr/bin/env python3
"""FL.J1.1: the ES5-core slice of a t262.py results file. ES5-core = test files whose frontmatter has an `es5id:`
key: upstream's own label for a test written against ES5, so the list is not chosen by what ownjs passes.
usage: python3 -I bench/own-js/es5core.py --root <test262> --results FILE --out FILE [--require-all]
Writes one `PASS|FAIL|... path [:: error]` line per slice file (header carries the counts). With --require-all,
exits 1 unless every file in the slice passes. Exits 1 on an empty slice."""
import argparse, collections, os, re, sys

def is_es5(root, rel):
    src = open(os.path.join(root, rel), encoding="utf-8", errors="replace").read()
    m = re.search(r"/\*---(.*?)---\*/", src, re.S)
    return bool(m and re.search(r"^es5id:", m.group(1), re.M))

def main():
    ap = argparse.ArgumentParser()
    for n in ("--root", "--results", "--out"): ap.add_argument(n, required=True)
    ap.add_argument("--require-all", action="store_true")
    a = ap.parse_args()
    rows, c = [], collections.Counter()
    for line in open(a.results, encoding="utf-8"):
        status, rest = line.rstrip("\n").split(" ", 1)
        if is_es5(a.root, rest.split(" :: ")[0]):
            rows.append(line.rstrip("\n")); c[status] += 1
    total = sum(c.values())
    head = "# ES5-core (es5id) slice: files=%d pass=%d fail=%d panic=%d skip=%d" % (total, c["PASS"], c["FAIL"], c["PANIC"], c["SKIP"])
    open(a.out, "w", encoding="utf-8").write("\n".join([head] + rows) + "\n")
    print(head)
    sys.exit(1 if total == 0 or (a.require_all and c["PASS"] != total) else 0)
main()
