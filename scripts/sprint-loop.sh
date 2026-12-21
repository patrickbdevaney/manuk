#!/usr/bin/env bash
# sprint-loop.sh — the graph-directed product-sprint loop (docs/research/PRODUCT-SPRINT.md).
#
# Runs on the RTX 3090 desktop, BESIDE its other work (GPU asset farm, judge, crons): every agent runs in
# a low-priority, memory-capped cgroup so the farm always wins the CPU and the box can never OOM
# (since 2026-12-12 inside backseat.slice, whose cap follows what Kimi and the desktop leave).
#
# One invocation = one graph node. The node's `model` column picks the model (opus for design-heavy
# nodes, sonnet for mechanical ones). The agent flips the node's status, lands it, may append child
# nodes, and exits; the loop then picks the next ready node.
#
#   start:  nohup ./scripts/sprint-loop.sh >/dev/null 2>&1 &
#   pause:  touch .git/sprint-DISABLED     resume: rm .git/sprint-DISABLED
#   log:    docs/sprint/loop.log (untracked)
set -uo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
KILL=.git/sprint-DISABLED
WORKING=.git/sprint-working
LOG=docs/sprint/loop.log
STALL_SECS=${STALL_SECS:-2700}      # no `touch $WORKING` for 45 min → hung, kill the tree
MIN_FREE_GB=${MIN_FREE_GB:-30}      # pause before the build can fill /home (shared with the farm)
CLAUDE=$(command -v claude 2>/dev/null || echo "$HOME/.local/bin/claude")

# the lock lives under .git, not /tmp: a /tmp sweep deleted the old lock file and let a second loop start
# (a re-exec'd loop inherits the held lock on fd 9: re-opening it would race orphaned children that still hold the old one)
if [ -z "${SPRINT_REEXEC:-}" ]; then
  exec 9>.git/sprint-loop.lock
  flock -n 9 || { echo "sprint-loop already running"; exit 0; }
fi

say() { echo "$(date '+%F %T')  $*" >>"$LOG"; }

# ── network outages: a node cut off from the API is RESUMED (same session, same model), never counted as a failed
# attempt. Any HTTP answer from the API host means reachable; only a connection-level failure means offline.
API_URL=${API_URL:-https://api.anthropic.com/}
NETDOWN=.git/sprint-netdown         # touched by netwatch whenever the API is unreachable during a node
RESUME=.git/sprint-resume           # "node<TAB>tier<TAB>session-uuid" of a node interrupted by the network
NET_ERR='API Error: (Connection error|Request timed out)|ECONNRESET|ENOTFOUND|EAI_AGAIN|ECONNREFUSED|ETIMEDOUT|fetch failed|socket hang up|getaddrinfo'
online() { curl -s -o /dev/null -m 10 "$API_URL"; }
wait_online() {
  online && return 0
  say "⇣ Anthropic API unreachable — waiting for the network"
  until online; do sleep 30; done
  say "⇡ Anthropic API reachable again"
}
netwatch() { while kill -0 "$1" 2>/dev/null; do online || touch "$NETDOWN"; sleep 30; done; }
# ── usage limits: "You've hit your weekly limit · resets …" exits in 3s without the agent doing anything. On
# 2026-11-15 that was counted as a failed attempt and auto-BLOCKED 104 nodes in 14 minutes; it is now a wait.
LIMIT_ERR="hit your [a-z0-9 -]*limit"
LIMIT_WAIT=${LIMIT_WAIT:-1800}
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export DBUS_SESSION_BUS_ADDRESS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}

# a node with a TODO/IN_PROGRESS follow-up (id.X...) must stay BLOCKED: resetting it to TODO would make that follow-up
# (deps = this node) unready, so sprint-next's blocked-ancestor rule could no longer run it (W6.J1.b.a.a.a.a.e)
open_followups() { awk -F'\t' -v id="$1" 'index($1, id".")==1 && ($6=="TODO"||$6=="IN_PROGRESS"){n++} END{print n+0}' docs/sprint/GRAPH.tsv; }

