#!/usr/bin/env bash
# FL.H3.3 paired scorecard A/B: base vs new manuk binary, interleaved per run (FL.M1 discipline), one shared
# Chrome reference per site so the engine binary is the only thing that varies between arms.
# Usage: scripts/h33-scorecard-ab.sh <base-bin> <new-bin> <corpus.tsv> <out-dir> [runs=3]
# Writes <out-dir>/{base,new}.r<k>/rows.json and prints one line per (site, run, arm).
set -euo pipefail
BASE=$1 NEW=$2 CORPUS=$3 OUT=$4 RUNS=${5:-3}
mkdir -p "$OUT/ref"
# One reference capture per site (the harness's own capture, --ref-retry), reused by every arm/run.
python3 scripts/human-scorecard.py --runs 0 --corpus "$CORPUS" --out "$OUT/ref" --manuk /bin/false --ref-retry >/dev/null 2>&1 || true
for r in $(seq 1 "$RUNS"); do
  for arm in base new; do
    d="$OUT/$arm.r$r"; mkdir -p "$d"; cp -n "$OUT"/ref/*.ref.png "$d"/ 2>/dev/null || true
    bin=$BASE; [ "$arm" = new ] && bin=$NEW
    python3 scripts/human-scorecard.py --runs 1 --corpus "$CORPUS" --out "$d" --manuk "$bin" \
      | grep -E '^h[0-9]+ r1 ' | sed "s/^\(h[0-9]*\) r1 /\1 r$r $arm /"
  done
done
