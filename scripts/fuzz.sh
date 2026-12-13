#!/usr/bin/env bash
# W7.S5: continuous-fuzzing runner. Usage: scripts/fuzz.sh [SECONDS_PER_TARGET=600] [target ...]
# Runs every cargo-fuzz target in fuzz/ (all in parallel) for SECONDS_PER_TARGET each, then writes one TSV row per
# target to docs/sprint/w7/fuzz-results.tsv: target, seconds, execs, crashes (artifacts found), exit. Nightly-capable:
# `0 3 * * * cd manuk && scripts/fuzz.sh 3600` is the whole cron entry. A crash leaves fuzz/artifacts/<t>/crash-*;
# turn each into a graph node (scripts/sprint-graph.py add ...) — findings are never silently dropped.
# Needs: cargo install cargo-fuzz; rustup toolchain install nightly.
# Env (OWNER-1213): FUZZ_JOBS = targets run at once (default: all); FUZZ_RSS_MB = libFuzzer -rss_limit_mb per target
# (default 4096). The nightly runs FUZZ_JOBS=4 FUZZ_RSS_MB=2048 inside a 10G backseat.slice scope.
set -u
cd "$(dirname "$0")/.."
SECS="${1:-600}"; shift || true
TARGETS=("$@"); [ ${#TARGETS[@]} -eq 0 ] && mapfile -t TARGETS < <(cd fuzz && cargo +nightly fuzz list)
OUT=docs/sprint/w7/fuzz-results.tsv
LOG=$(mktemp -d)
JOBS="${FUZZ_JOBS:-0}"; RSS_MB="${FUZZ_RSS_MB:-4096}"
# W7.S5.a.a: the crashes column counts only artifacts written by THIS run (files newer than this marker), not every
# artifact ever kept in fuzz/artifacts/<t> (483 pre-fix css_parse files made a clean post-fix run read crashes=483).
touch "$LOG/run-start"
cd fuzz
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}" cargo +nightly fuzz build || { echo "fuzz build failed" >&2; exit 2; }
for t in "${TARGETS[@]}"; do
  mkdir -p "corpus/$t" "artifacts/$t"
  # committed seed set (fuzz/seeds/<t>/, W7.S5.e): copied in once, never overwritten, so the run starts from real
  # HTML/CSS/image/media/JSON inputs instead of cold bytes. libFuzzer keeps growing corpus/$t from there.
  if [ -d "seeds/$t" ]; then cp -n "seeds/$t/"* "corpus/$t/" 2>/dev/null || true; fi
  # fork mode + ignore_*: a finding is saved to artifacts/ and the target KEEPS RUNNING, so a known crash never
  # starves the rest of the budget. LeakSanitizer is off: SpiderMonkey and the process-global singletons are
  # leak-by-design until process exit, so a leak report there is noise (real memory growth is caught by -rss_limit_mb).
  # bounded parallelism: wait for a slot when FUZZ_JOBS targets are already running
  if [ "$JOBS" -gt 0 ]; then while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done; fi
  ( ASAN_OPTIONS=detect_leaks=0 cargo +nightly fuzz run "$t" -- -fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 \
      -max_total_time="$SECS" -rss_limit_mb="$RSS_MB" -timeout=20 -artifact_prefix="artifacts/$t/" \
      >"$LOG/$t.log" 2>&1; echo $? >"$LOG/$t.rc" ) &
done
wait
cd ..
[ -f "$OUT" ] || printf 'date\ttarget\tseconds\texecs\tcrashes\texit\tchrome_ver\n' >"$OUT"
PIN="${MANUK_CHROME_PIN:-unset}"   # every measurement row carries chrome_ver (no browser here, but the pin is recorded)
[ -f docs/sprint/w7/fuzz-corpus.tsv ] || printf 'date\ttarget\tcorpus_files\tcorpus_bytes\tseed_files\n' >docs/sprint/w7/fuzz-corpus.tsv
for t in "${TARGETS[@]}"; do
  # corpus growth, sampled after each run (W7.S5.e gate reads it): files and bytes under fuzz/corpus/<t>
  cf=$(find "fuzz/corpus/$t" -type f 2>/dev/null | wc -l); cb=$(cat "fuzz/corpus/$t"/* 2>/dev/null | wc -c)
  sf=$(ls "fuzz/seeds/$t" 2>/dev/null | wc -l)
  printf '%s\t%s\t%s\t%s\t%s\n' "$(date -u +%F)" "$t" "$cf" "$cb" "$sf" | tee -a docs/sprint/w7/fuzz-corpus.tsv | sed 's/^/corpus-row\t/'

  # fork mode prints "#<execs>: cov: ..." progress lines; the last one is the total for the run
  execs=$(grep -oE '^#[0-9]+' "$LOG/$t.log" | tail -1 | tr -d '#')
  crashes=$(find "fuzz/artifacts/$t" -maxdepth 1 -type f -newer "$LOG/run-start" 2>/dev/null \
    | grep -cE '/(crash|oom|timeout|leak)-[^/]*$')
  printf '%s\t%s\t%s\t%s\t%s\t%s\tchrome_ver=%s\n' "$(date -u +%F)" "$t" "$SECS" "${execs:-0}" "$crashes" "$(cat "$LOG/$t.rc")" "$PIN" >>"$OUT"
done
tail -n "${#TARGETS[@]}" "$OUT"
echo "logs: $LOG"
