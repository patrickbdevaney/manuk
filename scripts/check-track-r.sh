#!/usr/bin/env bash
# W7.T0 gate: TRACK-R.md must (a) carry the switch criteria unchanged from the source doc, (b) state the crate-total
# mozjs:: and unsafe counts that the tree actually has (drift => red), (c) contain trait sketch + costed choice.
set -u
D=docs/sprint/w7/TRACK-R.md; S=docs/ENGINEERING-SYNTHESIS.md; rc=0
crit='≥97% test262 · Speedometer within 2× of mozjs · zero P0'
grep -qF "$crit" "$S" || { echo "RED: source criteria moved"; rc=1; }
grep -qF "$crit" "$D" || { echo "RED: criteria not copied unchanged"; rc=1; }
m=$(cat engine/js/src/*.rs | grep -c 'mozjs::'); u=$(cat engine/js/src/*.rs | grep -cE '\bunsafe\b')
grep -qF "**$m**" "$D" || { echo "RED: doc mozjs total != tree ($m)"; rc=1; }
grep -qF "**$u**" "$D" || { echo "RED: doc unsafe total != tree ($u)"; rc=1; }
for h in 'pub trait JsEngine' 'ClassSpec' 'Choice:' 'fork Boa'; do grep -qiF "$h" "$D" || { echo "RED: missing $h"; rc=1; }; done
[ $rc = 0 ] && echo "GREEN: m=$m u=$u"; exit $rc
