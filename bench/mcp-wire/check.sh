#!/bin/sh
# FL.D1.3 gate: record the transcript of <bin> (default release manuk-mcp) and diff it against the committed
# rmcp baseline; also fail if rmcp/chrono/schemars are still in manuk-mcp's dependency tree.
set -e
cd "$(dirname "$0")/../.."
BIN=${1:-target/release/manuk-mcp}
T=$(mktemp)
python3 bench/mcp-wire/transcript.py "$BIN" "$T"
python3 bench/mcp-wire/diff.py docs/sprint/fl/d1-3/rmcp-baseline.json "$T"
if cargo tree -p manuk-mcp 2>/dev/null | grep -E '\b(rmcp|chrono|schemars)\b'; then echo "FAIL: rmcp family still in tree"; exit 1; fi
echo "PASS: wire transcript identical (declared allowlist) and rmcp/chrono/schemars absent"
