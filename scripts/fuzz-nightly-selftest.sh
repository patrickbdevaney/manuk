#!/usr/bin/env bash
# W7.S5.e.b.a.a: end-to-end check that the nightly fuzz run keeps its rows. Runs the REAL nightly script
# (.git/observer/fuzz-nightly.sh, or $NIGHTLY) and the REAL scripts/fuzz.sh (or $FUZZSH) in a throwaway repo with a
# throwaway bare remote; only `cargo` is stubbed. Needs a systemd user session with backseat.slice. No network.
# Usage: scripts/fuzz-nightly-selftest.sh      exit 0 = all cases hold
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
NIGHTLY=${NIGHTLY:-$ROOT/.git/observer/fuzz-nightly.sh}
FUZZSH=${FUZZSH:-$ROOT/scripts/fuzz.sh}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fails=0
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; fails=$((fails + 1)); fi; }

setup() {  # $1 case name: fresh repo W, bare remote, fake HOME, one agent row of today already committed
  W=$T/$1/repo H=$T/$1/home d=$(date -u +%F)
  mkdir -p "$W/scripts" "$W/docs/sprint/w7" "$W/fuzz/fuzz_targets" "$H/.cargo/bin" "$H/.local/share/backseat"
  cp "$FUZZSH" "$W/scripts/fuzz.sh"; cp "$ROOT/scripts/sprint-graph.py" "$W/scripts/"
  cp "$ROOT/docs/sprint/CHROME_PIN" "$ROOT/docs/sprint/GRAPH.tsv" "$W/docs/sprint/"
  touch "$W"/fuzz/fuzz_targets/{aaa,hog,zzz}.rs
  R=$W/docs/sprint/w7/fuzz-results.tsv
  printf 'date\ttarget\tseconds\texecs\tcrashes\texit\tchrome_ver\n%s\tagentrow\t600\t1\t0\t0\tchrome_ver=x\n' "$d" >"$R"
  printf 'date\ttarget\tcorpus_files\tcorpus_bytes\tseed_files\n' >"$W/docs/sprint/w7/fuzz-corpus.tsv"
  echo 99 >"$H/.local/share/backseat/budget"
  cat >"$H/.cargo/bin/cargo" <<'STUB'
#!/bin/bash
# stub: cargo +nightly fuzz list|build|run <target>
case "$3" in
  list) printf 'aaa\nhog\nzzz\n' ;;
  build) echo "$CARGO_BUILD_JOBS" >>"$STUBLOG.build"; [ "$STUB" != nobuild ] ;;
  run)
    [ "$STUB" = oom ] && [ "$4" = hog ] && exec python3 -I -c 'x = b"x" * (2 << 30)'
    echo "$@" >>"$STUBLOG.run"; echo "$CARGO_BUILD_JOBS" >>"$STUBLOG.build"
    cat "/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/memory.max" >"$STUBLOG.mem" 2>/dev/null
    [ "$STUB" = checkout ] && [ "$4" = zzz ] && git -C .. checkout -q -- .
    echo '#1234: cov: 1' ;;
esac
STUB
  chmod +x "$H/.cargo/bin/cargo"
  git init -q --bare "$T/$1/remote.git"
  git -C "$W" init -q -b main
  git -C "$W" config user.name selftest; git -C "$W" config user.email selftest@localhost
  git -C "$W" add -A; git -C "$W" commit -qm base
  git -C "$W" remote add origin "$T/$1/remote.git"; git -C "$W" push -q origin main
  mkdir -p "$W/.git/observer"; echo "W7.S5.e.b.a.a TODO" >"$W/.git/observer/fuzz-wake.list"
}

night() {  # $1 stub mode; $LOWMIN = FUZZ_LOW_MIN_BUDGET_GB (default 8)
  HOME=$H MANUK_DIR=$W STUB=$1 STUBLOG=$T/stub FUZZ_JOBS=1 FUZZ_SCOPE_MAX=200M FUZZ_SCOPE_HIGH=infinity FUZZ_RETRY_SECS=0 \
    FUZZ_WAIT_MIN=0 FUZZ_LOW_MIN_BUDGET_GB=${LOWMIN:-8} FUZZ_MIN_BUDGET_GB=14 XDG_RUNTIME_DIR=/run/user/$(id -u) bash "$NIGHTLY" >/dev/null 2>&1
  LOG=$W/.git/observer/fuzz-nightly.log
}
# this run's three result rows are in the pushed commit (read from the remote, not the work tree)
remote_has_all() { for t in aaa hog zzz; do git -C "$T/$1/remote.git" show main:docs/sprint/w7/fuzz-results.tsv | grep -q "	$t	" || return 1; done; }
survives_checkout() { git -C "$W" checkout -q -- . && [ "$(grep -cE '	(aaa|hog|zzz)	' "$R")" = 3 ]; }

