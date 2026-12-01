#!/usr/bin/env bash
# Fetch the all 265 sites (>=200 usually reachable) of the oracle corpus as raw HTML into $1 (default /tmp/manuk-h5-corpus)
# for the W7.O1 html5ever-fork differential (MANUK_H5_CORPUS=<dir> cargo test -p manuk-html5ever --test oracle).
set -u
cd "$(dirname "$0")/.."
D=${1:-/tmp/manuk-h5-corpus}; mkdir -p "$D"
grep -v '^#' docs/bench/oracle-corpus.txt | awk 'NF{print $2}' | head -265 | nl -w3 -nrz |
  xargs -P8 -L1 sh -c 'curl -sL --max-time 20 --max-filesize 5000000 -A "Mozilla/5.0" -o "'"$D"'/$0.html" "$1" || rm -f "'"$D"'/$0.html"'
find "$D" -size -200c -delete
echo "fetched $(ls "$D" | wc -l) pages into $D"
