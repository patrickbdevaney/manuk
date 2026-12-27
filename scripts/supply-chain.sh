#!/usr/bin/env bash
# ── W7.S2 supply-chain gate (Track F). Exit 0 only if every check passes.
#
#   1. cargo-deny: RustSec advisories + yanked, bans, license allow-list, crates.io-only sources (deny.toml)
#   2. duplicate-MAJOR ban against scripts/supply-dup-major-baseline.txt (scripts/supply_chain.py dups)
#   3. >=7-day publish-age + not-yanked for every registry crate ADDED or bumped vs the base lock
#      (scripts/supply_chain.py age). Skipped only when the lock is unchanged.
#
# usage: scripts/supply-chain.sh [--manifest PATH] [--lock PATH] [--base REF | --base-lock PATH]
#                                [--fixture-json PATH]
#   --base REF        base to diff the lock against (default: HEAD~1, or no age check if it doesn't exist)
#   --fixture-json    replace crates.io metadata with a fixed table (tests only)
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="$ROOT/Cargo.toml"; LOCK="$ROOT/Cargo.lock"; BASE="HEAD~1"; BASE_LOCK=""; FIXTURE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --manifest) MANIFEST="$2"; shift 2 ;;
    --lock) LOCK="$2"; shift 2 ;;
    --base) BASE="$2"; shift 2 ;;
    --base-lock) BASE_LOCK="$2"; shift 2 ;;
    --fixture-json) FIXTURE="$2"; shift 2 ;;
    *) echo "supply-chain: unknown argument $1" >&2; exit 2 ;;
  esac
done
FAIL=0
say() { echo "supply-chain: $*"; }

# 1. cargo-deny. --config pins the policy to the repo's deny.toml even when the manifest is a fixture.
say "1/3 cargo deny (advisories, bans, licenses, sources)"
if ! (cd "$ROOT" && cargo deny --config "$ROOT/deny.toml" --manifest-path "$MANIFEST" --all-features \
        check advisories bans licenses sources); then
  say "FAIL cargo deny"; FAIL=1
fi

# 2. duplicate majors
say "2/3 duplicate-major ban"
if ! python3 -I "$ROOT/scripts/supply_chain.py" dups --lock "$LOCK" \
       --baseline "$ROOT/scripts/supply-dup-major-baseline.txt"; then
  say "FAIL duplicate majors"; FAIL=1
fi

# 3. publish age + yanked, against the base lock
say "3/3 publish-age (>=7 days) and not-yanked for crates added by this change"
if [ -z "$BASE_LOCK" ]; then
  if git -C "$ROOT" rev-parse --verify --quiet "$BASE^{commit}" >/dev/null; then
    BASE_LOCK="$(mktemp)"; trap 'rm -f "$BASE_LOCK"' EXIT
    if ! git -C "$ROOT" show "$BASE:Cargo.lock" > "$BASE_LOCK" 2>/dev/null; then
      say "base $BASE has no Cargo.lock: treating every crate as new"; : > "$BASE_LOCK"
    fi
  else
    say "base '$BASE' does not resolve (shallow clone?) — the age check needs it; set --base-lock or fetch-depth"
    FAIL=1; BASE_LOCK=""
  fi
fi
if [ -n "$BASE_LOCK" ]; then
  FIX_ARGS=(); [ -n "$FIXTURE" ] && FIX_ARGS=(--fixture-json "$FIXTURE")
  python3 -I "$ROOT/scripts/supply_chain.py" age --old "$BASE_LOCK" --new "$LOCK" "${FIX_ARGS[@]}"
  rc=$?
  if [ $rc -ne 0 ]; then say "FAIL publish-age/yanked (rc=$rc)"; FAIL=1; fi
fi

# 4. PQC.2: crypto inventory (every crypto crate listed) + negotiated-group policy over the fixed host matrix.
#    Skipped for fixture manifests (tests of this script), which have no real lock/handshake context.
if [ "$LOCK" = "$ROOT/Cargo.lock" ]; then
  say "4/4 crypto inventory and handshake policy (scripts/crypto-inventory.sh)"
  if ! "$ROOT/scripts/crypto-inventory.sh"; then say "FAIL crypto inventory"; FAIL=1; fi
fi

if [ $FAIL -eq 0 ]; then say "PASS"; else say "FAILED"; fi
exit $FAIL
