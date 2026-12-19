#!/usr/bin/env bash
# Keep the shared tree and origin/main from drifting apart (observer 2026-12-18).
#
# Why: agents push their work from worktrees, so origin/main gains commits the shared tree lacks; from then on every
# bookkeeping push from the shared tree is non-fast-forward and fails ("the next agent push carries it" — it did not:
# 49 bookkeeping commits and the GRAPH status of two days never reached GitHub, 2026-12-16..18).
#
# What: run ONLY between nodes (no agent alive). Fetch; if origin/main has commits HEAD lacks, merge them into HEAD in
# a temporary worktree (never rewriting history), resolving conflicts in GRAPH.tsv / LEDGER.tsv / JOURNAL.md with
# scripts/sync-merge.py and refusing on any other conflict; check the graph; push; then fast-forward the shared tree,
# carrying uncommitted foreign WIP across with a 3-way patch that is tried in a scratch worktree first.
# Any doubt -> leave everything as it was and log one line. DRY=1 builds and tests the merge but changes nothing.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 0
ROOT=$(pwd)
LOG=docs/sprint/loop.log
say() { [ -n "${DRY:-}" ] && echo "sync: $*" || echo "$(date '+%F %T')  ⇅ sync: $*" >>"$LOG"; }
WT= ; WT2= ; P=
cleanup() {
  [ -n "$WT" ] && git worktree remove --force "$WT" >/dev/null 2>&1
  [ -n "$WT2" ] && git worktree remove --force "$WT2" >/dev/null 2>&1
  [ -n "$P" ] && rm -f "$P"
}
trap cleanup EXIT

timeout 60 git fetch -q origin main 2>/dev/null || exit 0
H=$(git rev-parse HEAD) O=$(git rev-parse origin/main)
if git merge-base --is-ancestor "$O" "$H"; then
  [ "$O" = "$H" ] && exit 0
  [ -n "${DRY:-}" ] && { say "ahead only: would push $(git rev-list --count "$O..$H") commits"; exit 0; }
  timeout 60 git push -q origin HEAD:main 2>/dev/null && say "pushed $(git rev-list --count "$O..$H") commits" || say "push failed (will retry)"
  exit 0
fi

# origin has commits we lack: build the target commit M
if git merge-base --is-ancestor "$H" "$O"; then
  M=$O
else
  WT=$(mktemp -d /tmp/manuk-sync.XXXXXX); rmdir "$WT"
  git worktree add -q --detach "$WT" "$H" || { say "worktree add failed"; exit 0; }
  if ! git -C "$WT" -c core.hooksPath=/dev/null merge -q --no-ff --no-edit -m "sprint-loop: sync shared tree with origin/main" "$O" >/dev/null 2>&1; then
    B=$(git merge-base "$H" "$O")
    # A file whose every local change since the merge base has a same-subject twin on origin was landed twice
    # (shared tree first, then re-pushed, sometimes corrected, from a worktree): origin's copy is the published one.
    twins_only() {
      local c s
      for c in $(git rev-list "$B..$H" -- "$1"); do
        s=$(git log -1 --format=%s "$c")
        case "$s" in "sprint-loop: bookkeeping"*) return 1 ;; esac
        git log --format=%s "$B..$O" -- "$1" | grep -qxF -- "$s" || return 1
      done
      return 0
    }
    for f in $(git -C "$WT" diff --name-only --diff-filter=U); do
      if twins_only "$f"; then
        git -C "$WT" checkout -q --theirs -- "$f" && git -C "$WT" add -- "$f" && continue
      fi
      case "$f" in
        docs/sprint/GRAPH.tsv|docs/sprint/LEDGER.tsv|docs/sprint/JOURNAL.md|docs/sprint/SCOREBOARD.tsv)
          python3 scripts/sync-merge.py "$WT" "$f" && git -C "$WT" add -- "$f" || { say "could not resolve $f — left unsynced"; exit 0; } ;;
        *) say "conflict in $f (not a bookkeeping file) — left unsynced for a person"; exit 0 ;;
      esac
    done
    git -C "$WT" -c core.hooksPath=/dev/null commit -q --no-edit >/dev/null 2>&1 || { say "merge commit failed"; exit 0; }
  fi
  (cd "$WT" && python3 scripts/sprint-next.py 2>/dev/null | grep -q '^BADGRAPH') && { say "merged graph is BADGRAPH — left unsynced"; exit 0; }
  M=$(git -C "$WT" rev-parse HEAD)
fi

