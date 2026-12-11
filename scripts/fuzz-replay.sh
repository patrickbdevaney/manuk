#!/usr/bin/env bash
# W7.S5.e.a: replay committed fuzz repros (docs/sprint/w7/fuzz-repros/<target>/*) through the built fuzz target.
# Usage: scripts/fuzz-replay.sh <target>   (FORK_STRICT_ERRORS=1 for html5_fork proves the repros are real divergences)
set -u
cd "$(dirname "$0")/../fuzz"
t="${1:?target}"
cargo +nightly fuzz build "$t" >/dev/null 2>&1 || { echo "build failed" >&2; exit 2; }
B=target/x86_64-unknown-linux-gnu/release/$t; bad=0; n=0
for f in ../docs/sprint/w7/fuzz-repros/$t/*; do n=$((n+1)); ASAN_OPTIONS=detect_leaks=0 "$B" "$f" >/dev/null 2>&1 || { echo "FAIL $f"; bad=$((bad+1)); }; done
echo "$t: $n repros, $bad failing"; [ "$bad" -eq 0 ]
