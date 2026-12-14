#!/usr/bin/env bash
# W7.S5.t.audio_stream.20261214.a gate: runs the REAL scripts/fuzz.sh on the audio_stream target, four times.
#   A  clean target, a harmless timeout-* file planted during the run  -> crashes = 0, 1 logged as not counted
#   A' same, against a copy of fuzz.sh that never leaves a timeout out -> crashes = 1 (the old behaviour: A can go red)
#   B  target with a planted 30 s sleep on inputs starting PLANTEDHANG -> crashes >= 1
#   B' same, against a copy that leaves EVERY timeout out              -> crashes = 0 (B can go red)
# Rows go to a temp dir (FUZZ_OUT_DIR), never to docs/sprint/w7. The sleep is planted in the fuzz target source and
# removed again; every artifact this gate creates is moved out of fuzz/artifacts, and the target is rebuilt clean.
# Do not run it while a fuzz run is using audio_stream. Takes a few minutes.  exit 0 = all four hold
set -u
cd "$(dirname "$0")/.."
t=audio_stream
src=fuzz/fuzz_targets/$t.rs art=fuzz/artifacts/$t seed=fuzz/corpus/$t/gate-planted-hang
T=$(mktemp -d); mkdir -p "$art" "fuzz/corpus/$t" "$T/moved"
cp "$src" "$T/target.rs.orig"; touch "$T/gate-start"
fails=0; dirty=0

sweep() { find "$art" -maxdepth 1 -type f -newer "$T/gate-start" -exec mv -t "$T/moved" {} +; rm -f "$seed"; }
restore() {
  sweep; rm -f scripts/.fuzz-gate-mutant-{old,all}.sh
  if [ "$dirty" = 1 ]; then
    cp "$T/target.rs.orig" "$src"
    (cd fuzz && cargo +nightly fuzz build $t >/dev/null 2>&1) || echo "WARNING: clean rebuild of $t failed" >&2
  fi
}
trap restore EXIT

# the two mutants are one-line edits of the script under test; each must really differ from it
match='        then clean=$((clean + 1)); continue; fi ;;'
sed 's/then clean=\$((clean + 1)); continue; fi ;;/then :; fi ;;/' scripts/fuzz.sh >scripts/.fuzz-gate-mutant-old.sh
sed 's/        if RUNS=1 LIMIT=20 .*/        if true/' scripts/fuzz.sh >scripts/.fuzz-gate-mutant-all.sh
grep -qF "$match" scripts/fuzz.sh || { echo "gate: fuzz.sh no longer has the line the mutants edit" >&2; exit 2; }
for m in old all; do cmp -s scripts/fuzz.sh scripts/.fuzz-gate-mutant-$m.sh && { echo "gate: mutant $m is a no-op" >&2; exit 2; }; done

run() {  # $1 label, $2 script, $3 seconds, $4 "plant" to drop a harmless timeout-* file in mid-run
  sweep
  [ "${5:-}" = hang ] && printf 'PLANTEDHANG' >"$seed"
  if [ "${4:-}" = plant ]; then ( sleep 5; cp "fuzz/seeds/$t/$(ls fuzz/seeds/$t | head -1)" "$art/timeout-gate-planted" ) & fi
  FUZZ_OUT_DIR="$T/$1" bash "$2" "$3" $t >"$T/$1.log" 2>&1
  wait
  crashes=$(awk -F'\t' -v t=$t '$2==t{v=$5} END{print v}' "$T/$1/fuzz-results.tsv" 2>/dev/null)
  echo "  [$1] crashes=${crashes:-none}  $(grep '^timeouts-replayed' "$T/$1.log" | tr '\t' ' ')"
}
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; fails=$((fails + 1)); fi; }

run A scripts/fuzz.sh 30 plant
check "A: a timeout that replays clean is not counted" '[ "${crashes:-x}" = 0 ]'
check "A: the left-out file is logged" 'grep -qP "^timeouts-replayed\t$t\t1 new, 1 replayed clean" "$T/A.log"'
check "A: the file is kept" '[ -f "$art/timeout-gate-planted" ]'
run A-mutant scripts/.fuzz-gate-mutant-old.sh 30 plant
check "A': without the change the same file is counted" '[ "${crashes:-x}" = 1 ]'

dirty=1
sed -i 's/^fuzz_target!(|data: &\[u8\]| {$/&\n    if data.starts_with(b"PLANTEDHANG") {\n        std::thread::sleep(std::time::Duration::from_secs(30));\n    }/' "$src"
grep -q PLANTEDHANG "$src" || { echo "gate: could not plant the sleep" >&2; exit 2; }
run B scripts/fuzz.sh 60 - hang
check "B: a real hang is still counted" '[ "${crashes:-0}" -ge 1 ]'
run B-mutant scripts/.fuzz-gate-mutant-all.sh 60 - hang
check "B': a filter that drops every timeout would be caught" '[ "${crashes:-x}" = 0 ]'

echo "failures: $fails   (logs and moved artifacts: $T)"
[ "$fails" -eq 0 ]
