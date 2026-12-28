#!/usr/bin/env bash
# PQC.2 crypto inventory and policy gate. Exit 0 only if
#   1. every crypto crate in Cargo.lock is listed in docs/security/crypto-inventory.tsv (and nothing listed has left the lock), and
#   2. every client handshake in the fixed host matrix negotiates what the policy says:
#        PQ-capable hosts (Cloudflare, Google)   -> X25519MLKEM768 (hybrid; never classical-only)
#        classical-only local server             -> X25519 (the hybrid ClientHello must fall back cleanly)
# usage: scripts/crypto-inventory.sh [--lock PATH] [--inventory PATH] [--ring-only] [--offline]
#   --ring-only  RED MUTANT: handshake with the pre-PQC.1 ring-only provider; must exit non-zero.
#   --offline    skip the live hosts (crate check + local server only); never used by the wall.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LOCK="$ROOT/Cargo.lock"; INV="$ROOT/docs/security/crypto-inventory.tsv"; RING=""; OFFLINE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --lock) LOCK="$2"; shift 2 ;;
    --inventory) INV="$2"; shift 2 ;;
    --ring-only) RING="--ring-only"; shift ;;
    --offline) OFFLINE=1; shift ;;
    *) echo "crypto-inventory: unknown argument $1" >&2; exit 2 ;;
  esac
done
FAIL=0
say() { echo "crypto-inventory: $*"; }
PAT='^(ring|aws-lc.*|rustls.*|ml-?kem.*|ml-?dsa.*|slh-?dsa.*|libcrux.*|x25519.*|curve25519.*|ed25519.*|p256|p384|p521|rsa|sha[0-9].*|md-?5|aes.*|chacha.*|poly1305|hmac|hkdf|digest|crypto.*|rand|rand_core|rand_chacha|getrandom|subtle|zeroize.*|ghash|polyval|cipher|aead|universal-hash|cbc|ctr|ecdsa|elliptic-curve|ecdh|openssl.*|native-tls|boring.*|argon2|blake.*|bcrypt|scrypt|pbkdf2|hpke.*|webpki.*|rcgen|keyring|secret-service|dbus-secret-service|base64ct|signature|des|cmac|orion|age)$'

say "1/2 crypto crates in Cargo.lock vs $(basename "$INV")"
have="$(grep -oE '^name = "[^"]+"' "$LOCK" | cut -d'"' -f2 | sort -u | grep -E "$PAT")"
listed="$(grep -v '^#' "$INV" | grep -v '^crate	' | cut -f1 | sort -u)"
new="$(comm -23 <(echo "$have") <(echo "$listed"))"
gone="$(comm -13 <(echo "$have") <(echo "$listed"))"
if [ -n "$new" ]; then say "FAIL crypto crate(s) not in the inventory (add them with a role): $(echo $new)"; FAIL=1; fi
if [ -n "$gone" ]; then say "FAIL inventory lists crate(s) no longer in Cargo.lock (delete the row): $(echo $gone)"; FAIL=1; fi
say "$(echo "$have" | wc -l) crypto crates in the lock:"; echo "$have" | sed 's/^/  /'

say "2/2 negotiated group / suite / signature (fixed host matrix)"
(cd "$ROOT" && cargo build -q -p manuk-net --example crypto_probe) || { say "FAIL probe build"; exit 1; }
PROBE="${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/crypto_probe"
check() { # <expected group> <probe args...>
  local want="$1"; shift
  local out; out="$("$PROBE" $RING "$@" 2>&1)"; local rc=$?
  if [ $rc -ne 0 ]; then say "FAIL $* (probe rc=$rc): $out"; FAIL=1; return; fi
  local got; got="$(echo "$out" | cut -f2)"
  if [ "$got" = "$want" ]; then say "ok   $(echo "$out" | tr '\t' ' ')"
  else say "FAIL $(echo "$out" | tr '\t' ' ')  (policy wants group $want)"; FAIL=1; fi
}
check X25519 --local-classical
if [ $OFFLINE -eq 0 ]; then
  check X25519MLKEM768 www.cloudflare.com
  check X25519MLKEM768 www.google.com
else say "skip live hosts (--offline)"; fi

if [ $FAIL -eq 0 ]; then say "PASS"; else say "FAILED"; fi
exit $FAIL
