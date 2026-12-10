#!/usr/bin/env bash
# AXES.1.d: install footprint (bytes on disk) of manuk vs the pinned Chrome install and a fresh Playwright
# browsers dir. 3 runs. Writes docs/sprint/axes1d/disk.tsv (one row per arm per run).
#
#   manuk-binary   : target/release/manuk-mcp file size (apparent bytes)
#   manuk-data     : manuk persistent data dirs: $MANUK_STATE|~/.local/state/manuk and $MANUK_CACHE_DIR|~/.cache/manuk
#   chrome-pin     : the pinned Chrome for Testing install dir (~/.local/chrome-cft/$MANUK_CHROME_PIN), du -sb
#   playwright-fresh: a brand-new empty PLAYWRIGHT_BROWSERS_PATH, filled by `playwright-core install chromium`
#                    (network download, one fresh dir per run), du -sb of that dir
#
# Scope: this counts installed bytes only. Transient profiles (/tmp user-data-dirs) and shared system
# libraries are not counted. The Playwright row is a different browser build (its own browser_version
# and chrome_ver columns); it is a reference row and is never diffed against the pinned chrome_ver.
set -eu
cd "$(dirname "$0")/.."
PIN="${MANUK_CHROME_PIN:-$(tr -d '[:space:]' < docs/sprint/CHROME_PIN)}"
OUT="docs/sprint/axes1d/disk.tsv"
BIN="target/release/manuk-mcp"
CHROME_DIR="$HOME/.local/chrome-cft/$PIN"
PW_CORE="${PW_CORE:-$HOME/.npm/_npx/381cec31605a419a/node_modules/playwright-core}"
PW_VER="$(node -p "require('$PW_CORE/package.json').version")"
PW_BROWSER_VER="$(node -p "require('$PW_CORE/browsers.json').browsers.find(b=>b.name==='chromium').browserVersion")"
STATE="${MANUK_STATE:-${XDG_STATE_HOME:+$XDG_STATE_HOME/manuk}}"; STATE="${STATE:-$HOME/.local/state/manuk}"
CACHE="${MANUK_CACHE_DIR:-${XDG_CACHE_HOME:+$XDG_CACHE_HOME/manuk}}"; CACHE="${CACHE:-$HOME/.cache/manuk}"
RUNS="${RUNS:-3}"
TMP="$(mktemp -d /tmp/axes1d-disk-XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
[ -f "$BIN" ] || { echo "missing $BIN (build manuk-mcp --release first)" >&2; exit 1; }
[ -d "$CHROME_DIR" ] || { echo "missing pinned Chrome $CHROME_DIR" >&2; exit 1; }
[ -d "$PW_CORE" ] || { echo "missing playwright-core at $PW_CORE" >&2; exit 1; }
BIN_BUILT="$(date -u -r "$BIN" +%Y-%m-%dT%H:%M:%SZ)"
ROWS="$TMP/rows.tsv"
printf 'axis\tarm\trun\tbytes\tpath\tchrome_ver\tbrowser_version\tmeasured_utc\tnote\n' > "$ROWS"
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
for run in $(seq 1 "$RUNS"); do
  b=$(stat -c %s "$BIN")
  printf 'disk\tmanuk-binary\t%s\t%s\t%s\t%s\t-\t%s\tfile mtime %s\n' "$run" "$b" "$BIN" "$PIN" "$(now)" "$BIN_BUILT" >> "$ROWS"
  d=0; for p in "$STATE" "$CACHE"; do
    if [ -e "$p" ]; then d=$((d + $(du -sb "$p" | cut -f1))); fi
  done
  printf 'disk\tmanuk-data\t%s\t%s\t%s,%s\t%s\t-\t%s\tstate+cache dirs\n' "$run" "$d" "$STATE" "$CACHE" "$PIN" "$(now)" >> "$ROWS"
  c=$(du -sb "$CHROME_DIR" | cut -f1)
  printf 'disk\tchrome-pin-install\t%s\t%s\t%s\t%s\t%s\t%s\tpinned CfT install dir\n' "$run" "$c" "$CHROME_DIR" "$PIN" "$PIN" "$(now)" >> "$ROWS"
  pwd_dir="$(mktemp -d /tmp/axes1d-pw-XXXXXX)"
  PLAYWRIGHT_BROWSERS_PATH="$pwd_dir" node "$PW_CORE/cli.js" install chromium >"$TMP/pw$run.log" 2>&1 \
    || { echo "playwright install failed run $run; see $TMP/pw$run.log" >&2; cat "$TMP/pw$run.log" >&2; exit 1; }
  p=$(du -sb "$pwd_dir" | cut -f1)
  # this row is a different browser build: its chrome_ver is its own version, never the pin
  printf 'disk\tplaywright-fresh\t%s\t%s\t%s\t%s\t%s\t%s\tfresh PLAYWRIGHT_BROWSERS_PATH, playwright-core %s\n' \
    "$run" "$p" "$pwd_dir" "$PW_BROWSER_VER" "$PW_BROWSER_VER" "$(now)" "$PW_VER" >> "$ROWS"
  rm -rf "$pwd_dir"
done
mkdir -p "$(dirname "$OUT")"
cp "$ROWS" "$OUT"
echo "wrote $OUT ($(($(wc -l < "$OUT") - 1)) rows, chrome_ver=$PIN)"
