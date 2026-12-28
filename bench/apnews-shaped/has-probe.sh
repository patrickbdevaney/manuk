#!/usr/bin/env bash
# USABLE.1.b.a.a.a.b.b.a.a.a.a.b gate: one-class toggle on the apnews-SHAPED fixture (NOT apnews); median per-pass
# cascade has_ms+recover_ms must be <= LIMIT_MS (40; was ~255 with MANUK_NO_HAS_MEMO=1, the red mutant), and the PNG
# must equal the MANUK_NO_HAS_MEMO=1 one. ROUNDS (default 12) toggles of one element, one layout read per round.
set -u
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"
touch "$root/.git/sprint-working" 2>/dev/null
bin="${MANUK_BIN:-$root/target/release/manuk}"; limit="${LIMIT_MS:-40}"; work="${WORK_DIR:-/tmp/apnews-shaped}"; rounds="${ROUNDS:-12}"
python3 -I "$here/gen.py" "$work" >/dev/null || exit 2
python3 -I - "$work" "$rounds" <<'PY'
import sys
p=sys.argv[1]+"/index.html"; s=open(p).read()
i=s.rfind("<script>"); j=s.rfind("</script>")
js="<script>var e=document.querySelector('article')||document.body.firstElementChild;for(var i=0;i<%s;i++){e.classList.toggle('pp');document.body.offsetHeight;}</script>"%sys.argv[2]
s=s[:i]+js+s[j+9:]
s=s.replace("</head>","<style>.pp{color:#c00}</style></head>",1)
open(sys.argv[1]+"/toggle.html","w").write(s)
PY
run(){ env "$@" MANUK_CASCADE_PROFILE=1 timeout 600 "$bin" render "file://$work/toggle.html" --gui-path -o "$work/$OUT.png" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$work/$OUT.log"; }
OUT=h_new run X=1
OUT=h_off run MANUK_NO_HAS_MEMO=1
# the render is bimodal even with the memo off (see toggle-probe.sh): sample the reference 3x more, match ANY
for k in 1 2 3; do OUT=h_off$k run MANUK_NO_HAS_MEMO=1; done
# first line is the cold pass (no memo yet); the bar is the median of the rest
read n med < <(grep "CASCADE PHASES" "$work/h_new.log" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    a=re.search(r"[ ]has_ms=([0-9.]+)",l); b=re.search(r"[ ]recover_ms=([0-9.]+)",l)
    if a and b: v.append(float(a.group(1))+float(b.group(1)))
v.sort(); print(len(v), v[len(v)//2] if v else -1)')
echo "warm_passes=$n median_has+recover_ms=$med limit=$limit chrome_ver=${MANUK_CHROME_PIN:-unset}"
fail=0
[ "$n" -gt 0 ] || { echo "RED: no CASCADE PHASES lines"; fail=1; }
awk -v m="$med" -v l="$limit" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: median $med > $limit"; fail=1; }
# USABLE.1.b…b.a.a: the warm-pass stage fields must be present and leave unattributed_ms <= UNATTR_MS (5)
read un miss < <(grep "CASCADE PHASES" "$work/h_new.log" | tail -n +2 | python3 -I -c '
import re,sys
need=["setup_ms","index_ms","plan_ms","walk_other_ms","post_ms","minimal_ms","element_ms"]
v=[];miss=0
for l in sys.stdin:
    u=re.search(r"[ ]unattributed_ms=([0-9.]+)",l)
    if not u or any(not re.search(r"[ ]"+f+"=",l) for f in need): miss+=1; continue
    v.append(float(u.group(1)))
v.sort(); print(v[len(v)//2] if v else -1, miss)')
echo "median_unattributed_ms=$un lines_missing_fields=$miss limit=${UNATTR_MS:-5}"
{ awk -v m="$un" -v l="${UNATTR_MS:-5}" 'BEGIN{exit !(m>=0 && m<=l)}' && [ "$miss" = 0 ]; } || { echo "RED: unattributed $un / missing fields $miss"; fail=1; }
# USABLE.1.b…b.a.a.a: warm-pass setup_ms+post_ms (per-pass sheet re-parse + StyleMap/fold walks) median <= SP_MS (10).
# Red mutant: MANUK_NO_SHEET_CACHE=1 (setup ~11 ms again).
sp_med(){ grep "CASCADE PHASES" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    a=re.search(r"[ ]setup_ms=([0-9.]+)",l); b=re.search(r"[ ]post_ms=([0-9.]+)",l)
    if a and b: v.append(float(a.group(1))+float(b.group(1)))
v.sort(); print(v[len(v)//2] if v else -1)'; }
sp=$(sp_med "$work/h_new.log")
echo "median_setup+post_ms=$sp limit=${SP_MS:-10}"
awk -v m="$sp" -v l="${SP_MS:-10}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: setup+post $sp > ${SP_MS:-10}"; fail=1; }
# USABLE.1.b…b.a.b.c.c.b: warm-pass post_ms alone (fingerprint table kept as a list, fold/legacy-align scans answered
# by recovery's flags) median <= POST_MS (2; ~2.1 before, ~0.9 after). Red mutant: MANUK_NO_POST_LEAN=1.
post_med(){ grep "CASCADE PHASES" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=sorted(float(m.group(1)) for l in sys.stdin for m in [re.search(r"[ ]post_ms=([0-9.]+)",l)] if m)
print(v[len(v)//2] if v else -1)'; }
pm=$(post_med "$work/h_new.log")
echo "median_post_ms=$pm limit=${POST_MS:-2}"
awk -v m="$pm" -v l="${POST_MS:-2}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: post $pm > ${POST_MS:-2}"; fail=1; }
OUT=h_nolean run MANUK_NO_POST_LEAN=1
echo "nolean_median_post_ms=$(post_med "$work/h_nolean.log") (red mutant, informational)"
# USABLE.1.b…b.a.a.a.a.b.a.b.a: a warm toggle that changed only the text colour must not re-lay-out the page. Per warm
# pass (a CASCADE PHASES line opens a pass; the first is the cold one) sum the layout total_ms lines; the median over
# passes (0 when the pass skipped layout) must be <= LAYOUT_MS (10). Red mutant: MANUK_NO_COLOR_PATCH=1 (~50 ms again).
lay_med(){ python3 -I -c '
import re,sys
passes=[]
for l in open(sys.argv[1],errors="replace"):
    if "CASCADE PHASES" in l: passes.append(0.0)
    else:
        m=re.search(r"[ ]total_ms=([0-9.]+)",l)
        if m and passes: passes[-1]+=float(m.group(1))
v=sorted(passes[1:]); print(len(v), v[len(v)//2] if v else -1)' "$1"; }
OUT=h_lay run MANUK_LAYOUT_PROFILE=1
read ln lm < <(lay_med "$work/h_lay.log")
echo "warm_passes_layout=$ln median_layout_total_ms=$lm limit=${LAYOUT_MS:-10}"
awk -v m="$lm" -v l="${LAYOUT_MS:-10}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: layout median $lm > ${LAYOUT_MS:-10}"; fail=1; }
# the patched tree must paint what a real layout paints: compare with the colour patch off (bimodal render: match any of 3)
same_cp=0; for k in 1 2 3; do OUT=h_nocp$k run MANUK_NO_COLOR_PATCH=1; cmp -s "$work/h_new.png" "$work/h_nocp$k.png" && same_cp=1; done
[ $same_cp = 1 ] || { echo "RED: PNG differs from MANUK_NO_COLOR_PATCH=1"; fail=1; }
same=0; for f in h_off h_off1 h_off2 h_off3; do cmp -s "$work/h_new.png" "$work/$f.png" && same=1; done
# the render is bimodal (two PNGs, either arm can land in either): when the first four references all fell in the other
# mode, draw up to 8 more before calling it a difference
refs="h_off h_off1 h_off2 h_off3"
for k in 4 5 6 7 8 9 10 11; do
  [ $same = 1 ] && break
  OUT=h_off$k run MANUK_NO_HAS_MEMO=1; refs="$refs h_off$k"
  cmp -s "$work/h_new.png" "$work/h_off$k.png" && same=1
done
# USABLE.1.b…b.a.a.a.a.b.a.b.b: warm-pass setup_ms+index_ms (RuleIndex/PseudoIndex rebuilt per pass) median <= SI_MS (0.5; the bypass costs ~1.2).
# Red mutant: MANUK_NO_INDEX_CACHE=1 (index rebuilt every pass).
si_med(){ grep "CASCADE PHASES" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    a=re.search(r"[ ]setup_ms=([0-9.]+)",l); b=re.search(r"[ ]index_ms=([0-9.]+)",l)
    if a and b: v.append(float(a.group(1))+float(b.group(1)))
v.sort(); print(v[len(v)//2] if v else -1)'; }
si=$(si_med "$work/h_new.log")
echo "median_setup+index_ms=$si limit=${SI_MS:-0.5}"
awk -v m="$si" -v l="${SI_MS:-0.5}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: setup+index $si > ${SI_MS:-0.5}"; fail=1; }
OUT=h_noidx run MANUK_NO_INDEX_CACHE=1
echo "nocache_median_setup+index_ms=$(si_med "$work/h_noidx.log") (red mutant, informational)"
same_ix=$same; for f in $refs; do cmp -s "$work/h_new.png" "$work/$f.png" && same_ix=1; done; cmp -s "$work/h_new.png" "$work/h_noidx.png" && same_ix=1
same_pl=0; for f in $refs; do cmp -s "$work/h_nolean.png" "$work/$f.png" && same_pl=1; done; cmp -s "$work/h_new.png" "$work/h_nolean.png" && same_pl=1
[ $same_pl = 1 ] || { echo "RED: PNG differs between post-lean on/off and NO_HAS_MEMO"; fail=1; }
[ $same_ix = 1 ] || { echo "RED: PNG differs from index-cache-off/NO_HAS_MEMO"; fail=1; }
# USABLE.1.b…b.a.a.a.a.b.a.a.a.a: warm-pass minimal_ms+element_ms (the minimal cascade's rule index kept across passes, its
# candidate rules pre-filtered by ancestor Bloom tokens) median <= ME_MS (5; 22.4 at 7b997577d, 3.4 at 6380699d7; the nocache mutant is 10.1 so 5 is the tightest bar it fails). Red mutant: MANUK_NO_MIN_INDEX_CACHE=1.
me_med(){ grep "CASCADE PHASES" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    a=re.search(r"[ ]minimal_ms=([0-9.]+)",l); b=re.search(r"[ ]element_ms=([0-9.]+)",l)
    if a and b: v.append(float(a.group(1))+float(b.group(1)))
v.sort(); print(v[len(v)//2] if v else -1)'; }
me=$(me_med "$work/h_new.log")
echo "median_minimal+element_ms=$me limit=${ME_MS:-5}"
awk -v m="$me" -v l="${ME_MS:-5}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: minimal+element $me > ${ME_MS:-5}"; fail=1; }
OUT=h_nomin run MANUK_NO_MIN_INDEX_CACHE=1
echo "nocache_median_minimal+element_ms=$(me_med "$work/h_nomin.log") (red mutant, informational)"
same_mi=0; for f in $refs; do cmp -s "$work/h_new.png" "$work/$f.png" && same_mi=1; done; cmp -s "$work/h_new.png" "$work/h_nomin.png" && same_mi=1
[ $same_mi = 1 ] || { echo "RED: PNG differs from min-index-cache-off/NO_HAS_MEMO"; fail=1; }
# USABLE.1.b…b.a.a.a.a.b.a.b.b.a.a: a class toggle of one element must not make every later sibling a restyle root
# (expansion gated on the changed node's left-compound relevance). Median MINTRACE roots over warm passes <= ROOTS_MAX (5;
# 179 before). Red mutant: MANUK_NO_LEFT_REL=1 (every later sibling a candidate again).
roots_med(){ grep "MINTRACE" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    a=re.search(r"[ ]roots=([0-9]+)",l)
    if a: v.append(int(a.group(1)))
v.sort(); print(v[len(v)//2] if v else -1)'; }
OUT=h_roots run MANUK_INCR_TRACE=1
rm_=$(roots_med "$work/h_roots.log")
echo "median_mintrace_roots=$rm_ limit=${ROOTS_MAX:-5}"
awk -v m="$rm_" -v l="${ROOTS_MAX:-5}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: roots $rm_ > ${ROOTS_MAX:-5}"; fail=1; }
OUT=h_noleft run MANUK_INCR_TRACE=1 MANUK_NO_LEFT_REL=1
echo "noleftrel_median_mintrace_roots=$(roots_med "$work/h_noleft.log") (red mutant, informational)"
# USABLE.1.b…b.a.a.a.a.a: the rest of the warm one-toggle cascade, pseudo_ms+plan_ms+has_ms+recover_ms, median over warm
# passes <= PHR_MS (20; 22-25 at 34b4b2016, ~13 at 1034c942a). Red mutant: MANUK_NO_HAS_MEMO=1 (has+recover ~250 again).
phr_med(){ grep "CASCADE PHASES" "$1" | tail -n +2 | python3 -I -c '
import re,sys
v=[]
for l in sys.stdin:
    m=[re.search(r"[ ]"+k+r"=([0-9.]+)",l) for k in ("pseudo_ms","plan_ms","has_ms","recover_ms")]
    if all(m): v.append(sum(float(x.group(1)) for x in m))
v.sort(); print(v[len(v)//2] if v else -1)'; }
phr=$(phr_med "$work/h_new.log")
echo "median_pseudo+plan+has+recover_ms=$phr limit=${PHR_MS:-20} nomemo=$(phr_med "$work/h_off.log") (red mutant, informational)"
awk -v m="$phr" -v l="${PHR_MS:-20}" 'BEGIN{exit !(m>=0 && m<=l)}' || { echo "RED: pseudo+plan+has+recover $phr > ${PHR_MS:-20}"; fail=1; }
[ $same = 1 ] || { echo "RED: PNG differs from NO_HAS_MEMO"; fail=1; }
[ $fail = 0 ] && echo GREEN; exit $fail
