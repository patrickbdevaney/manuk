#!/usr/bin/env bash
# W7.S2.b gate: scripts/release-path-check.sh must PASS on the cargo-auditable release binary + the cargo-cyclonedx
# SBOM, and go red on each deliberately-broken input:
#   - a binary built WITHOUT cargo auditable (plain `cargo build --release`): no .dep-v0, cargo-audit degrades
#   - the auditable binary with its .dep-v0 section stripped (same bytes otherwise)
#   - an SBOM with a schema violation, an SBOM cut below 500 components, an SBOM missing one embedded crate
# Needs a prior `scripts/release-path-check.sh --build --sbom-gen` (heavy: mozjs + fat LTO) and a plain
# target/release/manuk; it does not build anything itself.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
GATE="$ROOT/scripts/release-path-check.sh"
AUD="${AUD_BIN:-$ROOT/target/auditable/release/manuk}"; PLAIN="${PLAIN_BIN:-$ROOT/target/release/manuk}"
SBOM="$ROOT/shell/manuk-sbom.json"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
PASS=0; FAILN=0
ok()  { echo "  ok   $1"; PASS=$((PASS+1)); }
bad() { echo "  FAIL $1"; FAILN=$((FAILN+1)); }
expect() { # name 0|nz cmd...
  local name="$1" want="$2"; shift 2
  local out; out="$("$@" 2>&1)"; local rc=$?
  if { [ "$want" = 0 ] && [ $rc -eq 0 ]; } || { [ "$want" = nz ] && [ $rc -ne 0 ]; }; then ok "$name (rc=$rc)"
  else bad "$name (rc=$rc, wanted $want)"; fi
  echo "$out" | grep -E 'release-path: (ok|FAIL|PASS|all|.*valid|.*missing|.*components|.*no .dep)' | head -6 | sed 's/^/       | /'
}
for f in "$AUD" "$PLAIN" "$SBOM"; do [ -f "$f" ] || { echo "missing $f (build first)"; exit 2; }; done
echo "W7.S2.b release-path gate"
expect "auditable binary + SBOM: PASS" 0 "$GATE" --bin "$AUD" --sbom "$SBOM"
expect "mutant: plain (non-auditable) release binary is refused" nz "$GATE" --bin "$PLAIN" --sbom "$SBOM"
objcopy --remove-section .dep-v0 "$AUD" "$TMP/stripped"
expect "mutant: auditable binary with .dep-v0 stripped is refused" nz "$GATE" --bin "$TMP/stripped" --sbom "$SBOM"
python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); d["components"][0]["type"]="not-a-type"; json.dump(d,open(sys.argv[2],"w"))' "$SBOM" "$TMP/badtype.json"
expect "mutant: SBOM schema violation is refused" nz "$GATE" --bin "$AUD" --sbom "$TMP/badtype.json"
python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); d["components"]=d["components"][:499]; json.dump(d,open(sys.argv[2],"w"))' "$SBOM" "$TMP/small.json"
expect "mutant: SBOM with 499 components is refused" nz "$GATE" --bin "$AUD" --sbom "$TMP/small.json"
python3 -I -c '
import json,sys
d=json.load(open(sys.argv[1])); drop=sys.argv[3]
d["components"]=[c for c in d["components"] if c.get("name")!=drop]
json.dump(d,open(sys.argv[2],"w"))' "$SBOM" "$TMP/nohtml.json" "${DROP_CRATE:-cssparser}"
expect "mutant: SBOM missing an embedded crate (${DROP_CRATE:-cssparser}) is refused" nz "$GATE" --bin "$AUD" --sbom "$TMP/nohtml.json"
echo "$PASS passed $FAILN failed"
[ $FAILN -eq 0 ]
