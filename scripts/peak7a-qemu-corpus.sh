#!/bin/bash
# PEAK.7.a gate. The same manuk binary is run two ways on the PEAK.1 fixture corpus:
#   native : host x86-64 CPU, AVX2 selected by runtime dispatch (engine/paint/src/simd.rs)
#   qemu   : qemu-x86_64 -cpu qemu64 (no AVX), so the scalar path is the only one taken
# Each page is rendered with MANUK_DETERMINISTIC=1. Decoded RGBA must match between the two arms.
# Native is run twice: a page whose native run disagrees with itself is UNCONTROLLED and not scored.
# A synthetic alpha probe (semi-transparent pixels, where the premultiply rounding is exercised) is scored too.
#
# Usage: scripts/peak7a-qemu-corpus.sh [manuk-binary]     (default: target/release/manuk)
# Exit: 0 = every controlled page and the probe agree; 1 = some arm disagrees; 3 = setup missing.
# Red control: build a binary whose AVX2 rounding constant is wrong (docs/perf/PEAK-7-a.md) and run this script
# with it: the qemu arm is correct scalar, the native arm is wrong AVX2, so the probe must go red (exit 1).
set -u
REPO=$(cd "$(dirname "$0")/.." && pwd)
BIN=${1:-$REPO/target/release/manuk}
OUT=${PEAK7A_OUT:-$REPO/target/peak7a}
TSV=$REPO/docs/perf/cpu-fixtures.tsv
FIX=$REPO/target/cpu-fixtures
PIXDIFF=$REPO/scripts/peak7a-pixdiff.py
export MANUK_DETERMINISTIC=1

command -v qemu-x86_64-static >/dev/null || { echo "qemu-x86_64-static missing: sudo apt-get install qemu-user-static"; exit 3; }
[ -x "$BIN" ] || { echo "not executable: $BIN"; exit 3; }
[ -f "$TSV" ] && [ -d "$FIX" ] || { echo "fixture corpus missing under target/cpu-fixtures (see docs/perf/cpu-fixtures.tsv)"; exit 3; }
echo "chrome_ver=${MANUK_CHROME_PIN:-unset} binary=$BIN deterministic=1 qemu=$(qemu-x86_64-static --version | head -1)"

mkdir -p "$OUT/probe" "$OUT/native1" "$OUT/native2" "$OUT/qemu"
# Synthetic alpha probe: a varied-colour RGBA image, alpha ramping with y, drawn at 2x.
python3 -I - "$OUT/probe" <<'EOF'
import sys, os
from PIL import Image
d = sys.argv[1]
im = Image.new("RGBA", (256, 256))
px = im.load()
for y in range(256):
    for x in range(256):
        px[x, y] = (x, 255 - x, (x ^ y) & 255, y)
im.save(os.path.join(d, "alpha.png"))
open(os.path.join(d, "index.html"), "w").write(
    '<!doctype html><html><head><meta charset="utf-8"><style>body{margin:0;background:#fff}'
    'img{display:block;width:512px;height:512px}</style></head><body><img src="alpha.png"></body></html>')
EOF

# name -> file URL pairs: the ok rows of the fixture TSV, then the probe.
ITEMS=()
while IFS=$'\t' read -r url rel status; do
  [ "$status" = ok ] || continue
  id=$(echo "$rel" | cut -d/ -f1)
  ITEMS+=("$id|file://$FIX/$rel")
done < <(grep -v '^#' "$TSV")
ITEMS+=("probe|file://$OUT/probe/index.html")

render() { # arm id url
  local arm=$1 id=$2 url=$3 rc
  if [ "$arm" = qemu ]; then
    timeout 1200 qemu-x86_64-static -cpu qemu64 "$BIN" render "$url" -o "$OUT/$arm/$id.png" --width 1280 --height 800 >"$OUT/$arm/$id.log" 2>&1
  else
    timeout 600 "$BIN" render "$url" -o "$OUT/$arm/$id.png" --width 1280 --height 800 >"$OUT/$arm/$id.log" 2>&1
  fi
  return $?
}

: >"$OUT/verdicts.txt.tmp"
for item in "${ITEMS[@]}"; do
  id=${item%%|*}; url=${item#*|}
  render native1 "$id" "$url"; r1=$?
  render native2 "$id" "$url"; r2=$?
  render qemu "$id" "$url"; rq=$?
  if [ $r1 -ne 0 ]; then
    v="LOAD-FAIL(native rc=$r1)"
  elif [ $rq -ne 0 ]; then
    v="QEMU-FAIL(rc=$rq)"
  else
    self=$(python3 -I "$PIXDIFF" "$OUT/native1/$id.png" "$OUT/native2/$id.png" 2>&1)
    if [ $r2 -ne 0 ] || [ "${self%% *}" != IDENTICAL ]; then
      v="UNCONTROLLED(native runs disagree)"
    else
      v=$(python3 -I "$PIXDIFF" "$OUT/native1/$id.png" "$OUT/qemu/$id.png" 2>&1)
      case "$v" in IDENTICAL*) v="IDENTICAL" ;; *) v="DIFF(qemu vs native: $v)" ;; esac
    fi
  fi
  printf '%-8s %s\n' "$id" "$v"
  echo "$id $v" >>"$OUT/verdicts.txt.tmp"
done
mv "$OUT/verdicts.txt.tmp" "$OUT/verdicts.txt"

fails=$(grep -c ' DIFF' "$OUT/verdicts.txt")
same=$(grep -c ' IDENTICAL$' "$OUT/verdicts.txt")
unc=$(grep -c 'UNCONTROLLED' "$OUT/verdicts.txt")
loadf=$(grep -c 'LOAD-FAIL' "$OUT/verdicts.txt")
echo "summary: identical=$same diff=$fails uncontrolled=$unc load_fail=$loadf"
[ "$fails" -eq 0 ] && [ "$same" -gt 0 ] && exit 0
exit 1
