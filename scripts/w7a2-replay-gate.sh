#!/usr/bin/env bash
# W7.A2 gate: byte-identical replay over N runs on M pages. Each page in tests/fixtures/replay-pages is loaded live
# (--deterministic), recorded, then the server is KILLED and the page is replayed N times from the recording alone.
# PASS needs: every replay digest == the live digest, record-run == live, >=M pages, distinct pages give distinct
# digests (digest is not a constant), a flipped recorded body byte changes the digest for every page (can go red),
# and the wall-clock control (no --deterministic) is not stable on the clock page.
# usage: scripts/w7a2-replay-gate.sh [runs=10] [out.tsv]
set -u
cd "$(dirname "$0")/.."
touch .git/sprint-working
RUNS=${1:-10}; OUT=${2:-/dev/null}
BIN=./target/release/a11y-dump
SITE=tests/fixtures/replay-pages
W=$(mktemp -d); trap 'kill $SRV 2>/dev/null; rm -rf "$W"' EXIT
PORT=$((20000 + RANDOM % 20000))
( cd $SITE && exec python3 -m http.server $PORT --bind 127.0.0.1 >/dev/null 2>&1 ) & SRV=$!
for _ in $(seq 50); do curl -s -o /dev/null http://127.0.0.1:$PORT/ && break; sleep 0.1; done
export MANUK_STATE=$W/state
dig() { "$BIN" --deterministic "$@" 2>/dev/null | sha256sum | cut -c1-16; }
PAGES=$(cd $SITE && ls p*.html | sed 's/\.html$//')
declare -A LIVE REC
printf 'page\tlive\trecord\truns\tidentical\tmutated\tmutation_changed\tchrome_ver\n' > "$W/rows"
for p in $PAGES; do
  URL=http://127.0.0.1:$PORT/$p.html
  LIVE[$p]=$(dig "$URL"); REC[$p]=$(dig --record=$W/rec-$p "$URL")
done
kill $SRV; wait $SRV 2>/dev/null
fail=0; npages=0
for p in $PAGES; do
  URL=http://127.0.0.1:$PORT/$p.html; same=0
  for _ in $(seq "$RUNS"); do [ "$(dig --replay=$W/rec-$p "$URL")" = "${LIVE[$p]}" ] && same=$((same+1)); done
  [ "${REC[$p]}" = "${LIVE[$p]}" ] || fail=1
  [ "$same" = "$RUNS" ] || fail=1
  T=$(grep -l "<h1>" $W/rec-$p/bodies/* 2>/dev/null | head -1)
  if [ -z "$T" ]; then mut=NOBODY; chg=0; fail=1; else
    off=$(grep -bo "<h1>" "$T" | head -1 | cut -d: -f1); printf 'Q' | dd of="$T" bs=1 seek=$((off+4)) conv=notrunc 2>/dev/null
    mut=$(dig --replay=$W/rec-$p "$URL"); chg=0; [ "$mut" != "${LIVE[$p]}" ] && chg=1; [ $chg = 1 ] || fail=1
  fi
  npages=$((npages+1))
  printf '%s\t%s\t%s\t%s\t%s/%s\t%s\t%s\t%s\n' $p "${LIVE[$p]}" "${REC[$p]}" "$RUNS" "$same" "$RUNS" "$mut" "$chg" "${MANUK_CHROME_PIN:-}" >> "$W/rows"
done
DISTINCT=$(for p in $PAGES; do echo "${LIVE[$p]}"; done | sort -u | wc -l)
# wall-clock control on the clock page (needs a live server again)
( cd $SITE && exec python3 -m http.server $PORT --bind 127.0.0.1 >/dev/null 2>&1 ) & SRV=$!
for _ in $(seq 50); do curl -s -o /dev/null http://127.0.0.1:$PORT/ && break; sleep 0.1; done
CTL=$(for _ in 1 2 3 4 5; do "$BIN" http://127.0.0.1:$PORT/p01.html 2>/dev/null | sha256sum | cut -c1-16; sleep 0.2; done | sort -u | wc -l)
cat "$W/rows"; cp "$W/rows" "$OUT" 2>/dev/null
echo "pages=$npages runs_per_page=$RUNS total_replays=$((npages*RUNS)) distinct_page_digests=$DISTINCT wallclock_control_distinct_of_5=$CTL"
[ "$npages" -ge 10 ] && [ "$RUNS" -ge 10 ] || fail=1
[ "$DISTINCT" -ge 10 ] || { echo "note: distinct page digests <10"; fail=1; }
[ "$CTL" -gt 1 ] || { echo "note: control did not vary"; fail=1; }
[ $fail = 0 ] && { echo "PASS"; exit 0; }; echo "FAIL"; exit 1
