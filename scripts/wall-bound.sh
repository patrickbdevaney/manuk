# Sourced by verify.sh (W7.WALL.1): no wall gate may hang.
#
#   bounded [--build] <gate-name> <command...>
#
# Runs the command with a wall-time bound of max(3 x p95 of that gate's recent runs, 10 min) — 30 min for
# --build steps, which compile from a possibly cold cache. On expiry the whole process tree is killed (Chrome
# included), the gate is named on stderr and recorded, and the status is 124. It bounds TIME only: the
# command, its output and its exit status are otherwise the caller's to judge, exactly as before.
#
# Test hooks (scripts/wall-bound-test.sh):
#   MANUK_WALL_HANG_GATE=<name>        that gate runs scripts/wall-hang-fixture.sh (never returns) instead
#   MANUK_WALL_BOUND_OVERRIDE=<name>=<secs>   that gate's bound, so a proof does not take ten minutes

_WB_DIR="$(mktemp -d)"
_WB_SELF="$$"
_WB_HISTORY="${MANUK_WALL_HISTORY:-$(git rev-parse --git-dir 2>/dev/null || echo .git)/manuk-gate-seconds}"
_WB_FIXTURE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/wall-hang-fixture.sh"
: > "$_WB_DIR/hung"; : > "$_WB_DIR/times"
exec 3>&2   # the HUNG line must reach the operator even when the caller captured the gate's stderr

