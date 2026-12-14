#!/usr/bin/env bash
# W7.S5: continuous-fuzzing runner. Usage: scripts/fuzz.sh [SECONDS_PER_TARGET=600] [target ...]
# Runs every cargo-fuzz target in fuzz/ (all in parallel) for SECONDS_PER_TARGET each, then writes one TSV row per
# target to docs/sprint/w7/fuzz-results.tsv: target, seconds, execs, crashes (artifacts found), exit. Nightly-capable:
# `0 3 * * * cd manuk && scripts/fuzz.sh 3600` is the whole cron entry. A crash leaves fuzz/artifacts/<t>/crash-*;
# turn each into a graph node (scripts/sprint-graph.py add ...) — findings are never silently dropped.
# Needs: cargo install cargo-fuzz; rustup toolchain install nightly.
# Env (OWNER-1213): FUZZ_JOBS = targets run at once (default: all); FUZZ_RSS_MB = libFuzzer -rss_limit_mb per target
# (default 4096). The nightly runs FUZZ_JOBS=4 FUZZ_RSS_MB=2048 inside a 10G backseat.slice scope.
# W7.S5.e.b.a.a: each target's two rows are written as soon as that target finishes (not after all of them), so a run
# that is killed half way keeps what it finished. FUZZ_ROWS_OUT=<absolute dir> also gets this run's own rows
# (results.tsv, corpus.tsv), which is how the nightly tells them from rows other runs wrote the same day.
# FUZZ_OUT_DIR=<dir> writes the two TSVs somewhere else (default docs/sprint/w7); the gate uses it.
# W7.S5.t.audio_stream.20261214.a: the crashes column counts a timeout-* file only if scripts/fuzz-replay.sh is RED on
# it (one execution inside the same 20 s unit limit). A file that replays clean was slow because of the host: it stays in
# fuzz/artifacts/<t>, is not counted, and a "timeouts-replayed" line logs how many were left out. crash-*, oom-* and
# leak-* are counted as before, and so is a timeout that cannot be replayed.
set -u
cd "$(dirname "$0")/.."
SECS="${1:-600}"; shift || true
TARGETS=("$@"); [ ${#TARGETS[@]} -eq 0 ] && mapfile -t TARGETS < <(cd fuzz && cargo +nightly fuzz list)
OUT_DIR="${FUZZ_OUT_DIR:-docs/sprint/w7}"
mkdir -p "$OUT_DIR"; OUT_DIR=$(cd "$OUT_DIR" && pwd)
OUT="$OUT_DIR/fuzz-results.tsv"
LOG=$(mktemp -d)
JOBS="${FUZZ_JOBS:-0}"; RSS_MB="${FUZZ_RSS_MB:-4096}"
# W7.S5.a.a: the crashes column counts only artifacts written by THIS run (files newer than this marker), not every
# artifact ever kept in fuzz/artifacts/<t> (483 pre-fix css_parse files made a clean post-fix run read crashes=483).
touch "$LOG/run-start"
PIN="${MANUK_CHROME_PIN:-unset}"   # every measurement row carries chrome_ver (no browser here, but the pin is recorded)
CORPUS_OUT="$OUT_DIR/fuzz-corpus.tsv"
ROWS="${FUZZ_ROWS_OUT:-$LOG/rows}"; mkdir -p "$ROWS"
cd fuzz
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}" cargo +nightly fuzz build || { echo "fuzz build failed" >&2; exit 2; }
[ -f "$OUT" ] || printf 'date\ttarget\tseconds\texecs\tcrashes\texit\tchrome_ver\n' >"$OUT"
[ -f "$CORPUS_OUT" ] || printf 'date\ttarget\tcorpus_files\tcorpus_bytes\tseed_files\n' >"$CORPUS_OUT"

# row_out <target> <exit>: one corpus row and one result row, appended the moment the target is done
row_out() {
  local t=$1 rc=$2 cf cb sf execs crashes crow rrow f timeouts=0 clean=0
  # corpus growth, sampled after each run (W7.S5.e gate reads it): files and bytes under fuzz/corpus/<t>
  cf=$(find "corpus/$t" -type f 2>/dev/null | wc -l); cb=$(cat "corpus/$t"/* 2>/dev/null | wc -c)
  sf=$(ls "seeds/$t" 2>/dev/null | wc -l)
  crow=$(printf '%s\t%s\t%s\t%s\t%s' "$(date -u +%F)" "$t" "$cf" "$cb" "$sf")
  printf '%s\n' "$crow" >>"$CORPUS_OUT"; printf '%s\n' "$crow" >>"$ROWS/corpus.tsv"
  printf 'corpus-row\t%s\n' "$crow"
  # fork mode prints "#<execs>: cov: ..." progress lines; the last one is the total for the run
  execs=$(grep -oE '^#[0-9]+' "$LOG/$t.log" | tail -1 | tr -d '#')
  crashes=0
  while IFS= read -r f; do
    case ${f##*/} in
      timeout-*)
        timeouts=$((timeouts + 1))
        if RUNS=1 LIMIT=20 FUZZ_RSS_MB="$RSS_MB" ../scripts/fuzz-replay.sh "$t" "$f" </dev/null >>"$LOG/$t.replay.log" 2>&1
        then clean=$((clean + 1)); continue; fi ;;
    esac
    crashes=$((crashes + 1))
  done < <(find "artifacts/$t" -maxdepth 1 -type f -newer "$LOG/run-start" 2>/dev/null | grep -E '/(crash|oom|timeout|leak)-[^/]*$')
  [ "$timeouts" -eq 0 ] || printf 'timeouts-replayed\t%s\t%s new, %s replayed clean and not counted (files kept)\n' "$t" "$timeouts" "$clean"
  rrow=$(printf '%s\t%s\t%s\t%s\t%s\t%s\tchrome_ver=%s' "$(date -u +%F)" "$t" "$SECS" "${execs:-0}" "$crashes" "$rc" "$PIN")
  printf '%s\n' "$rrow" >>"$OUT"; printf '%s\n' "$rrow" >>"$ROWS/results.tsv"
  printf '%s\n' "$rrow"
}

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
  # W7.WIP.1.a.a.c: media_audio is held to 4 KiB inputs (its seeds are all smaller); a decoder run over a long
  # input costs milliseconds under ASan, and libFuzzer would otherwise take its limit from the largest corpus file.
  lim=(); [ "$t" = media_audio ] && lim=(-max_len=4096)
  ( ASAN_OPTIONS=detect_leaks=0 cargo +nightly fuzz run "$t" -- -fork=1 ${lim[@]+"${lim[@]}"} -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 \
      -max_total_time="$SECS" -rss_limit_mb="$RSS_MB" -timeout=20 -artifact_prefix="artifacts/$t/" \
      >"$LOG/$t.log" 2>&1; row_out "$t" $? ) &
done
wait
echo "logs: $LOG"
