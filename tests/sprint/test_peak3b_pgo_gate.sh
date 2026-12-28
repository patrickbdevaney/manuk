#!/usr/bin/env bash
# PEAK.3.b gate: the PGO binary (target/pgo/manuk, from scripts/pgo-build.sh) must behave like the ordinary
# release binary on the render and agent surfaces. Checks:
#   (1) render: every page in RENDER_PAGES renders with exit 0 and a PNG byte-identical to the plain binary's;
#   (2) agent: the model-free replay (`manuk agent-task --script`, granted click) prints the same stdout as the plain binary.
# Red controls (must go RED, or the gate proves nothing):
#   - the PGO path replaced by /bin/false          -> render check must FAIL
#   - a wrapper that flips one byte of the PNG      -> byte-identity check must FAIL
# usage: test_peak3b_pgo_gate.sh [PGO_BIN] [PLAIN_BIN]
# Needs a built target/pgo/manuk (scripts/pgo-build.sh) and target/release/manuk. Builds nothing itself.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PGO="${1:-$ROOT/target/pgo/manuk}"; PLAIN="${2:-$ROOT/target/release/manuk}"
# Held-out measurement pages (never in the PGO training set) plus training pages, so both sides are exercised.
HELD="bulma cloudflare vercel github"
TRAIN="xkcd hackernews wikipedia mdn-css lobsters"
RENDER_PAGES="$HELD $TRAIN"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
PASS=0; FAILN=0
ok()  { echo "  ok   $1"; PASS=$((PASS+1)); }
bad() { echo "  FAIL $1"; FAILN=$((FAILN+1)); }

for f in "$PGO" "$PLAIN"; do [ -x "$f" ] || { echo "missing executable $f (build first)"; exit 2; }; done
for p in $RENDER_PAGES; do [ -f "$ROOT/demo/www/pages/$p.html" ] || { echo "missing page $p"; exit 2; }; done

# render_png BIN PAGE OUT -> exit status of the render (PNG written to OUT)
render_png() {
  "$1" render "file://$ROOT/demo/www/pages/$2.html" --gui-path -o "$3" >/dev/null 2>&1
}

# Byte identity is only a valid claim on a page the PLAIN binary renders the same way twice. Some pages
# (bulma: 13546 px tall) differ between two runs of the plain binary itself, so they are listed as UNSTABLE and
# checked for rc=0 + the same PNG dimensions instead. Stability is probed first, from the plain binary only.
png_dims() { python3 -I -c 'import struct,sys; d=open(sys.argv[1],"rb").read(24); print(*struct.unpack(">II", d[16:24]))' "$1" 2>/dev/null; }
STABLE=""; UNSTABLE=""
for p in $RENDER_PAGES; do
  render_png "$PLAIN" "$p" "$TMP/plain.$p.png" || { echo "  plain render failed: $p"; UNSTABLE="$UNSTABLE $p"; continue; }
  render_png "$PLAIN" "$p" "$TMP/plain2.$p.png" || true
  if cmp -s "$TMP/plain.$p.png" "$TMP/plain2.$p.png"; then STABLE="$STABLE $p"; else UNSTABLE="$UNSTABLE $p"; fi
done
echo "  stable on plain (byte-identity checked):${STABLE:- none}"
echo "  unstable on plain (dimension check only):${UNSTABLE:- none}"

# check_render BIN LABEL : every page renders rc=0; stable pages byte-identical to plain; unstable pages same dims
check_render() {
  local bin="$1" label="$2" p ok=1 n_stable=0
  for p in $RENDER_PAGES; do
    if ! render_png "$bin" "$p" "$TMP/$label.$p.png"; then ok=0; echo "       render exit!=0: $p"; continue; fi
    [ -s "$TMP/$label.$p.png" ] || { ok=0; echo "       empty PNG: $p"; continue; }
    if [[ " $STABLE " == *" $p "* ]]; then
      n_stable=$((n_stable+1))
      cmp -s "$TMP/$label.$p.png" "$TMP/plain.$p.png" || { ok=0; echo "       differs from plain: $p"; }
    else
      [ "$(png_dims "$TMP/$label.$p.png")" = "$(png_dims "$TMP/plain.$p.png")" ] || { ok=0; echo "       size differs from plain: $p"; }
    fi
  done
  [ "$n_stable" -gt 0 ] && [ "$ok" = 1 ]   # a red control needs at least one byte-comparable page
}

# check_agent BIN LABEL : model-free replay prints the same stdout as the plain binary, exit 0
REPLIES="$TMP/replies.json"
printf '%s' '["{\"action\":\"click\",\"index\":0}", "{\"action\":\"finish\",\"answer\":\"done\"}"]' > "$REPLIES"
agent_out() { # BIN -> stdout on fd1, returns the process status
  timeout 300 "$1" agent-task "file://$ROOT/demo/www/pages/bulma.html" "open the first link then finish" \
    --script "$REPLIES" --driver taskrun --max-steps 4 --timeout-s 120 --grant all 2>/dev/null
}

echo "PEAK.3.b PGO gate: pgo=$PGO plain=$PLAIN"
if check_render "$PGO" pgo; then ok "render: all ${RENDER_PAGES// /,} render rc=0; stable pages byte-identical to plain; unstable pages same size"; else bad "render: PGO output differs from plain on a stable page, size mismatch, or failed"; fi

agent_out "$PLAIN" > "$TMP/agent.plain"; rc_plain=$?
agent_out "$PGO" > "$TMP/agent.pgo"; rc_pgo=$?
if [ "$rc_pgo" = 0 ] && [ "$rc_plain" = 0 ] && cmp -s "$TMP/agent.plain" "$TMP/agent.pgo" && grep -q '^ANSWER: done' "$TMP/agent.pgo"; then
  ok "agent: model-free replay stdout identical to plain (ANSWER: done)"
else
  bad "agent: replay rc pgo=$rc_pgo plain=$rc_plain or stdout differs"; diff "$TMP/agent.plain" "$TMP/agent.pgo" | head -5 | sed 's/^/       | /'
fi

# ── red controls: each must be REJECTED by the same checks
echo "red controls:"
if check_render /bin/false redfalse 2>/dev/null; then bad "control: /bin/false passed the render check (gate is blind)"; else ok "control: /bin/false as PGO binary is refused"; fi

WRAP="$TMP/flipbyte"
cat > "$WRAP" <<EOF
#!/usr/bin/env bash
"$PGO" "\$@"; rc=\$?
out=""; prev=""
for a in "\$@"; do [ "\$prev" = "-o" ] && out="\$a"; prev="\$a"; done
[ -n "\$out" ] && [ -s "\$out" ] && printf 'Z' | dd of="\$out" bs=1 seek=200 conv=notrunc 2>/dev/null
exit \$rc
EOF
chmod +x "$WRAP"
if check_render "$WRAP" flip 2>/dev/null; then bad "control: one-byte PNG flip passed byte-identity (gate is blind)"; else ok "control: one-byte PNG corruption is refused"; fi

echo "PEAK.3.b gate: $PASS passed, $FAILN failed"
[ "$FAILN" = 0 ]
