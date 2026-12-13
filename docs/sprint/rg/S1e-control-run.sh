#!/usr/bin/env bash
# RG.S1.e profile-matched control: HEAD manuk-mcp with MANUK_AGENT_PROFILE=full (what pre-RG.S1 shipped), x6 on the same
# four tasks, interleaved with nothing (pre rows are S1e-real-pre.tsv from the same day). Run from the repo root.
set -u
: "${MANUK_CHROME_PIN:?set MANUK_CHROME_PIN}"
cp "$(dirname "$0")/S1e-mcp-wrap.sh" /home/patrickd/manuk-bin/head-wrap
printf '#!/usr/bin/env bash\nMANUK_AGENT_PROFILE=full exec /home/patrickd/manuk-bin/head-wrap "$@"\n' > /home/patrickd/manuk-bin/headfull-wrap
chmod +x /home/patrickd/manuk-bin/headfull-wrap
S1E_BIN=/home/patrickd/manuk-bin/manuk-mcp-head MANUK_MCP_BIN=/home/patrickd/manuk-bin/headfull-wrap \
  python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 6 --judge --jobs 3 \
  --tasks gomail-8,networkin-3,networkin-4,opendining-8 --out docs/sprint/rg/S1e-real-head-fullprofile.tsv \
  --transcripts "$HOME/.cache/manuk-real/S1e/head-full"
echo S1E-CONTROL-DONE
