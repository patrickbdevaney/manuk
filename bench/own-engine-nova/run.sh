#!/bin/bash
# Appends nova-1.0.0 rows, and the fork rows of both own-engine arms, to docs/sprint/w7/JS-SCORECARD.tsv (3 runs).
# Same rows, kernels and 90 s cap as bench/own-engine/run.sh.
cd "$(dirname "$0")"; B=target/release/own-engine-nova; K=../js-scorecard/kernel.js
T=../../docs/sprint/w7/JS-SCORECARD.tsv; CV=${MANUK_CHROME_PIN:?set MANUK_CHROME_PIN}
for r in 1 2 3; do
 touch ../../.git/sprint-working 2>/dev/null
 E=nova-1.0.0; w(){ [ -n "$2" ] || { echo "RED: no value for $E $1 run $r" >&2; exit 1; }; printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$E" "$1" "$r" "$2" "$3" "$CV" >> $T; }
 s=$(date +%s%N); $B empty >/tmp/e.out; e=$(date +%s%N)
 w empty_process_wall "$(python3 -c "print(round(($e-$s)/1e6,2))")" ms
 w empty_process_rss "$(grep rss /tmp/e.out|cut -f2)" MB
 $B realms > /tmp/r.out; w 50_realms "$(grep 50_realms_ms /tmp/r.out|cut -f2)" ms; w 50_realms_rss_delta "$(grep delta /tmp/r.out|cut -f2)" MB
 for k in "first_fib27:fib(27)" "first_strs20k:strs(20000)" "first_objs10k:objs(10000)" "long_fib34:fib(34)" "long_strs1m:strs(1000000)"; do
   o=$(timeout 90 $B k $K "${k#*:}"); rc=$?
   if grep -q k_err <<<"$o"; then w kernel_${k%%:*} "ERROR" ms
   elif [ $rc = 124 ]; then w kernel_${k%%:*} ">90000(timeout)" ms
   else w kernel_${k%%:*} "$(grep k_ms <<<"$o"|cut -f2)" ms; fi; done
 for e2 in "nova-1.0.0:target/release/fork" "boa-0.22:../own-engine/target/release/fork"; do
   E=${e2%%:*}; ${e2#*:} $K 3 > /tmp/f.out || { echo "RED: fork $E" >&2; exit 1; }
   w fork_child_us_mean "$(grep ^fork_child_us /tmp/f.out|cut -f2)" us
   w fork_child_private_dirty_kb_mean "$(grep private /tmp/f.out|cut -f2)" KB; done
done
