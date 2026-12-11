#!/usr/bin/env bash
# W7.H7.a.a gate: manuk frame-bench p95 <= 16.7 ms on duckduckgo (h01), bing (h02), gitlab (h37).
# usage: scripts/h7aa-gate.sh [manuk-binary] [runs]   -- median-of-runs p95 per site; exit 1 if any over.
# Live sites, CPU paint cost of one scrolled 1280x720 viewport (no present). Rows are printed as TSV and
# appended to docs/sprint/w7/H7AA-FRAME.tsv when H7AA_RECORD=1.
set -u
BIN=${1:-target/release/manuk}
RUNS=${2:-3}
BAR=16.7
CHROME_VER=${MANUK_CHROME_PIN:-145.0.7632.116}
fail=0
for row in "h01 https://duckduckgo.com/" "h02 https://www.bing.com/" "h37 https://gitlab.com/"; do
  set -- $row
  id=$1; url=$2
  vals=()
  for _ in $(seq "$RUNS"); do
    v=$("$BIN" frame-bench "$url" --width 1280 --frames 60 2>/dev/null | sed -n 's/.*p95_ms=\([0-9.]*\).*/\1/p')
    vals+=("${v:-999}")
  done
  med=$(printf '%s\n' "${vals[@]}" | sort -n | sed -n "$(( (RUNS + 1) / 2 ))p")
  verdict=PASS; if awk "BEGIN{exit !($med > $BAR)}"; then verdict=OVER; fail=1; fi
  line=$(printf '%s\t%s\t%s\t%s\t%s\t%s' "$(date -u +%FT%T)" "$id" "$url" "$CHROME_VER" "${vals[*]}" "$med $verdict")
  echo "$line"
  [ "${H7AA_RECORD:-0}" = 1 ] && echo "$line" >> docs/sprint/w7/H7AA-FRAME.tsv
done
exit $fail
