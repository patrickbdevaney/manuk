#!/usr/bin/env bash
# W7.H6.4.b.a.a gate: N (default 20) consecutive F2 judgments on an unchanged tree, with other load
# running (scripts/f2-load.py), must all pass the wall's 7.5x floor. Exit 0 only if they do.
#   scripts/f2-stability-gate.sh [measurements] [load workers]
# The other half of the gate is the mutation: add a quadratic step to layout_document and this must
# exit 1 (transcript: docs/sprint/w7/H64baa-f2-stability.txt).
set -uo pipefail
cd "$(dirname "$0")/.."
N="${1:-20}"
WORKERS="${2:-14}"
# Build before the load starts: the gate is about measuring under load, not compiling under it.
./scripts/mozjs-fetch.sh >/dev/null && cargo build -q -p manuk-wpt --release 2>/dev/null || { echo "✗ build failed" >&2; exit 1; }
python3 -I scripts/f2-load.py "$WORKERS" 3600 &
LOAD=$!
trap 'kill "$LOAD" 2>/dev/null' EXIT
sleep 10
./scripts/verify.sh --f2-measure "$N"
rc=$?
echo "f2-stability-gate: ${N} measurements, ${WORKERS} load workers, exit ${rc}"
exit "$rc"
