#!/usr/bin/env python3
"""W7.S5.t.html5_fork.20261211: bucket html5_fork artifacts by first fork-vs-upstream difference.

Usage: scripts/h5fork-bucket.py DIR [--bin PATH]     (build first: cd fuzz && cargo +nightly fuzz build html5_fork)

Each file is replayed twice: with FORK_STRICT_ERRORS=1 (byte-exact; the panic message carries both dumps, which give
the first difference) and as the nightly runs it (named tolerance rules applied). Exit 0 only if every file lands in a
tolerated bucket: the buckets sum to the file count, and no file fails as the nightly runs it.
"""
import argparse, collections, concurrent.futures as cf, os, re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "fuzz/target/x86_64-unknown-linux-gnu/release/html5_fork"
PANIC = re.compile(r'^\s*left: "((?:[^"\\]|\\.)*)"\r?\n\s*right: "((?:[^"\\]|\\.)*)"', re.M | re.S)


def unquote(s):
    """Rust `{:?}` string -> the string."""
    named = {"n": "\n", "t": "\t", "r": "\r", "0": "\0"}
    return re.sub(r"\\(u\{([0-9a-fA-F]+)\}|.)",
                  lambda m: chr(int(m[2], 16)) if m[2] else named.get(m[1], m[1]), s, flags=re.S)


def replay(binary, path, strict, scratch):
    env = dict(os.environ, ASAN_OPTIONS="detect_leaks=0")
    env.pop("FORK_STRICT_ERRORS", None)
    if strict:
        env["FORK_STRICT_ERRORS"] = "1"
    p = subprocess.run([binary, path, "-rss_limit_mb=2048", f"-artifact_prefix={scratch}/"],
                       capture_output=True, env=env, timeout=300)
    return p.returncode, p.stderr.decode("utf-8", "replace")


def split(dump):
    """(tree lines + quirks line, error lines)."""
    lines = dump.split("\n")
    q = max(i for i, l in enumerate(lines) if l.startswith("qNoQuirks") or l.startswith("qQuirks")
            or l.startswith("qLimitedQuirks"))
    return lines[: q + 1], [l for l in lines[q + 1:] if l]


def signature(err):
    m = PANIC.search(err)
    if not m:
        return "other abort: " + (err.strip().splitlines() or ["?"])[-1][:200]
    (tl, el), (tr, er) = split(unquote(m[1])), split(unquote(m[2]))
    if tl != tr:
        i = next((i for i, (a, b) in enumerate(zip(tl, tr)) if a != b), min(len(tl), len(tr)))
        return f"TREE differs: upstream {tl[i:i + 1]!r} fork {tr[i:i + 1]!r}"
    dedup = lambda x: [e for i, e in enumerate(x) if i == 0 or e != x[i - 1]]
    if dedup(el) != dedup(er):
        return "ERROR SEQUENCE differs"
    a, b = collections.Counter(el), collections.Counter(er)
    keys = sorted(k for k in set(a) | set(b) if a[k] != b[k])
    side = sorted({"fork" if b[k] > a[k] else "upstream" for k in keys})
    return f"repeat count only: {' & '.join(k[1:] for k in keys)} (more in {'+'.join(side)})"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--bin", default=str(BIN))
    args = ap.parse_args()
    files = sorted(str(p) for p in Path(args.dir).iterdir() if p.is_file())
    if not files or not os.access(args.bin, os.X_OK):
        sys.exit(f"nothing to do: {len(files)} files, binary {args.bin}")
    with tempfile.TemporaryDirectory() as scratch:
        def one(f):
            rc_strict, err = replay(args.bin, f, True, scratch)
            rc, _ = replay(args.bin, f, False, scratch)
            return f, rc != 0, signature(err) if rc_strict else "no difference"
        with cf.ThreadPoolExecutor(6) as ex:
            res = list(ex.map(one, files))
    buckets = collections.defaultdict(list)
    for f, failing, sig in res:
        buckets[(failing, sig)].append(f)
    for (failing, sig), fs in sorted(buckets.items(), key=lambda kv: -len(kv[1])):
        example = min(fs, key=lambda f: (os.path.getsize(f), f))
        print(f"{len(fs):6d}  {'UNTOLERATED' if failing else 'tolerated'}  {sig}  e.g. {os.path.basename(example)}")
    bad = sum(failing for _, failing, _ in res)
    total = sum(map(len, buckets.values()))
    print(f"files={len(files)} bucketed={total} untolerated={bad}")
    sys.exit(0 if total == len(files) and bad == 0 else 1)


if __name__ == "__main__":
    main()
