#!/usr/bin/env bash
# USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b.b gate: peak-RSS cost of the solve-memo Site::Block entries on the apnews-SHAPED
# fixture (NOT apnews). 3 interleaved runs per arm: memo ON (default) vs MANUK_NO_SOLVE_MEMO=1, same one-class-toggle
# page as toggle-probe.sh. Peak RSS = /usr/bin/time -v "Maximum resident set size". Delta = median(on) - median(off).
# Red when delta > LIMIT_MB (500). Mutant: LIMIT_MB=1 must turn it RED.
# PSI (/proc/pressure/memory some avg10) is sampled before and after every run; a run taken while some avg10 > PSI_MAX
# is flagged INVALID and makes the gate fail (memory-pressure timings and RSS are not comparable).
# Run inside a systemd scope so oomd cannot kill the agent scope:
#   systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=2G -p OOMPolicy=kill bench/apnews-shaped/rss-probe.sh
set -u
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"
touch "$root/.git/sprint-working" 2>/dev/null
bin="${MANUK_BIN:-$root/target/release/manuk}"; limit="${LIMIT_MB:-500}"; psimax="${PSI_MAX:-1.00}"
work="${WORK_DIR:-/tmp/apnews-shaped}"; runs="${RUNS:-3}"
[ -x "$bin" ] || { echo "RED: no binary at $bin"; exit 2; }
[ -f "$work/index.html" ] || python3 -I "$here/gen.py" "$work" >/dev/null || exit 2
python3 -I - "$work" <<'PY'
import sys
p=sys.argv[1]+"/index.html"; s=open(p).read()
i=s.rfind("<script>"); j=s.rfind("</script>")
js="<script>var e=document.querySelector('article')||document.body.firstElementChild;for(var i=0;i<12;i++){e.classList.toggle('pp');document.body.offsetHeight;}</script>"
s=s[:i]+js+s[j+9:]
s=s.replace("</head>","<style>.pp{color:#c00}</style></head>",1)
open(sys.argv[1]+"/rss-toggle.html","w").write(s)
PY
psi(){ awk '/^some/{sub("avg10=","",$2); print $2}' /proc/pressure/memory; }
out="$work/rss"; mkdir -p "$out"; rm -f "$out"/*.txt
bad=0
for k in $(seq 1 "$runs"); do
  for arm in on off; do
    if [ "$arm" = on ]; then envs=(X=1); else envs=(MANUK_NO_SOLVE_MEMO=1); fi
    p0=$(psi)
    /usr/bin/time -v -o "$out/$arm.$k.time" env "${envs[@]}" timeout 300 "$bin" render "file://$work/rss-toggle.html" --gui-path -o "$out/$arm.$k.png" >"$out/$arm.$k.log" 2>&1
    rc=$?
    p1=$(psi)
    rss=$(awk -F': *' '/Maximum resident set size/{print $2}' "$out/$arm.$k.time")
    inv=0
    awk -v a="$p0" -v b="$p1" -v m="$psimax" 'BEGIN{exit !(a>m || b>m)}' && inv=1
    echo "run=$k arm=$arm rc=$rc peak_rss_kb=${rss:-NA} psi_some_avg10_before=$p0 after=$p1 psi_invalid=$inv"
    { [ "$rc" = 0 ] && [ -n "$rss" ]; } || bad=1
    [ "$inv" = 1 ] && bad=1
  done
done
on=$(for k in $(seq 1 "$runs"); do awk -F': *' '/Maximum resident set size/{print $2}' "$out/on.$k.time"; done | sort -n | awk '{a[NR]=$1}END{print a[int((NR+1)/2)]}')
off=$(for k in $(seq 1 "$runs"); do awk -F': *' '/Maximum resident set size/{print $2}' "$out/off.$k.time"; done | sort -n | awk '{a[NR]=$1}END{print a[int((NR+1)/2)]}')
delta_mb=$(awk -v a="${on:-0}" -v b="${off:-0}" 'BEGIN{printf "%.1f", (a-b)/1024}')
echo "median_peak_rss_mb on=$(awk -v a="${on:-0}" 'BEGIN{printf "%.1f", a/1024}') off=$(awk -v b="${off:-0}" 'BEGIN{printf "%.1f", b/1024}') delta_mb=$delta_mb limit_mb=$limit chrome_ver=${MANUK_CHROME_PIN:-unset}"
# Informational only: the fixture render is bimodal even with the memo off (see README), so a PNG difference is not a failure here.
cmp -s "$out/on.1.png" "$out/off.1.png" && echo "png on.1 == off.1: yes" || echo "png on.1 != off.1 (fixture render is bimodal; informational)"
fail=$bad
awk -v d="$delta_mb" -v l="$limit" 'BEGIN{exit !(d+0 <= l+0)}' || { echo "RED: delta ${delta_mb} MB > ${limit} MB"; fail=1; }
[ $fail = 0 ] && echo GREEN; exit $fail
