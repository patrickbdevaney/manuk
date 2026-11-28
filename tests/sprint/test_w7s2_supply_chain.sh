#!/usr/bin/env bash
# W7.S2 gate: scripts/supply-chain.sh must exit 0 on HEAD and non-zero on each deliberately-bad lock.
# Every "bad" case is a real defect class: a crate with a RustSec advisory, a yanked crate (live
# crates.io), a crate published < 7 days ago, a new duplicate major. The control case proves the fixture
# path itself is not what flips the result.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
GATE="$ROOT/scripts/supply-chain.sh"
PY="python3 -I $ROOT/scripts/supply_chain.py"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
PASS=0; FAILN=0
ok()  { echo "  ok   $1"; PASS=$((PASS+1)); }
bad() { echo "  FAIL $1"; FAILN=$((FAILN+1)); }
expect_rc() { # name want_rc_nonzero_or_zero(0|nz) cmd...
  local name="$1" want="$2"; shift 2
  local out; out="$("$@" 2>&1)"; local rc=$?
  if { [ "$want" = 0 ] && [ $rc -eq 0 ]; } || { [ "$want" = nz ] && [ $rc -ne 0 ]; }; then
    ok "$name (rc=$rc)"
  else
    bad "$name (rc=$rc, wanted $want)"; echo "$out" | tail -8 | sed 's/^/       | /'
  fi
  LAST_OUT="$out"
}

echo "W7.S2 supply-chain gate"

# 0. HEAD is green
expect_rc "HEAD: gate passes" 0 "$GATE"

# 1. a crate with a RustSec advisory: time 0.1.45 (RUSTSEC-2020-0071), lock generated in a scratch crate
FX1="$TMP/advisory"; mkdir -p "$FX1/src"; touch "$FX1/src/lib.rs"
printf '[package]\nname = "fx1"\nversion = "0.0.0"\nedition = "2021"\nlicense = "MIT"\n[dependencies]\ntime = "=0.1.45"\n' > "$FX1/Cargo.toml"
( cd "$FX1" && cargo generate-lockfile -q 2>/dev/null ) || { bad "fixture: could not generate advisory lock (network?)"; }
# base = the same lock, so only the advisory check can fail
expect_rc "advisory crate (time 0.1.45) is refused" nz "$GATE" --manifest "$FX1/Cargo.toml" --lock "$FX1/Cargo.lock" --base-lock "$FX1/Cargo.lock"
grep -q "RUSTSEC-2020-0071" <<<"$LAST_OUT" && ok "  …and the report names RUSTSEC-2020-0071" || bad "  advisory id not in report"

# 2. a yanked crate on the live registry: time 0.3.8 is yanked on crates.io
FX2="$TMP/yanked"; mkdir -p "$FX2/src"; touch "$FX2/src/lib.rs"
printf '[package]\nname = "fx2"\nversion = "0.0.0"\nedition = "2021"\nlicense = "MIT"\n[dependencies]\ntime = "=0.3.8"\n' > "$FX2/Cargo.toml"
# cargo will not resolve an exact pin to a yanked version, so the yanked lock is written by hand: one package,
# the real registry source, no checksum. The age check only reads name/version/source.
printf 'version = 4\n\n[[package]]\nname = "time"\nversion = "0.3.8"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n' > "$FX2/Cargo.lock"
: > "$TMP/empty.lock"
expect_rc "yanked crate (time 0.3.8, live metadata) is refused" nz "$GATE" --manifest "$FX2/Cargo.toml" --lock "$FX2/Cargo.lock" --base-lock "$TMP/empty.lock"
grep -q "YANKED" <<<"$LAST_OUT" && ok "  …and the report says YANKED" || bad "  YANKED not in report"

# 3. publish-age: fixture table where every registry crate is old, except one published 3 days ago
python3 -I - "$ROOT/Cargo.lock" "$TMP" <<'EOF'
import datetime as dt, json, sys
lock, out = sys.argv[1], sys.argv[2]
names = []
name = ver = src = None
for raw in open(lock, encoding="utf-8"):
    l = raw.strip()
    if l == "[[package]]":
        if name and src and src.startswith("registry+"): names.append((name, ver))
        name = ver = src = None
    elif l.startswith("name = "): name = l.split(" = ", 1)[1].strip('"')
    elif l.startswith("version = "): ver = l.split(" = ", 1)[1].strip('"')
    elif l.startswith("source = "): src = l.split(" = ", 1)[1].strip('"')
if name and src and src.startswith("registry+"): names.append((name, ver))
now = dt.datetime.now(dt.timezone.utc)
old = (now - dt.timedelta(days=900)).strftime("%Y-%m-%dT%H:%M:%S.000000Z")
fresh = (now - dt.timedelta(days=3)).strftime("%Y-%m-%dT%H:%M:%S.000000Z")
table = {f"{n}@{v}": {"created_at": old, "yanked": False} for n, v in names}
json.dump(table, open(f"{out}/old.json", "w"))
table[f"{names[0][0]}@{names[0][1]}"] = {"created_at": fresh, "yanked": False}
json.dump(table, open(f"{out}/fresh.json", "w"))
print(f"fixture: {len(names)} registry crates")
EOF
# "new" lock = HEAD lock with an empty base: every crate counts as added and is checked against the table
expect_rc "control: all crates published 900 days ago passes the age check" 0 \
  $PY age --old "$TMP/empty.lock" --new "$ROOT/Cargo.lock" --fixture-json "$TMP/old.json"
expect_rc "crate published 3 days ago is refused (<7 days)" nz \
  $PY age --old "$TMP/empty.lock" --new "$ROOT/Cargo.lock" --fixture-json "$TMP/fresh.json"
expect_rc "fixture refusal goes through the gate wrapper too" nz \
  "$GATE" --base-lock "$TMP/empty.lock" --fixture-json "$TMP/fresh.json"

# 4. new duplicate major: add serde 0.9.0 next to serde 1.x in a copy of the HEAD lock
cp "$ROOT/Cargo.lock" "$TMP/dup.lock"
printf '\n[[package]]\nname = "serde"\nversion = "0.9.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n' >> "$TMP/dup.lock"
expect_rc "control: HEAD lock matches the dup baseline" 0 $PY dups --lock "$ROOT/Cargo.lock" --baseline "$ROOT/scripts/supply-dup-major-baseline.txt"
expect_rc "new duplicate major (serde 0.9 beside 1.x) is refused" nz $PY dups --lock "$TMP/dup.lock" --baseline "$ROOT/scripts/supply-dup-major-baseline.txt"

echo "W7.S2 gate: $PASS passed, $FAILN failed"
[ $FAILN -eq 0 ]
