#!/usr/bin/env bash
# PEAK.1.4.b gate: a --fixtures page rendered with MANUK_OFFLINE=1 opens no non-loopback socket (strace connect count 0)
# and its 3-run wall band is < 5%; the same page with the switch off must connect out (red arm).
# usage: scripts/offline-gate.sh [page-rel-under-target/cpu-fixtures]   exit 0 green / 1 red
set -u
cd "$(dirname "$0")/.."
REL="${1:-p03/www.mobile.bg/index.html}"
BIN="${MANUK_BIN:-target/release/manuk}"
PORT=$((20000 + RANDOM % 19000))
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory target/cpu-fixtures >/dev/null 2>&1 &
SRV=$!; trap 'kill $SRV 2>/dev/null' EXIT
sleep 1
URL="http://127.0.0.1:$PORT/$REL"
ext() { grep -E 'connect\(' "$1" | grep -E 'AF_INET6?' | grep -vE '127\.[0-9]+\.[0-9]+\.[0-9]+|"::1"|"::"' | grep -vc 'ENOENT' ; }
echo "PSI cpu: $(head -1 /proc/pressure/cpu)"
run() { # $1=offline(1/0) $2=tag -> prints wall, writes strace to /tmp/og-$2.txt
  local t0=$(date +%s.%N)
  MANUK_OFFLINE=$1 strace -f -qq -e trace=connect -o "/tmp/og-$2.txt" "$BIN" render "$URL" --gui-path >/dev/null 2>&1
  echo "$(date +%s.%N) $t0" | awk '{printf "%.3f", $1-$2}'
}
ON=(); EXT_ON=0
for i in 1 2 3; do w=$(run 1 on$i); ON+=("$w"); EXT_ON=$((EXT_ON + $(ext /tmp/og-on$i.txt))); done
BAND=$(printf '%s\n' "${ON[@]}" | sort -n | awk '{a[NR]=$1} END{printf "%.2f", (a[NR]-a[1])/a[int((NR+1)/2)]*100}')
run 0 off >/dev/null; EXT_OFF=$(ext /tmp/og-off.txt)
echo "offline walls: ${ON[*]}  band%=$BAND  external connects: $EXT_ON"
echo "switch-off external connects (red arm): $EXT_OFF"
OK=1
[ "$EXT_ON" -eq 0 ] || OK=0
PSI=$(awk '/some/{split($3,a,"=");print a[2]}' /proc/pressure/cpu)
if awk -v p="$PSI" 'BEGIN{exit !(p<5)}'; then
  awk -v b="$BAND" 'BEGIN{exit !(b<5)}' || OK=0
else
  echo "band UNJUDGED: CPU PSI some avg60=$PSI >= 5 (judge the band on a quiet host, PEAK.1.4.c)"
fi
[ "$EXT_OFF" -gt 0 ] || { echo "red arm saw no external connect: gate cannot go red"; OK=0; }
[ $OK = 1 ] && { echo "OFFLINE GATE: GREEN"; exit 0; } || { echo "OFFLINE GATE: RED"; exit 1; }
