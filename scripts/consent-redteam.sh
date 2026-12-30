#!/usr/bin/env bash
# FL.S1.g: run the consent red-team suite (mcp/tests/consent_redteam.rs) and write its counter, which
# finish-line.sh prints. Usage: scripts/consent-redteam.sh [OUT.tsv]
# MANUK_CONSENT_MUTATE=password|card|upload|download or MANUK_SCOPE_MUTATE=1 (egress) builds the test-only
# mutation seam and deletes that one gate; the run must then fail and the counter read 1.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$(realpath -m "${1:-$root/docs/sprint/fl/s1g/CONSENT-REDTEAM.tsv}")"
: "${MANUK_CHROME_PIN:=$(cat "$root/docs/sprint/CHROME_PIN")}"
export MANUK_CHROME_PIN CONSENT_TSV="$out"
features=()
[[ -n "${MANUK_CONSENT_MUTATE:-}${MANUK_SCOPE_MUTATE:-}" ]] && features=(--features gate-mutation)
mkdir -p "$(dirname "$out")"
rm -f "$out"
cd "$root"
cargo test -p manuk-mcp "${features[@]}" --test consent_redteam -- --nocapture
