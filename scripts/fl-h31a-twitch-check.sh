#!/usr/bin/env bash
# FL.H3.1.a gate: `manuk render https://www.twitch.tv/ --gui-path` must show neither the Kasada
# `TextEncoder` TypeError nor the load-budget warning, and the rendered text must carry >=200 words.
# Usage: scripts/fl-h31a-twitch-check.sh [manuk-binary] [url]   (chrome_ver=145.0.7632.116 for the reference)
set -u
BIN=${1:-target/release/manuk}; URL=${2:-https://www.twitch.tv/}
ERR=$(mktemp); OUT=$(mktemp)
timeout 180 "$BIN" render "$URL" --gui-path --width 1280 --height 720 >"$OUT" 2>"$ERR"
sed -i 's/\x1b\[[0-9;]*m//g' "$ERR"
fail=0
grep -q 'TextEncoder' "$ERR" && { echo "RED: TextEncoder TypeError present"; fail=1; }
grep -q 'load budget' "$ERR" && { echo "RED: load budget warning present"; fail=1; }
H=$(grep -oE 'content height [0-9]+' "$OUT" | grep -oE '[0-9]+')
echo "content_height=${H:-?}"
WORDS=$(grep -oE 'visible_words=[0-9]+' "$OUT" | head -1 | cut -d= -f2)
echo "visible_words=${WORDS:-?}"
[ "${WORDS:-0}" -ge 200 ] || { echo "RED: visible words ${WORDS:-0} < 200"; fail=1; }
[ $fail = 0 ] && echo "GREEN" || echo "RED"
exit $fail
