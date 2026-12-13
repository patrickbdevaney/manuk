#!/usr/bin/env bash
# W7.WALL.1: proves scripts/wall-bound.sh ends a hung gate by name and leaves no orphan Chrome (no build needed).
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d); FAIL=0
check() { if eval "$2"; then echo "  ✓ $1"; else echo "  ✗ $1"; FAIL=1; fi; }
export MANUK_WALL_HISTORY="$T/history" MANUK_WALL_HANG_DIR="$T/chrome"
touch .git/sprint-working 2>/dev/null

# shellcheck source=/dev/null
. scripts/wall-bound.sh

check "a passing gate keeps its output and status" '[ "$(bounded ok sh -c "echo a; echo b >&2" 2>&1)" = "$(printf "a\nb")" ]'
check "stderr stays separable"                     '[ "$(bounded ok sh -c "echo a; echo b >&2" 2>/dev/null)" = a ]'
bounded red sh -c 'exit 3' >/dev/null 2>&1; rc=$?
check "a failing gate keeps its own exit status"   '[ "$rc" -eq 3 ] && ! was_hung red'
t0=$SECONDS; x=$(bounded leak sh -c 'sleep 30 & echo done' 2>&1)
check "a leftover child holding stdout does not stall the wall" '[ "$x" = done ] && [ $((SECONDS - t0)) -lt 10 ]'
_wb_sweep "wall$$."

check "floor is 10 min with no history"            '[ "$(_wb_bound new 600)" -eq 600 ]'
for s in 100 110 400; do printf 'slow\t%s\tran\n' "$s"; done >> "$T/history"
printf 'slow\t9000\thung\n' >> "$T/history"
check "bound is 3 x p95, hung runs excluded"       '[ "$(_wb_bound slow 600)" -eq 1200 ]'

# A TERM to the wall takes the running gate with it.
( . scripts/wall-bound.sh; bounded ab sh -c 'sleep 77.13; :' ) >/dev/null 2>&1 & w=$!
sleep 2; kill -TERM "$w"; sleep 1
check "a TERM to the wall kills the running gate"  '! pgrep -f "sleep 77[.]13" >/dev/null'

# The hung gate, with real Chromes, one of which left the process group.
t0=$SECONDS
MANUK_WALL_HANG_GATE=P MANUK_WALL_BOUND_OVERRIDE=P=8 bounded P true >"$T/out" 2>"$T/err" 3>"$T/hung.msg"; rc=$?
took=$((SECONDS - t0))
sleep 1
check "the hung gate ends at its bound (${took}s of 8s)"  '[ "$rc" -eq 124 ] && [ "$took" -ge 8 ] && [ "$took" -le 25 ]'
check "it is named"                                        'grep -q "HUNG: gate P exceeded its 8s bound" "$T/hung.msg" && was_hung P'
check "both Chromes really started"                        '[ -d "$T/chrome/in-group" ] && [ -d "$T/chrome/escaped" ]'
check "no orphan Chrome"                                   '! pgrep -f -- "$T/chrome/" >/dev/null'
wall_bound_report > "$T/report"; rep=$?
check "the report is red and names the gate"               '[ "$rep" -eq 1 ] && grep -q "gate P HUNG" "$T/report"'

pkill -KILL -f -- "$T/chrome/" 2>/dev/null
rm -rf "$T" "$_WB_DIR"
exit "$FAIL"
