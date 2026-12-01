#!/usr/bin/env bash
# ── W7.W1: the FULL-TREE WPT run, one resumable pass per top-level directory.
#
# The sweep (scripts/wpt-sweep.sh) measures a hand-picked list of areas. This measures every top-level
# directory of a FULL checkout at one pinned WPT revision, so the numbers can be set beside wpt.fyi's
# runs of the SAME revision (scripts/wpt-fyi-compare.py). Raw per-file JSONL lands outside the repo.
#
#   WPT_FULL_DIR=/home/patrickd/wpt-full-705f393 WPT_FULL_OUT=/home/patrickd/wpt-full-runs/705f393 \
#     scripts/wpt-full.sh            # resumable: a directory with a .done marker is skipped
#
# Batch sizes follow scripts/wpt-sweep.sh (encoding 4, heavy layout 10); css is run whole at batch 10
# so css/css-grid keeps its memory bound (css root-level files cannot be split off a subtree walk).
set -uo pipefail
cd "$(dirname "$0")/.."
: "${WPT_FULL_DIR:?set WPT_FULL_DIR to the full WPT checkout}"
: "${WPT_FULL_OUT:?set WPT_FULL_OUT to a directory for raw run output (outside the repo)}"
BIN="${MANUK_WPT_BIN:-target/release/manuk-wpt}"
[ -x "$BIN" ] || { echo "no $BIN — cargo build --release -p manuk-wpt --features spidermonkey" >&2; exit 2; }
[ -d "$WPT_FULL_DIR/.git" ] || { echo "$WPT_FULL_DIR is not a git checkout" >&2; exit 2; }
mkdir -p "$WPT_FULL_OUT"
git -C "$WPT_FULL_DIR" rev-parse HEAD > "$WPT_FULL_OUT/REVISION"
export WPT_DIR="$WPT_FULL_DIR"

# WPT's manifest does not carry tools/ or docs/ (dot and underscore dirs are never tests either).
# resources/ and common/ hold support files only; the runner skips them itself, so they are left out here.
SKIP_DIRS="tools docs resources common"

batch_for() {
  case "$1" in
    encoding) echo 4 ;;
    css) echo 10 ;;
    *) echo 40 ;;
  esac
}

for d in $(cd "$WPT_FULL_DIR" && ls -d */ | tr -d /); do
  case " $SKIP_DIRS " in *" $d "*) continue ;; esac
  case "$d" in .*|_*) continue ;; esac
  [ -f "$WPT_FULL_OUT/$d.done" ] && { echo "skip (done): $d"; continue; }
  echo "── $d (batch $(batch_for "$d"))"
  "$BIN" wpt "$d" --wpt "$WPT_FULL_DIR" --batch "$(batch_for "$d")" \
      --json "$WPT_FULL_OUT/$d.jsonl" > "$WPT_FULL_OUT/$d.log" 2>&1
  rc=$?
  if [ "$rc" -eq 0 ] && [ -s "$WPT_FULL_OUT/$d.jsonl" ]; then
    touch "$WPT_FULL_OUT/$d.done"
    grep -E 'FILES +[0-9]+' "$WPT_FULL_OUT/$d.log" | sed "s/^/  $d: /"
  elif [ "$rc" -eq 0 ]; then
    # An area with no runnable testharness files writes no JSONL: that is a fact about the corpus.
    touch "$WPT_FULL_OUT/$d.done"; echo "  $d: no runnable testharness files"
  else
    echo "  $d: exit $rc — NOT marked done (see $WPT_FULL_OUT/$d.log)" >&2
  fi
done
echo "all top-level directories visited"