echo "case clean: an ordinary night"
setup clean; night ok
check "3 rows committed and pushed" "remote_has_all clean"
check "rows survive git checkout -- ." survives_checkout
check "wake list applied" "[ ! -e '$W/.git/observer/fuzz-wake.list' ]"

echo "case oom: one target is OOM-killed inside the scope"
setup oom; night oom
check "run ends rc=0, not killed whole" "grep -q 'end rc=0' '$LOG'"
check "all 3 targets have a committed row" "remote_has_all oom"
check "the killed target's row says so" "grep -qE '	hog	.*	137	chrome_ver=' '$R'"

echo "case checkout: someone runs git checkout -- . while the run is going"
setup checkout; night checkout
check "3 rows committed and pushed" "remote_has_all checkout"
check "rows survive a later checkout" survives_checkout

echo "case nobuild: the run writes nothing, but an agent row is dated today"
setup nobuild; night nobuild
check "no durability claim for rows it did not write" "! grep -qE 'durable: (committed|commit failed)' '$LOG'"
check "wake list NOT consumed" "[ -e '$W/.git/observer/fuzz-wake.list' ]"

echo "case drift: the fuzz lock is behind the shipped lock (W7.WIP.1.a.a.a.a: the wall goes red, the night does not)"
setup drift; cp "$ROOT/scripts/fuzz-lock-check" "$W/scripts/"
printf '[[package]]\nname = "planted"\nversion = "1.0.0"\n' >"$W/Cargo.lock"
printf '[[package]]\nname = "planted"\nversion = "1.0.1"\n' >"$W/fuzz/Cargo.lock"
git -C "$W" add -A; git -C "$W" commit -qm drift; git -C "$W" push -q origin main
check "the drift is real: fuzz-lock-check names the crate" "! '$W/scripts/fuzz-lock-check' '$W/Cargo.lock' '$W/fuzz/Cargo.lock' >'$T/drift/check.out' && grep -q 'DRIFT planted' '$T/drift/check.out'"
night ok
check "3 rows committed and pushed all the same" "remote_has_all drift"

echo "case lowbudget: a Kimi job holds the back-seat budget at 10G (W7.S5.e.c)"
rm -f "$T"/stub.*
setup low; echo 10 >"$H/.local/share/backseat/budget"; night ok
check "log says start low-budget with scope 6G, 2 jobs, rss 1536" "grep -qE 'start low-budget .*MemoryMax=6G, 2 jobs, rss 1536 MB' '$LOG'"
check "the scope really got memory.max = 6G" "[ \"\$(cat $T/stub.mem)\" = 6442450944 ]"
check "libFuzzer rss limit 1536 on the targets" "grep -q 'rss_limit_mb=1536' $T/stub.run || grep -q 1536 $T/stub.run"
check "every cargo call had CARGO_BUILD_JOBS<=2" "[ -s $T/stub.build ] && ! grep -qvE '^[012]\$' $T/stub.build"
check "3 rows committed and pushed" "remote_has_all low"
echo "case lowskip: budget 7 still skips"
setup lowskip; echo 7 >"$H/.local/share/backseat/budget"; night ok
check "skip logged, no start, no rows" "grep -q 'skip: back-seat budget 7G < 8G' '$LOG' && ! grep -q ' start' '$LOG' && ! remote_has_all lowskip"
echo "case lowmutant: low threshold put back to 14 turns the budget-10 case into a skip"
setup lowmut; echo 10 >"$H/.local/share/backseat/budget"; LOWMIN=14 night ok
check "(mutant) budget 10 is skipped, so the lowbudget checks above would be RED" "grep -q 'skip: back-seat budget 10G < 14G' '$LOG' && ! remote_has_all lowmut"

echo "failures: $fails"
[ "$fails" -eq 0 ]