# Kill a gate: everything in its session plus everything descended from it (a child that left with setsid is
# still a child). Each is STOPPED first and the list re-read until it stops growing, so nothing forks away
# between the look and the kill. Chrome overwrites its own environment block, so this cannot go by env tag.
_wb_kill_tree() {  # _wb_kill_tree <session-leader-pid>
  local seen="" now i
  for i in 1 2 3 4 5 6; do
    now=$(ps -e -o pid=,ppid=,sid= | awk -v r="$1" '
      { par[$1]=$2; if ($1==r || $3==r) t[$1]=1 }
      END { do { n=0; for (p in par) if (!(p in t) && (par[p] in t)) { t[p]=1; n++ } } while (n); for (p in t) print p }' | sort -n)
    [ "$now" = "$seen" ] && break
    seen=$now
    # shellcheck disable=SC2086
    [ -n "$seen" ] && kill -STOP $seen 2>/dev/null
  done
  # shellcheck disable=SC2086
  [ -n "$seen" ] && kill -KILL $seen 2>/dev/null
}

# A second net for what was both orphaned and out of the session before the bound fired: it still inherited
# the gate's tag (unless it rewrote its environment). $1 is a tag or a tag prefix.
_wb_sweep() {
  local f p
  for f in $(grep -lsz -- "^MANUK_GATE_TAG=$1" /proc/[0-9]*/environ 2>/dev/null); do
    p=${f#/proc/}; kill -KILL "${p%/environ}" 2>/dev/null
  done
}

_wb_bound() {  # _wb_bound <name> <floor> → seconds
  local p95 b
  case "${MANUK_WALL_BOUND_OVERRIDE:-}" in "$1="*) echo "${MANUK_WALL_BOUND_OVERRIDE#*=}"; return ;; esac
  p95=$(awk -F'\t' -v g="$1" '$1==g && $3=="ran"{print $2}' "$_WB_HISTORY" 2>/dev/null | tail -20 | sort -n \
    | awk '{a[NR]=$1} END{if(NR){i=int(NR*0.95); if(i<NR*0.95)i++; print a[i]}}')
  b=$(( 3 * ${p95:-0} ))
  [ "$b" -gt "$2" ] && echo "$b" || echo "$2"
}

bounded() {
  local floor=600
  if [ "$1" = --build ]; then floor=1800; shift; fi
  local name="$1"; shift
  local bound tag out err fired rc=0 t0 secs pid watch merged=0 verdict=ran
  bound=$(_wb_bound "$name" "$floor")
  [ "${MANUK_WALL_HANG_GATE:-}" = "$name" ] && set -- bash "$_WB_FIXTURE"
  tag="wall${_WB_SELF}.${BASHPID}.${RANDOM}"
  out="$_WB_DIR/$tag.out"; err="$_WB_DIR/$tag.err"; fired="$_WB_DIR/$tag.fired"
  [ /dev/fd/1 -ef /dev/fd/2 ] && merged=1   # the caller said 2>&1: keep the two streams interleaved
  t0=$SECONDS
  # Output goes to FILES, not the caller's pipe: a leftover grandchild holding the pipe open would hang a
  # `$(…)` long after the gate itself had exited. setsid makes $! the leader of the gate's own session.
  if [ "$merged" -eq 1 ]; then
    MANUK_GATE_TAG="$tag" setsid "$@" >"$out" 2>&1 3>&- &
  else
    MANUK_GATE_TAG="$tag" setsid "$@" >"$out" 2>"$err" 3>&- &
  fi
  pid=$!
  ( sleep "$bound" & s=$!; trap 'kill $s 2>/dev/null; exit 0' TERM; wait "$s"; trap '' TERM
    : > "$fired"; _wb_kill_tree "$pid"; _wb_sweep "$tag" ) >/dev/null 2>&1 3>&- &
  watch=$!
  echo "$pid $watch" > "$_WB_DIR/$tag.pid"
  wait "$pid" 2>/dev/null || rc=$?
  [ -e "$fired" ] || kill "$watch" 2>/dev/null
  wait "$watch" 2>/dev/null
  rm -f "$_WB_DIR/$tag.pid"
  secs=$(( SECONDS - t0 ))
  if [ -e "$fired" ]; then
    rc=124; verdict=hung; rm -f "$fired"
    printf '%s\t%s\n' "$name" "$bound" >> "$_WB_DIR/hung"
    printf '  \033[31m✗ HUNG: gate %s exceeded its %ss bound — process tree killed\033[0m\n' "$name" "$bound" >&3
  fi
  printf '%s\t%s\t%s\n' "$name" "$secs" "$bound" >> "$_WB_DIR/times"
  printf '%s\t%s\t%s\n' "$name" "$secs" "$verdict" >> "$_WB_HISTORY" 2>/dev/null
  cat "$out" 2>/dev/null
  [ "$merged" -eq 1 ] || cat "$err" 2>/dev/null >&2
  rm -f "$out" "$err"
  return "$rc"
}

was_hung() { grep -q "^$1	" "$_WB_DIR/hung"; }   # was_hung <name>

# The verdict: prints every hung gate and returns 1 if there was one, then the per-gate seconds.
wall_bound_report() {
  local name bound rc=0
  printf '\n\033[1mper-gate seconds (gate · took · bound)\033[0m\n'
  awk -F'\t' '{printf "  %-42s %5ss / %ss\n", $1, $2, $3}' "$_WB_DIR/times"
  while IFS=$'\t' read -r name bound; do
    printf '  \033[31m✗ gate %s HUNG (killed at its %ss bound)\033[0m\n' "$name" "$bound"; rc=1
  done < "$_WB_DIR/hung"
  if [ "$(wc -l < "$_WB_HISTORY" 2>/dev/null || echo 0)" -gt 4000 ]; then
    tail -2000 "$_WB_HISTORY" > "$_WB_HISTORY.tmp" && mv "$_WB_HISTORY.tmp" "$_WB_HISTORY"
  fi
  return "$rc"
}

# The gates run in their own sessions, so a Ctrl-C or a TERM to the wall no longer reaches them by itself.
wall_bound_abort() {
  trap - INT TERM HUP
  local f pid watch
  for f in "$_WB_DIR"/*.pid; do
    [ -s "$f" ] || continue
    read -r pid watch < "$f"
    kill "$watch" 2>/dev/null   # first: a watcher outliving the wall would later kill a reused pid
    _wb_kill_tree "$pid"
  done
  _wb_sweep "wall${_WB_SELF}\\."
  exit 130
}
trap wall_bound_abort INT TERM HUP
