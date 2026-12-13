#!/usr/bin/env bash
# W7.WALL.1 test hook (MANUK_WALL_HANG_GATE): a gate that never returns. It leaves two real headless Chromes
# behind it, one in the gate's process group and one that escaped with setsid, so a proof of "no orphan
# Chrome" has something to kill. Their profiles live under $MANUK_WALL_HANG_DIR for the caller to look for.
d="${MANUK_WALL_HANG_DIR:-$(mktemp -d)}"
chrome=$(command -v google-chrome-stable || command -v google-chrome || command -v chromium) || chrome=""
if [ -n "$chrome" ]; then
  flags="--headless=new --no-sandbox --disable-gpu --remote-debugging-port=0 --password-store=basic"
  # shellcheck disable=SC2086
  "$chrome" $flags --user-data-dir="$d/in-group" about:blank >/dev/null 2>&1 &
  # shellcheck disable=SC2086
  setsid "$chrome" $flags --user-data-dir="$d/escaped" about:blank >/dev/null 2>&1 &
fi
exec sleep infinity
