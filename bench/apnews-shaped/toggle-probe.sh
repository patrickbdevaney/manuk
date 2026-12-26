#!/usr/bin/env bash
# USABLE.1.b.a.a.a.b.b.a.a.a.a.a.a gate: per-pass layout total_ms of a one-class toggle on the apnews-SHAPED
# fixture; median must be <= LIMIT_MS (100), and the rendered PNG must equal the MANUK_NO_SOLVE_MEMO=1 one.
# USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b.a tightened it to 40 (style ptr_eq fast path + Fx fingerprints; MANUK_NO_STYLE_PTR_EQ=1 is a second mutant).
# USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b tightened the bar to 60: `MANUK_NO_SOLVE_MEMO=1` (median ~93) is the red mutant. NOT apnews.
set -u
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"
touch "$root/.git/sprint-working" 2>/dev/null
bin="${MANUK_BIN:-$root/target/release/manuk}"; limit="${LIMIT_MS:-40}"; work="${WORK_DIR:-/tmp/apnews-shaped}"
python3 -I "$here/gen.py" "$work" >/dev/null || exit 2
python3 -I - "$work" <<'PY'
import re,sys
p=sys.argv[1]+"/index.html"; s=open(p).read()
i=s.rfind("<script>"); j=s.rfind("</script>")
js="<script>var e=document.querySelector('article')||document.body.firstElementChild;for(var i=0;i<12;i++){e.classList.toggle('pp');document.body.offsetHeight;}</script>"
s=s[:i]+js+s[j+9:]
s=s.replace("</head>","<style>.pp{color:#c00}</style></head>",1)
open(sys.argv[1]+"/toggle.html","w").write(s)
PY
run(){ env "$@" MANUK_LAYOUT_PROFILE=1 timeout 300 "$bin" render "file://$work/toggle.html" --gui-path -o "$work/$OUT.png" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$work/$OUT.log"; }
OUT=t_new run X=1
OUT=t_off run MANUK_NO_SOLVE_MEMO=1
# The render is bimodal even with the memo OFF (two PNGs, ~50/50, differing in x 8..366 y 27..2599 - measured
# 2026-12-26, independent of the memo), so the memo-off reference is sampled 4x and the memo-on PNG must equal ANY of them.
for k in 1 2 3; do OUT=t_off$k run MANUK_NO_SOLVE_MEMO=1; done
med=$(grep -o 'total_ms=[0-9.]*' "$work/t_new.log" | cut -d= -f2 | sort -n | awk '{a[NR]=$1}END{if(NR)print a[int((NR+1)/2)]; else print -1}')
n=$(grep -c 'total_ms=' "$work/t_new.log")
echo "passes=$n median_total_ms=$med limit=$limit chrome_ver=${MANUK_CHROME_PIN:-unset}"
fail=0
[ "$n" -gt 0 ] || { echo "RED: no layout profile lines"; fail=1; }
awk -v m="$med" -v l="$limit" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: median $med > $limit"; fail=1; }
same=0; for f in t_off t_off1 t_off2 t_off3; do cmp -s "$work/t_new.png" "$work/$f.png" && same=1; done
[ $same = 1 ] || { echo "RED: output differs from NO_SOLVE_MEMO"; fail=1; }
[ $fail = 0 ] && echo GREEN; exit $fail
