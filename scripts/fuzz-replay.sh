#!/usr/bin/env bash
# W7.S5.e.a: replay committed fuzz repros (docs/sprint/w7/fuzz-repros/<target>/*) through the built fuzz target.
# Usage: scripts/fuzz-replay.sh <target>   (FORK_STRICT_ERRORS=1 for html5_fork proves the repros are real divergences)
#        scripts/fuzz-replay.sh <target> <file>...   (W7.S5.t.audio_stream.20261214: triage of nightly artifacts)
# With files, each is executed RUNS times (default 100) by the ALREADY BUILT target and must finish inside LIMIT seconds
# (default 20, the nightly's per-unit -timeout). RED (exit 1) on a crash or an overrun, exit 2 if nothing could be run.
# A timeout-* or slow-unit-* file that is GREEN here was slow because of the host, not because of its bytes.
set -u
if [ $# -gt 1 ]; then
  t=$1; shift
  bin="$(dirname "$0")/../fuzz/target/x86_64-unknown-linux-gnu/release/$t"
  [ -x "$bin" ] || { echo "no binary $bin: (cd fuzz && cargo +nightly fuzz build $t)" >&2; exit 2; }
  red=0
  for f in "$@"; do
    [ -f "$f" ] || { echo "missing: $f" >&2; exit 2; }
    start=$(date +%s%N)
    ASAN_OPTIONS=detect_leaks=0 timeout "${LIMIT:-20}" "$bin" -runs="${RUNS:-100}" -rss_limit_mb="${FUZZ_RSS_MB:-2048}" "$f" >/dev/null 2>&1
    rc=$?
    ms=$(( ($(date +%s%N) - start) / 1000000 ))
    v=GREEN; [ "$rc" -eq 0 ] || { v=RED; red=1; }
    printf '%s\trc=%s\t%sms/%s runs\t%s\n' "$v" "$rc" "$ms" "${RUNS:-100}" "$(basename "$f")"
  done
  exit $red
fi
cd "$(dirname "$0")/../fuzz"
t="${1:?target}"
cargo +nightly fuzz build "$t" >/dev/null 2>&1 || { echo "build failed" >&2; exit 2; }
B=target/x86_64-unknown-linux-gnu/release/$t; bad=0; n=0
for f in ../docs/sprint/w7/fuzz-repros/$t/*; do n=$((n+1)); ASAN_OPTIONS=detect_leaks=0 "$B" "$f" >/dev/null 2>&1 || { echo "FAIL $f"; bad=$((bad+1)); }; done
echo "$t: $n repros, $bad failing"; [ "$bad" -eq 0 ]