model_id() { case "$1" in opus) echo claude-opus-5-5 ;; sonnet) echo claude-sonnet-5-5 ;; haiku) echo claude-haiku-5-5 ;; *) echo "$1" ;; esac; }

# ── model escalation: the node's `model_floor` is the CHEAPEST model tried; every attempt that exits without
# landing the node moves one tier up the ladder. Opus gets two attempts, then the node is BLOCKED.
LADDER=(haiku sonnet opus)
tier_of() { local i; for i in "${!LADDER[@]}"; do [ "${LADDER[$i]}" = "$1" ] && { echo "$i"; return; }; done; echo 1; }

# ── oracle Chrome pin: docs/sprint/CHROME_PIN names a Chrome-for-Testing version; the oracle resolves Chrome by
# NAME on PATH (tests/wpt/src/chrome.rs, agent a11y-score), so shims ahead of /usr/bin pin it without touching
# engine code. The system Chrome stays whatever apt updates it to.
PIN_HOME=${PIN_HOME:-$HOME/.local/chrome-cft}
ensure_chrome_pin() {
  local ver; ver=$(tr -d '[:space:]' <docs/sprint/CHROME_PIN)
  local dir=$PIN_HOME/$ver bin=$PIN_HOME/$ver/chrome-linux64/chrome
  if [ ! -x "$bin" ]; then
    say "installing pinned oracle Chrome $ver"
    mkdir -p "$dir" && curl -fsSL -o "$dir/c.zip" \
      "https://storage.googleapis.com/chrome-for-testing-public/$ver/linux64/chrome-linux64.zip" \
      && (cd "$dir" && unzip -q -o c.zip && rm c.zip) || { say "⚠ Chrome pin $ver download failed"; return 1; }
  fi
  # Chrome blocks forever on the GNOME keyring from a headless/ssh session (cookie-store encryption), so the pinned
  # binary is wrapped with --password-store=basic. Its sandbox needs /etc/apparmor.d/chrome-cft (userns) on Ubuntu.
  if [ ! -f "$bin.real" ]; then
    mv "$bin" "$bin.real"
    printf '#!/bin/sh\nexec %s.real --password-store=basic "$@"\n' "$bin" >"$bin"; chmod +x "$bin"
  fi
  mkdir -p "$PIN_HOME/bin"
  for n in google-chrome-stable google-chrome chromium chromium-browser; do ln -sfn "$bin" "$PIN_HOME/bin/$n"; done
  export PATH="$PIN_HOME/bin:$PATH" MANUK_CHROME_PIN="$ver"
}

# ── Chrome drift: once a week, if a newer stable MAJOR exists than the pin, append a re-pin node (once per major).
# The node re-baselines on BOTH versions before the pin moves, so no number is ever compared across versions.
check_chrome_drift() {
  local stamp=.git/sprint-chrome-checked
  [ -f "$stamp" ] && [ $(( $(date +%s) - $(stat -c %Y "$stamp") )) -lt 604800 ] && return
  touch "$stamp"
  local latest; latest=$(curl -fsSL https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions.json \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["channels"]["Stable"]["version"])' 2>/dev/null) || return
  local pin; pin=$(tr -d '[:space:]' <docs/sprint/CHROME_PIN)
  [ "${latest%%.*}" -gt "${pin%%.*}" ] 2>/dev/null || return
  grep -q "^CHROME.${latest%%.*}	" docs/sprint/GRAPH.tsv && return
  printf 'CHROME.%s\t4\t9\tsonnet\tCHROME.PIN\tTODO\tRe-pin oracle Chrome %s → %s: install it beside the pin, run the trend fidelity + a11y sweeps and the agent-task Chrome arm on BOTH (3 runs each), record per-metric deltas in docs/sprint/CHROME-REPIN.md, then move docs/sprint/CHROME_PIN and re-baseline SCOREBOARD\tdeltas table exists with 3-run bands for both versions; every row after the move carries the new chrome_ver; old rows untouched\tappended automatically by sprint-loop.sh on stable drift\n' \
    "${latest%%.*}" "$pin" "$latest" >>docs/sprint/GRAPH.tsv
  say "Chrome stable $latest > pin $pin — appended CHROME.${latest%%.*} re-pin node"
}

