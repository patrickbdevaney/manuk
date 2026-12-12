#!/usr/bin/env bash
# W7.H7.a.a.a gate: frame-bench p95 over the 52-site human corpus (docs/sprint/w7/human-corpus.tsv).
# usage: scripts/h7aaa-corpus.sh [manuk-binary] [runs] [out-tsv]
# Per site: `manuk frame-bench <url> --width 1280 --frames 60`, `runs` times (default 3); the verdict uses the
# median p95 (same protocol as scripts/h7aa-gate.sh). Exit 1 if any site's median p95 > 16.7 ms.
# Rows carry chrome_ver=$MANUK_CHROME_PIN. Sites that fail to load are recorded with p95 999 (counted OVER).
set -u
BIN=${1:-target/release/manuk}
RUNS=${2:-3}
OUT=${3:-docs/sprint/w7/H7AAA-CORPUS.tsv}
CORPUS=docs/sprint/w7/human-corpus.tsv
BAR=16.7
CHROME_VER=${MANUK_CHROME_PIN:-145.0.7632.116}
TS=$(date -u +%FT%T)
over=0; n=0
printf 'ts\tid\tcategory\turl\tchrome_ver\tp95_runs_ms\tmedian_p95_ms\tverdict\n' > "$OUT"
tail -n +2 "$CORPUS" | while IFS=$'\t' read -r id cat url; do
  touch .git/sprint-working 2>/dev/null
  vals=()
  for _ in $(seq "$RUNS"); do
    v=$(timeout 90 "$BIN" frame-bench "$url" --width 1280 --frames 60 2>/dev/null | sed -n 's/.*p95_ms=\([0-9.]*\).*/\1/p')
    vals+=("${v:-999}")
  done
  med=$(printf '%s\n' "${vals[@]}" | sort -n | sed -n "$(( (RUNS + 1) / 2 ))p")
  verdict=PASS; if awk "BEGIN{exit !($med > $BAR)}"; then verdict=OVER; fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$TS" "$id" "$cat" "$url" "$CHROME_VER" "${vals[*]}" "$med" "$verdict" >> "$OUT"
  echo "$id $url p95=${vals[*]} med=$med $verdict"
done
over=$(tail -n +2 "$OUT" | awk -F'\t' '$8=="OVER"' | wc -l)
n=$(tail -n +2 "$OUT" | wc -l)
echo "sites=$n over=$over"
[ "$over" -eq 0 ]
