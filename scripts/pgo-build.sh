#!/usr/bin/env bash
# PEAK.3: PGO (+BOLT where llvm-bolt exists) release build of `manuk`.
# Usage: scripts/pgo-build.sh [--train-only|--skip-gen]   Output: target/pgo/manuk (+ target/pgo/manuk.bolt if BOLT ran)
# Uses its own CARGO_TARGET_DIRs (target/pgo-gen, target/pgo-use): the ordinary `cargo build --release` is untouched.
# Training corpus = every demo/www/pages/*.html EXCEPT the measurement fixtures (MEASURE below, = peak2-bench.py FIX).
# Training must never include the measurement set: the script refuses if the sets overlap.
# Needs MemAvailable >= 20G (shared machine). CI: needs rustup component llvm-tools (llvm-profdata); no llvm-bolt on
# ubuntu-latest runners unless `apt install llvm-bolt` — BOLT is skipped cleanly (exit 0, message) when absent.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
avail=$(awk '/MemAvailable/{print int($2/1048576)}' /proc/meminfo)
[ "$avail" -ge 20 ] || { echo "MemAvailable ${avail}G < 20G: refusing" >&2; exit 2; }
MEASURE="bulma cloudflare vercel github"   # keep equal to scripts/peak2-bench.py FIX
JOBS=${CARGO_BUILD_JOBS:-4}
mkdir -p target/pgo target/pgo-gen target/pgo-use
SYSROOT=$(rustc --print sysroot)
PROFDATA=$(find "$SYSROOT" -name llvm-profdata -type f | head -1 || true)
[ -n "$PROFDATA" ] || { echo "llvm-profdata missing: rustup component add llvm-tools" >&2; exit 3; }
PROFDIR=$ROOT/target/pgo/raw
MERGED=$ROOT/target/pgo/merged.profdata

train=()
for f in demo/www/pages/*.html; do
  n=$(basename "$f" .html)
  for m in $MEASURE; do [ "$n" = "$m" ] && continue 2; done
  train+=("$n")
done
for m in $MEASURE; do for t in "${train[@]}"; do [ "$m" != "$t" ] || { echo "train/measure overlap: $m" >&2; exit 4; }; done; done
echo "train=${#train[@]} pages; measure(held out)=$MEASURE"

if [ "${1:-}" != "--skip-gen" ]; then
  rm -rf "$PROFDIR" && mkdir -p "$PROFDIR"
  # NB: -Cprofile-generate must not leak into the ordinary target dir, hence the separate CARGO_TARGET_DIR.
  CARGO_TARGET_DIR=$ROOT/target/pgo-gen RUSTFLAGS="-Cprofile-generate=$PROFDIR" \
    cargo build --release --bin manuk -j "$JOBS"
  for n in "${train[@]}"; do
    echo "train $n"
    LLVM_PROFILE_FILE="$PROFDIR/manuk-%p-%m.profraw" target/pgo-gen/release/manuk render \
      "file://$ROOT/demo/www/pages/$n.html" --gui-path -o /tmp/pgo-train.png >/dev/null 2>&1 || echo "  (render of $n exited nonzero; profile still kept)"
  done
  # PEAK.3.a: the PNG encoder (png/fdeflate) runs once per render at 1280 wide, so it looked cold next to the
  # layout/style code and the PGO build regressed png_write +20-50ms. Give it weight: re-render the pages whose
  # screenshots are largest (the image-heavy / long ones) at wide viewports, repeated. Training set only.
  PNG_HEAVY=${PNG_HEAVY:-"mdn-css stripe-docs python-docs pgdocs react nextjs"}
  for n in $PNG_HEAVY; do
    [ -f "demo/www/pages/$n.html" ] || continue
    for w in 1920 2560 1280; do
      for rep in 1 2 3; do
        LLVM_PROFILE_FILE="$PROFDIR/manuk-%p-%m.profraw" target/pgo-gen/release/manuk render \
          "file://$ROOT/demo/www/pages/$n.html" --gui-path --width $w -o /tmp/pgo-train.png >/dev/null 2>&1 || true
      done
    done
  done
fi
[ -n "$(ls "$PROFDIR"/*.profraw 2>/dev/null)" ] || { echo "no .profraw produced" >&2; exit 5; }
"$PROFDATA" merge -o "$MERGED" "$PROFDIR"/*.profraw
[ "${1:-}" = "--train-only" ] && { echo "profile: $MERGED"; exit 0; }

CARGO_TARGET_DIR=$ROOT/target/pgo-use RUSTFLAGS="-Cprofile-use=$MERGED -Cllvm-args=-pgo-warn-missing-function" \
  cargo build --release --bin manuk -j "$JOBS"
cp target/pgo-use/release/manuk target/pgo/manuk
echo "PGO binary: target/pgo/manuk ($(stat -c %s target/pgo/manuk) bytes)"

if command -v llvm-bolt >/dev/null 2>&1; then
  # BOLT needs relocations (-Wl,--emit-relocs) in the input; build that variant, then profile with perf/LBR.
  echo "llvm-bolt found, but BOLT sampling needs perf (blocked on this host class): not wired; skipped" >&2
else
  echo "BOLT: llvm-bolt not installed — skipped cleanly (PGO binary is the output)"
fi
