#!/bin/bash
# usage: run.sh <label> [env...]; prints label peakKB psi taffy_sum
label=$1; shift
cp /dev/null /tmp/u1b9c.$label.err
psi=$(awk '/^some/{print $2}' /proc/pressure/memory)
env MANUK_LAYOUT_PROFILE=1 "$@" /home/patrickd/manuk/target/release/manuk render https://apnews.com/ --gui-path >/tmp/u1b9c.$label.out 2>/tmp/u1b9c.$label.err &
pid=$!; peak=0
while kill -0 $pid 2>/dev/null; do r=$(awk '/VmHWM/{print $2}' /proc/$pid/status 2>/dev/null); [ -n "$r" ] && [ "$r" -gt "$peak" ] && peak=$r; touch /home/patrickd/manuk/.git/sprint-working; sleep 0.5; done
t=$(sed 's/\x1b\[[0-9;]*m//g' /tmp/u1b9c.$label.err | grep -o 'taffy_ms=[0-9.]*' | cut -d= -f2 | awk '{s+=$1}END{print s}')
echo "$label peakKB=$peak $psi taffy_sum=$t"
