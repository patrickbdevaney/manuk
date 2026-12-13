#!/usr/bin/env bash
# RG.S1.e launcher: runs $S1E_BIN with every "--backend engine" pair removed. run_arm.py's manuk arm passes
# "--backend engine", which the pre-RG.S1 manuk-mcp rejects ("--backend takes `chrome`"); the engine is its default,
# so dropping the pair gives both binaries the same backend. Nothing else is changed.
set -u
args=("$@"); out=(); i=0
while [ "$i" -lt "${#args[@]}" ]; do
  if [ "${args[$i]}" = "--backend" ] && [ "${args[$((i+1))]:-}" = "engine" ]; then i=$((i+2)); continue; fi
  out+=("${args[$i]}"); i=$((i+1))
done
exec "$S1E_BIN" "${out[@]}"