# ── between-node hygiene (owner 2026-12-13). Runs only between attempts, when no agent is alive.
# (1) bookkeeping: LEDGER.tsv (written by this loop every attempt), GRAPH.tsv and JOURNAL.md left uncommitted are
#     committed by pathspec (git commit --only) so the shared tree is clean for the next node and no agent ever
#     stashes or checks them out as 'foreign WIP'. Never on a malformed graph or a secret-scan hit; push failures are
#     left for the next agent push.
# (2) stash watch: an attempt that leaves new entries on refs/stash gets each pinned as branch wip/auto-<node>-<sha>
#     and a loop.log line, so parked work cannot silently rot again (W7.T0.b.a-foreign-wip, 2026-12-12).
stash_count() { git stash list 2>/dev/null | wc -l; }
commit_bookkeeping() {
  local p paths=()
  for p in docs/sprint/LEDGER.tsv docs/sprint/GRAPH.tsv docs/sprint/JOURNAL.md; do
    git diff --quiet -- "$p" 2>/dev/null || paths+=("$p")
  done
  [ ${#paths[@]} -gt 0 ] || return 0
  python3 scripts/sprint-next.py 2>/dev/null | grep -q '^BADGRAPH' && return 0
  # token SHAPES on added lines (the agents' word scan also hits 'task-specific' and key NAMES quoted in graph notes)
  if git diff -- "${paths[@]}" | grep '^+' | grep -qE 'ghp_[A-Za-z0-9]{20,}|sk-ant-[A-Za-z0-9_-]{10,}|(^|[^A-Za-z0-9])sk-[A-Za-z0-9]{20,}|[Bb]earer [A-Za-z0-9._-]{20,}|[Aa][Pp][Ii]_?[Kk][Ee][Yy][^A-Za-z0-9]{1,4}[A-Za-z0-9_-]{16,}'; then say "⚠ bookkeeping secret-scan hit — not committed"; return 0; fi
  git commit -q --no-verify --only -m "sprint-loop: bookkeeping after ${1:-attempt} (${paths[*]})" -- "${paths[@]}" >/dev/null 2>&1 || return 0
  git push -q origin main >/dev/null 2>&1 || say "bookkeeping commit $(git rev-parse --short HEAD) not pushed yet (sync-shared.sh merges and pushes it before the next node)"
}
pin_new_stashes() {  # $1 node, $2 stash count before the attempt
  local now k sha; now=$(stash_count)
  [ "$now" -gt "$2" ] || return 0
  for k in $(seq 0 $(( now - $2 - 1 ))); do
    sha=$(git rev-parse -q --verify "stash@{$k}" 2>/dev/null) || continue
    git branch -f "wip/auto-$1-${sha:0:9}" "$sha" >/dev/null 2>&1
    say "⚠ node $1 left a new stash $(git log -1 --format=%s "$sha" | cut -c1-80) — pinned as wip/auto-$1-${sha:0:9}; it needs a recovery node"
  done
}

watchdog() {  # kill the agent's tree if the working flag goes stale (hung, not slow)
  local pid=$1
  while kill -0 "$pid" 2>/dev/null; do
    sleep 60
    local age=$(( $(date +%s) - $(stat -c %Y "$WORKING" 2>/dev/null || date +%s) ))
    if [ "$age" -ge "$STALL_SECS" ]; then
      say "⏰ working flag stale ${age}s — killing agent scope (pid $pid)"
      # the scope's cgroup holds claude AND every cargo/rustc grandchild; cgroup.kill takes them all
      local cg; cg=$(awk -F: '$1=="0"{print $3}' "/proc/$pid/cgroup" 2>/dev/null)
      if [ -n "$cg" ] && [ -w "/sys/fs/cgroup$cg/cgroup.kill" ]; then echo 1 >"/sys/fs/cgroup$cg/cgroup.kill"
      else kill -KILL "$pid" 2>/dev/null; fi
      return
    fi
  done
}

# ── self re-exec: bash reads this file once at start, so a landed loop change (e.g. the stream-json switch) never
# reached the running loop (W6.L1.a.a.a: ~1h on old code). Between attempts — after the sleep, never mid-attempt —
# the loop compares its own file's hash with the one taken at start and, if it changed, exec's the new file. The
# flock fd 9 is inherited across exec, so the lock is never released. SPRINT_SLEEP only shortens the pause in tests.
SELF=$ROOT/scripts/sprint-loop.sh
self_hash() { md5sum <"$SELF" 2>/dev/null | cut -d' ' -f1; }
START_HASH=$(self_hash)
SPRINT_SLEEP=${SPRINT_SLEEP:-30}
say "sprint-loop started (pid $$)"
while :; do
  if [ -f "$KILL" ]; then sleep 60; continue; fi
  # observer 2026-12-18: agents push from worktrees, so origin moves ahead and every shared-tree push failed for two
  # days. Between nodes (no agent alive), merge origin into the shared tree and push; never rewrites history.
  bash scripts/sync-shared.sh || true
  free_gb=$(df -BG --output=avail /home | tail -1 | tr -dc 0-9)
  if [ "$free_gb" -lt "$MIN_FREE_GB" ]; then say "⚠ /home free ${free_gb}G < ${MIN_FREE_GB}G — paused"; sleep 600; continue; fi

  wait_online
  ensure_chrome_pin || { sleep 600; continue; }
  # owner 2026-12-12: manuk takes the back seat. Agents run in backseat.slice, whose memory cap backseat-cap.service
  # sets live from what Kimi and the desktop leave. Start a node only when that budget is >= MIN_BACKSEAT_GB and fresh
  # (a stale budget file means nothing is regulating the slice, so waiting is the safe answer).
  bfile="$HOME/.local/share/backseat/budget"; budget=$(cat "$bfile" 2>/dev/null); budget=${budget//[!0-9]/}; budget=${budget:-0}
  if [ ! -f "$bfile" ] || [ $(( $(date +%s) - $(stat -c %Y "$bfile") )) -gt 60 ]; then budget=0; fi
  if [ "$budget" -lt "${MIN_BACKSEAT_GB:-10}" ]; then
    [ -n "${bs_waiting:-}" ] || say "⏸ back seat: memory budget ${budget}G < ${MIN_BACKSEAT_GB:-10}G (Kimi/desktop first) — waiting"
    bs_waiting=1; sleep 120; continue
  fi
  [ -n "${bs_waiting:-}" ] && say "▶ back seat: budget ${budget}G — resuming"; bs_waiting=
  jobs=$(( budget / 2 )); [ $jobs -gt 16 ] && jobs=16; [ $jobs -lt 2 ] && jobs=2
  check_chrome_drift

  # a node the network interrupted goes first, on the tier it was on, in the session it was in
  resume_sid=""; rn=0
  if [ -f "$RESUME" ]; then
    IFS=$'\t' read -r rnode rtier rsid rn <"$RESUME"
    rst=$(awk -F'\t' -v id="$rnode" '$1==id{print $6}' docs/sprint/GRAPH.tsv)
    if [ -n "$rnode" ] && [ "$rst" != DONE ] && [ "$rst" != BLOCKED ]; then
      node=$rnode; t=$rtier; resume_sid=$rsid
    else rm -f "$RESUME"; fi
  fi
  if [ -z "$resume_sid" ]; then
  next=$(python3 scripts/sprint-next.py)
  if [ "$next" = NONE ]; then say "graph has no ready node — idle (add nodes or unblock one)"; sleep 900; continue; fi
  case "$next" in
    BADGRAPH*) say "⚠ GRAPH.tsv is malformed (${next#BADGRAPH }) — paused until fixed"; sleep 600; continue ;;
    *$'\t'*) ;;
    *) say "⚠ sprint-next.py gave no node (${next:-empty output}) — paused"; sleep 600; continue ;;
  esac
  node=${next%%$'\t'*}; floor=${next##*$'\t'}
  attempts=$(grep -c "■ node $node exited" "$LOG" 2>/dev/null || true); attempts=${attempts:-0}
  ft=$(tier_of "$floor"); t=$(( ft + attempts )); [ "$t" -gt 2 ] && t=2
  if [ "$attempts" -ge $(( 2 - ft + 2 )) ]; then
    python3 - "$node" <<'EOF'
import csv, sys
from pathlib import Path
p = Path("docs/sprint/GRAPH.tsv"); rows = list(csv.reader(p.open(), delimiter="\t"))
for r in rows[1:]:
    if r[0] == sys.argv[1]:
        r[5] = "BLOCKED"; r[8] = (r[8] + " | auto-BLOCKED: failed on every tier up to opus").strip(" |")
csv.writer(p.open("w", newline=""), delimiter="\t", lineterminator="\n").writerows(rows)
EOF
    say "⛔ node $node auto-BLOCKED after $attempts attempts (floor $floor → opus)"; continue
  fi
  fi
  model=$(model_id "${LADDER[$t]}")

  # W6.L1: the mandated reading (~115 KB of docs) is replaced by a <6k-token pack unless SPRINT_PROMPT_MODE=full
  # (kept for the before/after token measurement; every attempt's mode is recorded in docs/sprint/LEDGER.tsv).
  # SPRINT_PROMPT_MODE=alternate: full, pack, full, ... per attempt (counter in .git/sprint-pmode-n survives re-exec)
  # docs/sprint/PROMPT_MODE (committed) sets the mode when the env does not, so a landed mode change reaches the
  # running loop through its re-exec, with no operator restart (W6.L1.a.b).
  PMODE=${SPRINT_PROMPT_MODE:-$(tr -dc 'a-z' <"$ROOT/docs/sprint/PROMPT_MODE" 2>/dev/null)}; PMODE=${PMODE:-pack}
  if [ "$PMODE" = alternate ]; then
    pn=$(cat "$ROOT/.git/sprint-pmode-n" 2>/dev/null || echo 0); pn=${pn//[!0-9]/}; pn=${pn:-0}
    if [ $(( pn % 2 )) -eq 0 ]; then PMODE=full; else PMODE=pack; fi
    echo $(( pn + 1 )) >"$ROOT/.git/sprint-pmode-n"
  fi
  FULLREAD="Read docs/research/WAVE3-SYNTHESIS.md (the NORTH STAR), docs/research/PRODUCT-SPRINT.md (the plan), docs/sprint/SUCCESS.md (the pre-registered bars — never edit its thresholds or tune tasks to results), docs/research/SYNTHESIS.md (decided facts — do not re-derive), docs/foundation/CONSTITUTION.MD, and the node row (title, gate, notes)."
  if [ "$PMODE" = pack ] && python3 scripts/sprint-pack.py "$node" >".git/sprint-pack-$node.md" 2>/dev/null; then
    READ="Read ONLY .git/sprint-pack-${node}.md first: it holds the north star, the pre-registered bars (never edit their thresholds or tune tasks to results), decided facts, constitution invariants, your node row and its dependencies. Open a full doc (docs/research/WAVE3-SYNTHESIS.md, PRODUCT-SPRINT.md, SUCCESS.md, SYNTHESIS.md, docs/foundation/CONSTITUTION.MD) only for a specific question the pack cannot answer."
  else PMODE=full; READ="$FULLREAD"; fi
  PROMPT="You are the headless product-sprint agent for manuk (no user to hand back to). Your ONE job this invocation is graph node ${node} in docs/sprint/GRAPH.tsv. ${READ} Edit GRAPH.tsv only through 'python3 scripts/sprint-graph.py add|set|check' (it validates the 9 columns). Steps: (1) set the node status to IN_PROGRESS (if it already is, a previous invocation crashed — inspect the tree, keep good WIP of THIS node or restore only this node's own files with 'git checkout -- <your paths>'; never 'git checkout -- .'). (2) Do the work. A node is DONE only when its gate has been run and can go red (prove it with a mutation or a deliberately-broken input). (3) Land it: if the diff touches engine/ or tests/wpt, land via ./scripts/tick.sh (the full wall; never wrap it in 'timeout'); otherwise run cargo test for the touched crates + cargo build --release for touched binaries, then commit with an explicit pathspec (never git add -A), after checking git diff --cached, with a message starting '${node}:', using 'git commit --no-verify' (the pre-commit hook enforces the old tick journal, which sprint nodes outside the wall do not write — so the secret scan below is mandatory); push to origin main. (4) Set status DONE (or BLOCKED with the reason in notes) and append one line to docs/sprint/JOURNAL.md: '${node}: <what now works, in user-visible terms> | gate: <the check> | evidence: <numbers or transcript excerpt>'. (5) If the work revealed necessary follow-ups, APPEND new rows to GRAPH.tsv (ids like ${node}.a, deps set, a falsifiable gate each, model_floor = the CHEAPEST model you judge able to land it: haiku for mechanical runs/measurements/docs, sonnet otherwise; the loop escalates on failure, so never pick opus as a floor) — the graph grows; never delete rows. Every measurement row you write carries chrome_ver=\$MANUK_CHROME_PIN; never diff numbers taken under different chrome_ver. Rules: touch .git/sprint-working at the top of every command so the watchdog sees you alive. The working tree is SHARED with other nodes' leftovers and the nightly fuzz rows (owner 2026-12-13: four 'foreign WIP' stashes were never restored and lost a night of fuzz rows): never run git stash, 'git checkout -- .', git reset --hard or git clean on it, and never commit files you did not change for this node. If foreign changes block your landing (e.g. tick.sh's git add -A would sweep them in), land from a separate worktree instead: git worktree add ../manuk-wt-${node} HEAD, apply your diff there, run the gates/tick.sh there with CARGO_TARGET_DIR=${ROOT}/target, commit and push from there, then git worktree remove it and refresh the shared tree with git pull --ff-only only if it is clean. If you end BLOCKED with useful uncommitted work of your own, save it as a branch (git stash push -u -m ${node} -- <your paths> && git branch wip/${node} stash@{0} && git stash drop) and name the branch in the node notes. Builds use the CARGO_BUILD_JOBS you were given; never start a second concurrent cargo build. Never commit .env, keys or tokens; before every commit run: git diff --cached | grep -niE 'ghp_|api_key|bearer|sk-[a-z0-9]' and abort on a hit. Claims in docs must come from measurements (no 'faster'/'lighter' without a SCOREBOARD row). Do not tag releases or publish anything beyond pushing commits. A network outage is never a reason to BLOCK a node: if a push or any other network call fails, retry it; if it still fails, exit with the node left IN_PROGRESS and the loop resumes you once the network is back. When the node is DONE or BLOCKED, exit."

  if [ -n "$resume_sid" ]; then
    sid=$resume_sid
    session=(--resume "$sid")
    PROMPT="The network dropped while you were working on graph node ${node}. Continue that node from where you left off: run git status and re-read the node row first, keep good WIP, and redo any step whose result you did not see (a commit or push may or may not have happened). All the earlier instructions still apply."
    say "↻ node $node resumed on $model (session $sid)"
  else
    sid=$(cat /proc/sys/kernel/random/uuid)
    session=(--session-id "$sid")
    say "▶ node $node on $model"
  fi
  rm -f "$NETDOWN"
  AOUT=.git/sprint-agent-out.json
  logoff=$(stat -c %s "$LOG")
  touch "$WORKING"
  head0=$(git rev-parse HEAD 2>/dev/null)
  stash0=$(stash_count)
  systemd-run --user --scope --quiet --slice=backseat-manuk.slice \
      -p MemoryMax=28G -p MemoryHigh=24G -p MemorySwapMax=4G -p OOMPolicy=kill \
      -p CPUWeight=20 -p IOWeight=20 \
      --setenv=CARGO_BUILD_JOBS="$jobs" --setenv=WPT_DIR="$HOME/wpt" --setenv=MANUK_SPRINT_NODE="$node" \
      nice -n 10 "$CLAUDE" --model "$model" --dangerously-skip-permissions --permission-mode bypassPermissions \
      "${session[@]}" --output-format stream-json --verbose -p "$PROMPT" >"$AOUT" 2>&1 &
  apid=$!; t0=$SECONDS
  watchdog "$apid" &
  wd=$!
  netwatch "$apid" &
  nw=$!
  wait "$apid"; rc=$?
  kill "$wd" "$nw" 2>/dev/null
  # W6.L1: one LEDGER row per attempt (real usage from the json result); the result text still goes to loop.log
  python3 scripts/sprint-ledger.py "$AOUT" "$node" "${LADDER[$t]}" "$t" "$rc" "${PMODE:-full}" >>"$LOG" 2>&1
  # only a FAILED attempt is logged as '■ node X exited' — that line is the escalation counter
  st=$(awk -F'\t' -v id="$node" '$1==id{print $6}' docs/sprint/GRAPH.tsv)
  tailout=$(tail -c +$((logoff + 1)) "$LOG" | tail -20)
  # observer 2026-12-21: 03:27-08:53 the API refused every call for 5.5 h with a message LIMIT_ERR did not match;
  # 300 attempts exited in <10 s without one model turn and auto-BLOCKED 94 nodes. An attempt that ends fast with
  # no assistant message is the API refusing, not the model failing: wait like a usage limit (capped per node).
  noturn=0
  if [ "$rc" -ne 0 ] && [ $(( SECONDS - t0 )) -lt 60 ] && ! grep -q '"type":"assistant"' "$AOUT" 2>/dev/null \
     && [ "$(grep -c "⏸ node $node no model turn" "$LOG" 2>/dev/null || true)" -lt 12 ]; then
    noturn=1; cp -f "$AOUT" .git/sprint-noturn-last.out 2>/dev/null || true
  fi
  if [ "$st" != DONE ] && [ "$rc" -ne 0 ] && [ "$noturn" = 1 ]; then
    say "⏸ node $node no model turn on ${LADDER[$t]} (rc=$rc, $(( SECONDS - t0 ))s; API refused? see .git/sprint-noturn-last.out) — not counted; retrying in $(( LIMIT_WAIT / 60 )) min"
    [ "$st" = BLOCKED ] && python3 scripts/sprint-graph.py set "$node" status TODO >>"$LOG" 2>&1
    rm -f "$NETDOWN" "$RESUME"; sleep "$LIMIT_WAIT"; continue
  elif [ "$st" != DONE ] && [ "$rc" -ne 0 ] && grep -qE "$LIMIT_ERR" <<<"$tailout"; then
    # checked before BLOCKED: a node picked while already BLOCKED must not log a second ⛔ (sprint-next counts them)
    printf '%s\t%s\t%s\t%s\n' "$node" "$t" "$sid" "${rn:-0}" >"$RESUME"
    say "⏸ node $node stopped by the usage limit on ${LADDER[$t]} — not counted; retrying in $(( LIMIT_WAIT / 60 )) min"
    rm -f "$NETDOWN"; sleep "$LIMIT_WAIT"; continue
  elif [ "$st" = DONE ] && [ "$rc" -ne 0 ] && ! git log --format=%s "$head0"..HEAD 2>/dev/null | grep -qF "$node:"; then
    # observer 2026-11-21: a KILLED agent (OOM rc=137) can write DONE to GRAPH.tsv before its commit lands;
    # without a "$node:" commit since the attempt began, the DONE is not real — reopen so the next pick resumes it
    python3 scripts/sprint-graph.py set "$node" status IN_PROGRESS >>"$LOG" 2>&1
    if [ "$(grep -c "☠ node $node killed" "$LOG" 2>/dev/null || true)" -lt 3 ]; then
      say "☠ node $node killed rc=$rc on ${LADDER[$t]} after marking DONE, no '$node:' commit landed — reopened IN_PROGRESS, not counted"
    else say "■ node $node exited rc=$rc on ${LADDER[$t]} marked DONE without landing (kill cap reached) — reopened, next attempt escalates"; fi
    rm -f "$RESUME"
  elif [ "$st" = DONE ]; then say "✓ node $node DONE on ${LADDER[$t]} (rc=$rc)"; rm -f "$RESUME"
  elif [ "$st" = BLOCKED ] && [ "$t" -lt 2 ] && [ "$(open_followups "$node")" -eq 0 ] && [ "$(grep -c "■ node $node exited" "$LOG" 2>/dev/null || true)" -lt 2 ]; then
    # W6.L1: an agent BLOCK on a cheaper tier is an attempt — reset to TODO and escalate one tier (opus's BLOCK is final)
    python3 scripts/sprint-graph.py set "$node" status TODO >>"$LOG" 2>&1
    say "■ node $node exited rc=$rc on ${LADDER[$t]} BLOCKED by the agent — counted as an attempt, next attempt escalates"; rm -f "$RESUME"
  elif [ "$st" = BLOCKED ]; then say "⛔ node $node BLOCKED by the agent on ${LADDER[$t]}"; rm -f "$RESUME"
  elif [ -n "$resume_sid" ] && [ "$rc" -ne 0 ] && grep -q 'No conversation found' <<<"$tailout"; then
    say "↻ node $node: session $sid could not be resumed — restarting it fresh on ${LADDER[$t]} (not counted)"
    rm -f "$RESUME"
  elif [ "${rn:-0}" -lt 8 ] && { [ -f "$NETDOWN" ] || ! online || { [ "$rc" -ne 0 ] && grep -qE "$NET_ERR" <<<"$tailout"; }; }; then
    # capped at 8 resumes per node, so a flaky link cannot hide a node that fails on its own merits forever
    printf '%s\t%s\t%s\t%s\n' "$node" "$t" "$sid" "$(( ${rn:-0} + 1 ))" >"$RESUME"
    say "⇄ node $node interrupted by the network on ${LADDER[$t]} (rc=$rc) — not counted; resumes when the API is back"
  elif [ "$rc" -eq 137 ] && [ "$(grep -c "☠ node $node killed" "$LOG" 2>/dev/null || true)" -lt 3 ]; then
    # observer 2026-11-21: SIGKILL (host/cgroup OOM) is not the model failing the node — retry on the same tier;
    # capped at 3 per node so a node that genuinely blows its memory budget still escalates and BLOCKs
    say "☠ node $node killed rc=137 on ${LADDER[$t]} (likely OOM) — not counted, retries on the same tier"; rm -f "$RESUME"
  else
    say "■ node $node exited rc=$rc on ${LADDER[$t]} without landing — next attempt escalates"; rm -f "$RESUME"
  fi
  rm -f "$NETDOWN"
  pin_new_stashes "$node" "$stash0"
  commit_bookkeeping "$node"
  sleep "$SPRINT_SLEEP"
  # REEXEC-BEGIN
  if [ "$(self_hash)" != "$START_HASH" ] && bash -n "$SELF" 2>/dev/null; then
    say "↺ sprint-loop.sh changed on disk — re-exec'ing the new file (pid $$)"
    SPRINT_REEXEC=1 exec bash "$SELF"
  fi
  # REEXEC-END
done
