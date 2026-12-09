#!/bin/bash
# usage: run-t262.sh <test262-root> <file-list> <shard> <nshards> <out>
# Restarts the runner after a process-killing test (abort, stack overflow, OOM at 8 GB of address space). A test is
# recorded as "crash" only if it kills a FRESH runner (first test of that process), so memory or threads left behind by
# an earlier timed-out test cannot fail an innocent one.
ulimit -v 8000000; ulimit -c 0
B="$(cd "$(dirname "$0")" && pwd)/target/release/own-engine-nova"; root=$1; list=$2; sh=$3; n=$4; out=$5
total=$(awk -v s=$sh -v n=$n '(NR-1)%n==s' "$list" | wc -l); : > "$out"; : > "$out.err"
while :; do
  done_n=$(wc -l < "$out"); [ "$done_n" -ge "$total" ] && break
  touch "$(dirname "$B")/../../../../.git/sprint-working" 2>/dev/null
  $B t262 "$root" "$list" "$sh" "$n" "$done_n" >> "$out" 2>>"$out.err"
  m=$(wc -l < "$out"); [ "$m" -ge "$total" ] && break
  if [ "$m" -eq "$done_n" ]; then
    f=$(awk -v s=$sh -v n=$n '(NR-1)%n==s' "$list" | sed -n "$((m+1))p"); echo "FAIL $f :: crash" >> "$out"
  fi
done