# carry the shared tree's uncommitted WIP across: which dirty files does M change?
mapfile -t overlap < <(comm -12 <(git diff --name-only HEAD | sort) <(git diff --name-only HEAD "$M" | sort))
if [ ${#overlap[@]} -gt 0 ]; then
  P=$(mktemp /tmp/manuk-sync-wip.XXXXXX.patch)
  git diff --binary HEAD -- "${overlap[@]}" >"$P"
  WT2=$(mktemp -d /tmp/manuk-sync2.XXXXXX); rmdir "$WT2"
  git worktree add -q --detach "$WT2" "$M" || { say "worktree add failed"; exit 0; }
  if ! { git -C "$WT2" apply -q --3way "$P" >/dev/null 2>&1 && [ -z "$(git -C "$WT2" diff --name-only --diff-filter=U)" ]; }; then
    # The WIP cannot ride on top of origin (in practice: leftovers of a node that already pushed a newer copy from a
    # worktree). Never discard it: commit it on a local branch off HEAD, and sync without it.
    SET_ASIDE="wip/sync-leftover-$(date +%Y%m%d-%H%M%S)"
    [ -n "${DRY:-}" ] && { say "would set aside ${overlap[*]} on $SET_ASIDE"; } || {
      git worktree remove --force "$WT2" >/dev/null 2>&1
      git worktree add -q --detach "$WT2" "$H" || { say "worktree add failed"; exit 0; }
      git -C "$WT2" apply -q --binary "$P" && git -C "$WT2" add -A -- "${overlap[@]}" \
        && git -C "$WT2" -c core.hooksPath=/dev/null commit -q -m "uncommitted WIP left in the shared tree, set aside by sync-shared.sh (${overlap[*]})" \
        && git branch "$SET_ASIDE" "$(git -C "$WT2" rev-parse HEAD)" || { say "could not set WIP aside — left unsynced"; exit 0; }
    }
    CARRY=0
  fi
fi
CARRY=${CARRY:-1}
# untracked files that M would overwrite make the fast-forward refuse; check before pushing anything
# an untracked file that M adds would make the fast-forward refuse: queue it to be MOVED (not deleted) into
# .git/sync-aside/<ts>/ just before the fast-forward (the sync runs only between nodes, never under a live agent)
ASIDE=()
while read -r f; do
  [ -e "$f" ] && ! git ls-files --error-unmatch -- "$f" >/dev/null 2>&1 || continue
  # identical or not, it is moved (never deleted); a differing one is named in the log so it can be recovered
  ASIDE+=("$f"); git show "$M:$f" 2>/dev/null | cmp -s - "$f" || say "untracked $f differs from origin's copy — it will be preserved under .git/sync-aside/"
done < <(git diff --name-only --diff-filter=A HEAD "$M")

if [ -n "${DRY:-}" ]; then
  say "OK: would push $(git rev-list --count "$O..$M") commits and fast-forward the shared tree by $(git rev-list --count "$H..$M") (WIP overlap: ${overlap[*]:-none})"
  exit 0
fi
timeout 60 git push -q origin "$M:main" 2>/dev/null || { say "push of the sync merge failed (origin moved?) — retries next time"; exit 0; }
if [ ${#ASIDE[@]} -gt 0 ]; then
  AD=".git/sync-aside/$(date +%Y%m%d-%H%M%S)"
  for f in "${ASIDE[@]}"; do mkdir -p "$AD/$(dirname "$f")" && mv -- "$f" "$AD/$f"; done
  say "moved ${#ASIDE[@]} untracked file(s) that origin adds into $AD (preserved)"
fi
if [ ${#overlap[@]} -gt 0 ]; then
  git checkout -q -- "${overlap[@]}" || { say "could not set WIP aside — shared tree left at $(git rev-parse --short HEAD)"; exit 0; }
fi
if ! git merge -q --ff-only "$M" >/dev/null 2>&1; then
  [ -n "$P" ] && git apply -q "$P"
  say "fast-forward failed — WIP restored, shared tree left at $(git rev-parse --short HEAD)"; exit 0
fi
if [ -n "$P" ] && [ "$CARRY" = 1 ]; then
  git apply -q --3way "$P" >/dev/null 2>&1; git reset -q -- "${overlap[@]}"
fi
if [ "$CARRY" = 1 ]; then w="WIP carried: ${overlap[*]:-none}"; else w="WIP set aside on branch $SET_ASIDE: ${overlap[*]}"; fi
say "shared tree synced with origin/main: now $(git rev-parse --short HEAD) (pushed $(git rev-list --count "$O..$M") commits; $w)"
