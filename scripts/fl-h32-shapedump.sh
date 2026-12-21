#!/usr/bin/env bash
# FL.H3.2: manuk-vs-Chrome shape-dump (manuk-wpt fidelity --shape-dump) for one URL -> log. chrome_ver=$MANUK_CHROME_PIN
# usage: fl-h32-shapedump.sh URL OUTLOG [N]
set -uo pipefail
R=$(cd "$(dirname "$0")/.." && pwd); touch "$R/.git/sprint-working" 2>/dev/null || true
D=$(mktemp -d /tmp/h32.XXXXXX); trap 'rm -rf "$D"' EXIT
timeout 400 nice -n 10 "$R/target/release/manuk-wpt" fidelity --urls "$1" --shape-dump "${3:-15}" --out "$D" >"$2" 2>&1
echo "rc=$?" >>"$2"
