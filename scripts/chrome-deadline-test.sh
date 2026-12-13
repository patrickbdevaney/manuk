#!/usr/bin/env bash
# W7.WALL.1.a: outside the wall, a Chrome that never returns must not hang a sweep.
# Puts a shim Chrome that sleeps forever first on PATH and requires `manuk-wpt parity` to exit non-zero,
# name the timeout, finish within 60s and leave no sleep child behind.
#   usage: scripts/chrome-deadline-test.sh [path-to-manuk-wpt]
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
BIN="${1:-${CARGO_TARGET_DIR:-target}/release/manuk-wpt}"
[ -x "$BIN" ] || { echo "no binary at $BIN (cargo build --release -p manuk-wpt)"; exit 2; }
BIN="$(realpath "$BIN")"
dir="$(mktemp -d)"
# A duration nothing else uses, so the survivors can be told apart from any other sleep on the box.
mark="86400.$$"
trap 'pkill -KILL -f "sleep $mark" 2>/dev/null; rm -rf "$dir"' EXIT
# Not `exec`: a launcher with a child is what a real Chrome looks like to the caller.
printf '#!/bin/sh\nsleep %s\ntrue\n' "$mark" > "$dir/google-chrome-stable"
chmod +x "$dir/google-chrome-stable"

for extra in "" "--out $dir/out"; do
  t0=$SECONDS
  # shellcheck disable=SC2086
  PATH="$dir:$PATH" MANUK_CHROME_TIMEOUT_SECS=10 timeout -s KILL 60 "$BIN" parity $extra >"$dir/log" 2>&1
  rc=$?
  secs=$(( SECONDS - t0 ))
  left=$(pgrep -cf "sleep $mark" || true)
  echo "parity ${extra:+--out }: exit=$rc secs=$secs sleep_children=$left last='$(tail -1 "$dir/log")'"
  [ "$rc" -eq 137 ] && { echo "FAIL: hung past 60s"; exit 1; }
  [ "$rc" -eq 0 ] && { echo "FAIL: exit 0 with a Chrome that never answered"; exit 1; }
  grep -q 'TIMEOUT: chrome .* did not finish within 10s' "$dir/log" || { echo "FAIL: timeout not named"; exit 1; }
  [ "$left" -eq 0 ] || { echo "FAIL: $left sleep child(ren) left"; exit 1; }
done
echo PASS
