#!/usr/bin/env bash
# PEAK.1: CPU profile of the engine. Usage: scripts/cpu-profile.sh [--only SUBSTR] [--no-sample]
# Needs MemAvailable >= 20G (Kimi has priority on this box). Writes docs/perf/CPU-PROFILE.md.
set -euo pipefail
cd "$(dirname "$0")/.."
avail=$(awk '/MemAvailable/{print int($2/1048576)}' /proc/meminfo)
[ "$avail" -ge 20 ] || { echo "MemAvailable ${avail}G < 20G: refusing" >&2; exit 2; }
: "${MANUK_CHROME_PIN:?set MANUK_CHROME_PIN}"
gcc -O2 -o target/cpu-profile-samp scripts/cpu-profile-samp.c
python3 scripts/cpu-profile.py "$@"
python3 scripts/cpu-profile-report.py docs/perf/cpu-profile-runs.json > docs/perf/CPU-PROFILE.md
echo wrote docs/perf/CPU-PROFILE.md
