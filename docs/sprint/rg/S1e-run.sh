#!/usr/bin/env bash
# RG.S1.e: is the RG.S1 AHEAD failure a regression? gomail-8, networkin-3, networkin-4, opendining-8 x6 under two binaries,
# run concurrently (interleaved the same day): HEAD manuk-mcp and the pre-RG.S1 manuk-mcp (built from 9bf333bf2 = dd79e2f9c^).
# Launchers: S1e-mcp-wrap.sh drops the '--backend engine' pair the manuk arm passes (the pre-RG.S1 binary rejects it).
# Profiles are left at each binary's shipped default (pre: full; HEAD: lean since W7.P3.b), which is the as-specified comparison.
# Resumable: real_run.py skips (arm,task,run) rows already in --out. Run from the repo root; needs MANUK_CHROME_PIN.
# Then: python3 -I bench/agent-tasks/rg_s1e_tally.py --pin "$MANUK_CHROME_PIN" --judge openai/gpt-oss-120b \
#         --head docs/sprint/rg/S1e-real-head.tsv --pre docs/sprint/rg/S1e-real-pre.tsv
set -u
: "${MANUK_CHROME_PIN:?set MANUK_CHROME_PIN}"
TASKS=gomail-8,networkin-3,networkin-4,opendining-8
D=docs/sprint/rg; T=$HOME/.cache/manuk-real/S1e
HEAD_BIN=${S1E_HEAD_BIN:-/home/patrickd/manuk-bin/manuk-mcp-head}
PRE_BIN=${S1E_PRE_BIN:-/home/patrickd/manuk-bin/manuk-mcp-pre}
WRAP=$(cd "$(dirname "$0")" && pwd)/S1e-mcp-wrap.sh
mkdir -p /home/patrickd/manuk-bin
cp "$WRAP" /home/patrickd/manuk-bin/head-wrap; cp "$WRAP" /home/patrickd/manuk-bin/pre-wrap
S1E_BIN="$HEAD_BIN" MANUK_MCP_BIN=/home/patrickd/manuk-bin/head-wrap python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 6 --judge --jobs 2 --tasks $TASKS \
  --out $D/S1e-real-head.tsv --transcripts $T/head &
S1E_BIN="$PRE_BIN" MANUK_MCP_BIN=/home/patrickd/manuk-bin/pre-wrap python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 6 --judge --jobs 2 --tasks $TASKS \
  --out $D/S1e-real-pre.tsv --transcripts $T/pre &
wait
echo S1E-DONE
