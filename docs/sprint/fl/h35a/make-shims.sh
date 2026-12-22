#!/usr/bin/env bash
# FL.H3.5.a: wrap a manuk binary so every `render`/`frame-bench` call's stderr is kept in a per-arm log
# (the scorecard harness discards it, and the cap-hit warnings are only on stderr).
# Usage: make-shims.sh <real-bin> <arm> <out-dir>   -> <out-dir>/manuk-<arm> (exec-able shim), log: <out-dir>/<arm>.stderr.log
set -eu
REAL=$1 ARM=$2 OUT=$3
mkdir -p "$OUT"
cat > "$OUT/manuk-$ARM" <<SH
#!/usr/bin/env bash
tmp=\$(mktemp)
"$REAL" "\$@" 2>"\$tmp"; rc=\$?
{ echo "### \$(date +%T) \$*"; cat "\$tmp"; } >> "$OUT/$ARM.stderr.log"
cat "\$tmp" >&2; rm -f "\$tmp"; exit \$rc
SH
chmod +x "$OUT/manuk-$ARM"
