#!/usr/bin/env python3
"""Classify every file of a git-ignored fuzz corpus by whether a COMMITTED source regenerates it.

A corpus file counts as reproducible only if some committed seed under fuzz/seeds/<target>/ is
byte-identical to it: scripts/fuzz.sh copies those seeds into fuzz/corpus/<target> with `cp -n`, so
that copy is what a clean checkout regenerates. Every other file was grown by libFuzzer mutation
from the seeds; no committed source reproduces its bytes, so it is marked NOT_REPRODUCIBLE.

Also checks that each 40-hex corpus name equals sha1(content) (libFuzzer's naming rule).

Usage: python3 -I scripts/corpus-repro.py [--target html_parse] [--corpus DIR] [--seeds DIR] [--out FILE]
Exit 0 always; the verdict is in the output file's summary lines.
"""
import argparse
import hashlib
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HEX40 = re.compile(r"^[0-9a-f]{40}$")


def sha1(data: bytes) -> str:
    return hashlib.sha1(data).hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default="html_parse")
    ap.add_argument("--corpus", default=None)
    ap.add_argument("--seeds", default=None)
    ap.add_argument("--out", default=None)
    ap.add_argument("--chrome-ver", default=os.environ.get("MANUK_CHROME_PIN", "unset"))
    a = ap.parse_args()
    corpus = a.corpus or os.path.join(ROOT, "fuzz", "corpus", a.target)
    seeds = a.seeds or os.path.join(ROOT, "fuzz", "seeds", a.target)

    seed_by_hash = {}
    seed_names = sorted(f for f in os.listdir(seeds) if os.path.isfile(os.path.join(seeds, f)))
    for f in seed_names:
        with open(os.path.join(seeds, f), "rb") as fh:
            seed_by_hash.setdefault(sha1(fh.read()), f)

    names = sorted(f for f in os.listdir(corpus) if os.path.isfile(os.path.join(corpus, f)))
    rows = []
    counts = {"REPRODUCIBLE": 0, "NOT_REPRODUCIBLE": 0}
    name_mismatch = 0
    total_bytes = 0
    for f in names:
        with open(os.path.join(corpus, f), "rb") as fh:
            data = fh.read()
        h = sha1(data)
        total_bytes += len(data)
        name_ok = "n/a" if not HEX40.match(f) else ("ok" if f == h else "MISMATCH")
        if name_ok == "MISMATCH":
            name_mismatch += 1
        if h in seed_by_hash:
            status, src = "REPRODUCIBLE", f"fuzz/seeds/{a.target}/{seed_by_hash[h]}"
        else:
            status, src = "NOT_REPRODUCIBLE", "-"
        counts[status] += 1
        rows.append((f, len(data), h, name_ok, status, src))

    lines = [
        f"# corpus-repro target={a.target} chrome_ver={a.chrome_ver}",
        f"# corpus_dir={os.path.relpath(corpus, ROOT)} seeds_dir={os.path.relpath(seeds, ROOT)}",
        f"# corpus_files={len(names)} apparent_bytes={total_bytes} committed_seeds={len(seed_names)}",
        f"# REPRODUCIBLE={counts['REPRODUCIBLE']} NOT_REPRODUCIBLE={counts['NOT_REPRODUCIBLE']}",
        f"# name_sha1_mismatch={name_mismatch}",
        "# file\tbytes\tsha1\tname_is_sha1\tstatus\tcommitted_source",
    ]
    lines += ["\t".join(str(x) for x in r) for r in rows]
    text = "\n".join(lines) + "\n"
    if a.out:
        with open(a.out, "w") as fh:
            fh.write(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
