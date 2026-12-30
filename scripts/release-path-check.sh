#!/usr/bin/env bash
# ── W7.S2.b release-path gate (Track F). Proves locally what .github/workflows/release.yml ships, without running
#    release.yml (a release run publishes). Exit 0 only if every check passes.
#
#   1. (--build) cargo auditable build --release --workspace --no-default-features   (release.yml's build line)
#   2. the binary carries cargo-auditable's `.dep-v0` dependency tree, decodable, >= MIN_EMBEDDED packages
#   3. `cargo audit bin` does a COMPLETE scan of it: no "was not built with 'cargo auditable'" degradation
#      (cargo-audit 0.23 does NOT error on a plain binary — it exits 0 on ~240 crates recovered from panic
#      strings — so the degradation warning is the signal, not the exit code)
#   4. (--sbom-gen) cargo cyclonedx --format json in shell/ (release.yml's SBOM line)
#   5. the SBOM validates against the vendored CycloneDX 1.3 schema with >= 500 components
#   6. every crates.io package embedded in the binary is listed (name@version) in the SBOM
#
# usage: scripts/release-path-check.sh [--build] [--sbom-gen] [--bin PATH] [--sbom PATH]
#   default --bin target/auditable/release/manuk (CARGO_TARGET_DIR=target/auditable keeps the plain
#   target/release cache untouched), default --sbom shell/manuk-sbom.json.
#   Building needs CARGO_BUILD_JOBS <= 8 inside the loop's 28G scope: 16 parallel fat-LTO links OOM it.
#   The .dep-v0 reader handles ELF (objcopy), PE (section table) and thin 64-bit Mach-O (__DATA,.dep-v0); its
#   tests (scripts/release_path_test.py) run first. SBOM_MIN / MIN_EMBEDDED override the size floors for samples.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$ROOT/target/auditable/release/manuk"; SBOM="$ROOT/shell/manuk-sbom.json"; BUILD=0; SBOMGEN=0
MIN_EMBEDDED=${MIN_EMBEDDED:-300}; SBOM_MIN=${SBOM_MIN:-500}
while [ $# -gt 0 ]; do
  case "$1" in
    --build) BUILD=1; shift ;;
    --sbom-gen) SBOMGEN=1; shift ;;
    --bin) BIN="$2"; shift 2 ;;
    --sbom) SBOM="$2"; shift 2 ;;
    *) echo "release-path: unknown argument $1" >&2; exit 2 ;;
  esac
done
# $PYTHON if the caller provides one (CI: an interpreter with jsonschema installed); else python3 on
# linux/macOS; windows runners may only have `python`
PYBIN="${PYTHON:-python3}"; command -v "$PYBIN" >/dev/null 2>&1 || PYBIN=python
py() { "$PYBIN" -I "$ROOT/scripts/release_path.py" "$@"; }
FAIL=0
say() { echo "release-path: $*"; }

# NOT named TMP: on windows that is the OS temp directory variable, and children inherit it (see ci-run.sh).
RPTMP="$(mktemp -d)"; trap 'rm -rf "$RPTMP"' EXIT

say "0/6 reader self-test (ELF/PE/Mach-O .dep-v0 readers)"
"$PYBIN" -I "$ROOT/scripts/release_path_test.py" >"$RPTMP/selftest.txt" 2>&1 || { tail -20 "$RPTMP/selftest.txt"; say "FAIL reader self-test (run scripts/release_path_test.py)"; exit 1; }

if [ $BUILD = 1 ]; then
  say "1/6 cargo auditable build --release --workspace --no-default-features (jobs ${CARGO_BUILD_JOBS:-default})"
  (cd "$ROOT" && CARGO_TARGET_DIR="$ROOT/target/auditable" cargo auditable build --release --workspace \
      --no-default-features) || { say "FAIL build"; exit 1; }
else say "1/6 build skipped (no --build); checking $BIN"; fi
[ -f "$BIN" ] || { say "FAIL no binary at $BIN"; exit 1; }

say "2/6 embedded dependency tree (.dep-v0)"
if py deps "$BIN" > "$RPTMP/deps.txt"; then
  N=$(wc -l < "$RPTMP/deps.txt")
  if [ "$N" -lt "$MIN_EMBEDDED" ]; then say "FAIL only $N embedded packages (< $MIN_EMBEDDED)"; FAIL=1
  else say "ok $N packages embedded"; fi
else say "FAIL no embedded tree"; FAIL=1; fi

say "3/6 cargo audit bin (complete scan)"
cargo audit bin --max-binary-size 209715200 "$BIN" > "$RPTMP/audit.txt" 2>&1; ARC=$?
if grep -q "not built with 'cargo auditable'" "$RPTMP/audit.txt"; then
  say "FAIL cargo audit bin degraded to panic-string recovery: $(grep -o "the report will be incomplete.*" "$RPTMP/audit.txt")"; FAIL=1
elif [ $ARC -ne 0 ]; then
  say "FAIL cargo audit bin rc=$ARC"; tail -20 "$RPTMP/audit.txt" | sed 's/^/  | /'; FAIL=1
else say "ok complete scan, rc=0, $(grep -c '^Crate:' "$RPTMP/audit.txt") informational advisory warning(s) (unmaintained/unsound, not vulnerabilities)"; fi

if [ $SBOMGEN = 1 ]; then
  say "4/6 cargo cyclonedx (shell/)"
  (cd "$ROOT/shell" && cargo cyclonedx --format json --override-filename manuk-sbom) || { say "FAIL cyclonedx"; FAIL=1; }
else say "4/6 SBOM generation skipped (no --sbom-gen); checking $SBOM"; fi

say "5/6 SBOM schema + size"
py sbom "$SBOM" --min "$SBOM_MIN" || FAIL=1

say "6/6 embedded crates covered by the SBOM"
py cover "$BIN" "$SBOM" || FAIL=1

if [ $FAIL = 0 ]; then say "PASS"; else say "FAIL"; fi
exit $FAIL
