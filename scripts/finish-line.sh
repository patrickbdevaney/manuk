#!/usr/bin/env bash
# FL.0: finish-line scoreboard (wiring only). See scripts/finish-line.py.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 "$here/finish-line.py" "$@"
