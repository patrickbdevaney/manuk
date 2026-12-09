#!/usr/bin/env bash
# W7.S4.c gate: the weekly SpiderMonkey adoption watch must exit 1 when a fix has been public > 7 days and our
# pin does not cover it, and 0 once adopted or while the fix is <= 7 days old. Fixture: docs/sprint/w7/sm-watch-fixture
# (three real MFSA 2026 advisories, the two crates.io 153.x publishes, and one-pin lockfiles for 153.7 and 153.8).
# Run: scripts/sm-patch-latency-watch-test.sh   (override the script under test with SM_WATCH_SCRIPT=...)
set -u
cd "$(dirname "$0")/.." || exit 2
S=${SM_WATCH_SCRIPT:-scripts/sm-patch-latency.py}
F=docs/sprint/w7/sm-watch-fixture
fail=0
run() { SM_TODAY="$1" python3 "$S" --watch --lock "$2" "$F" >/dev/null 2>&1; echo $?; }
expect() { # name want got
    if [ "$3" = "$2" ]; then echo "ok   $1 (exit $3)"; else echo "FAIL $1: want exit $2, got $3"; fail=1; fi; }
# 153.7 pin: fix published 2026-11-25 (mfsa-133, fixed in ESR 153.8) and not adopted
expect "unadopted fix 14 d old -> red"            1 "$(run 2026-12-09 $F/Cargo.lock.153.7)"
expect "unadopted fix exactly 8 d old -> red"     1 "$(run 2026-12-03 $F/Cargo.lock.153.7)"
expect "unadopted fix exactly 7 d old -> green"   0 "$(run 2026-12-02 $F/Cargo.lock.153.7)"
expect "unadopted fix 1 d old -> green"           0 "$(run 2026-11-26 $F/Cargo.lock.153.7)"
# 153.8 pin: adopted
expect "adopted (153.8 pin) -> green"             0 "$(run 2026-12-09 $F/Cargo.lock.153.8)"
# the real working-tree lockfile (default --lock = Cargo.lock) on the same fixture data
got=$(SM_TODAY=2026-12-09 python3 "$S" --watch "$F" >/dev/null 2>&1; echo $?)
expect "real Cargo.lock (153.8.0-0) -> green"     0 "$got"
# config error must not look like 'unadopted'
expect "missing lockfile -> config error 2"       2 "$(run 2026-12-09 $F/no-such-lock)"
[ $fail = 0 ] && echo "PASS sm-patch-latency --watch (6 red/green cases + config error)"
exit $fail
