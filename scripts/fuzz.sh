#!/usr/bin/env bash
# W7.S5: continuous-fuzzing runner. Usage: scripts/fuzz.sh [SECONDS_PER_TARGET=600] [target ...]
# Runs every cargo-fuzz target in fuzz/ (all in parallel) for SECONDS_PER_TARGET each, then writes one TSV row per
# target to docs/sprint/w7/fuzz-results.tsv: target, seconds, execs, crashes (artifacts found), exit. Nightly-capable:
# `0 3 * * * cd manuk && scripts/fuzz.sh 3600` is the whole cron entry. A crash leaves fuzz/artifacts/<t>/crash-*;
# turn each into a graph node (scripts/sprint-graph.py add ...) — findings are never silently dropped.
# Needs: cargo install cargo-fuzz; rustup toolchain install nightly.
set -u
cd "$(dirname "$0")/.."
SECS="${1:-600}"; shift || true
TARGETS=("$@"); [ ${#TARGETS[@]} -eq 0 ] && mapfile -t TARGETS < <(cd fuzz && cargo +nightly fuzz list)
OUT=docs/sprint/w7/fuzz-results.tsv
LOG=$(mktemp -d)
cd fuzz
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}" cargo +nightly fuzz build || { echo "fuzz build failed" >&2; exit 2; }
for t in "${TARGETS[@]}"; do
  mkdir -p "corpus/$t" "artifacts/$t"
  # fork mode + ignore_*: a finding is saved to artifacts/ and the target KEEPS RUNNING, so a known crash never
  # starves the rest of the budget. LeakSanitizer is off: SpiderMonkey and the process-global singletons are
  # leak-by-design until process exit, so a leak report there is noise (real memory growth is caught by -rss_limit_mb).
  ( ASAN_OPTIONS=detect_leaks=0 cargo +nightly fuzz run "$t" -- -fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 \
      -max_total_time="$SECS" -rss_limit_mb=4096 -timeout=20 -artifact_prefix="artifacts/$t/" \
      >"$LOG/$t.log" 2>&1; echo $? >"$LOG/$t.rc" ) &
done
wait
cd ..
[ -f "$OUT" ] || printf 'date\ttarget\tseconds\texecs\tcrashes\texit\tchrome_ver\n' >"$OUT"
for t in "${TARGETS[@]}"; do
  # fork mode prints "#<execs>: cov: ..." progress lines; the last one is the total for the run
  execs=$(grep -oE '^#[0-9]+' "$LOG/$t.log" | tail -1 | tr -d '#')
  crashes=$(ls fuzz/artifacts/$t 2>/dev/null | grep -cE '^(crash|oom|timeout|leak)-')
  printf '%s\t%s\t%s\t%s\t%s\t%s\tn/a (no browser)\n' "$(date -u +%F)" "$t" "$SECS" "${execs:-0}" "$crashes" "$(cat "$LOG/$t.rc")" >>"$OUT"
done
tail -n "${#TARGETS[@]}" "$OUT"
echo "logs: $LOG"
