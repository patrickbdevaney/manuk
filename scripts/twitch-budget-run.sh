#!/usr/bin/env bash
# USABLE.0.a.b.b.a.a.b: one twitch load-budget run, refused under host memory pressure.
#
# Usage: scripts/twitch-budget-run.sh <run-dir> [manuk-binary] [url]
#
# Refusal rules (exit 3 = refused before any run dir is created; exit 4 = run measured the host):
#   1. Before the run: PSI memory `some avg10` (from $MANUK_PSI_FILE, default /proc/pressure/memory)
#      > 5  -> refuse, write no run dir.
#   2. After the run: major faults (from /usr/bin/time %F) > 10000 -> the run measured the host, not
#      the engine; its run dir is removed and the script exits 4.
# Output layout matches scripts/twitch-budget.py: net.tsv, time.txt, stderr.txt, out.png, run.env.
# chrome_ver is taken from $MANUK_CHROME_PIN (default 145.0.7632.116) and recorded in run.env.
set -u

PSI_MAX=5
MAJFLT_MAX=10000

RUN_DIR=${1:?usage: $0 <run-dir> [manuk-binary] [url]}
BIN=${2:-target/release/manuk}
URL=${3:-https://www.twitch.tv/}
PSI_FILE=${MANUK_PSI_FILE:-/proc/pressure/memory}
CHROME_VER=${MANUK_CHROME_PIN:-145.0.7632.116}

if [ ! -r "$PSI_FILE" ]; then
  echo "REFUSED: cannot read PSI file $PSI_FILE" >&2
  exit 3
fi

SOME_AVG10=$(sed -n 's/^some avg10=\([0-9.]*\).*/\1/p' "$PSI_FILE" | head -1)
if [ -z "$SOME_AVG10" ]; then
  echo "REFUSED: no 'some avg10=' line in $PSI_FILE" >&2
  exit 3
fi
if awk -v v="$SOME_AVG10" -v m="$PSI_MAX" 'BEGIN { exit !(v > m) }'; then
  echo "REFUSED: memory PSI some avg10=$SOME_AVG10 > $PSI_MAX ($PSI_FILE); no run dir written" >&2
  exit 3
fi

if [ -e "$RUN_DIR" ]; then
  echo "REFUSED: run dir $RUN_DIR already exists" >&2
  exit 3
fi
mkdir -p "$RUN_DIR" || exit 1
{
  echo "chrome_ver=$CHROME_VER"
  echo "psi_some_avg10_before=$SOME_AVG10 psi_file=$PSI_FILE"
  echo "binary=$BIN url=$URL"
} > "$RUN_DIR/run.env"

MANUK_PHASE_TIMING=1 MANUK_NET_TRACE="$RUN_DIR/net.tsv" \
  /usr/bin/time -o "$RUN_DIR/time.txt" \
  -f 'wall=%e user=%U sys=%S majflt=%F rc=%x' \
  "$BIN" render "$URL" -o "$RUN_DIR/out.png" --width 1280 --height 720 --gui-path \
  2>"$RUN_DIR/stderr.txt" >/dev/null
RC=$?

MAJFLT=$(sed -n 's/.*majflt=\([0-9]*\).*/\1/p' "$RUN_DIR/time.txt" | tail -1)
if [ -z "$MAJFLT" ]; then
  echo "run failed: no majflt in $RUN_DIR/time.txt (manuk rc=$RC)" >&2
  exit 1
fi
if [ "$MAJFLT" -gt "$MAJFLT_MAX" ]; then
  echo "REFUSED: run major faults $MAJFLT > $MAJFLT_MAX; host pressure, run discarded" >&2
  rm -rf "$RUN_DIR"
  exit 4
fi
echo "run ok: $RUN_DIR majflt=$MAJFLT manuk_rc=$RC $(cat "$RUN_DIR/time.txt")"
exit 0
