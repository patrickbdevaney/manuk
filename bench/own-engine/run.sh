#!/bin/bash
# Appends boa-0.22 rows to docs/sprint/w7/JS-SCORECARD.tsv (3 runs). strs(1M) is given 90 s and recorded as a timeout row if exceeded.
cd "$(dirname "$0")"; B=target/release/own-engine-bench; K=../js-scorecard/kernel.js
T=../../docs/sprint/w7/JS-SCORECARD.tsv; CV=${MANUK_CHROME_PIN:-145.0.7632.116}
for r in 1 2 3; do
 w(){ printf 'boa-0.22\t%s\t%s\t%s\t%s\t%s\n' "$1" "$r" "$2" "$3" "$CV" >> $T; }
 s=$(date +%s%N); $B empty >/tmp/e.out; e=$(date +%s%N)
 w empty_process_wall "$(python3 -c "print(round(($e-$s)/1e6,2))")" ms
 w empty_process_rss "$(grep rss /tmp/e.out|cut -f2)" MB
 $B realms > /tmp/r.out; w 50_realms "$(grep 50_realms_ms /tmp/r.out|cut -f2)" ms; w 50_realms_rss_delta "$(grep delta /tmp/r.out|cut -f2)" MB
 for k in "first_fib27:fib(27)" "first_strs20k:strs(20000)" "first_objs10k:objs(10000)" "long_fib34:fib(34)"; do
   v=$($B k $K "${k#*:}"|grep k_ms|cut -f2); w kernel_${k%%:*} "$v" ms; done
 v=$(timeout 90 $B k $K "strs(1000000)"|grep k_ms|cut -f2); [ -n "$v" ] && w kernel_long_strs1m "$v" ms || w kernel_long_strs1m ">90000(timeout)" ms
done
