#!/usr/bin/env bash
# USABLE.1.b.a.a.a.b.b.a.a.a gate: MANUK_CASCADE_PROFILE=1 x3 on the apnews-SHAPED offline fixture.
# Sums has_ms + recover_ms over every CASCADE PHASES line of each run; fails if any run's sum is >= LIMIT_MS
# or if a run produced no CASCADE PHASES lines (a silent profiler must not pass the gate).
# NOT apnews: live apnews.com is a Cloudflare 403 (2026-12-25). Numbers are for this fixture only.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
touch "$root/.git/sprint-working" 2>/dev/null
bin="${MANUK_BIN:-$root/target/release/manuk}"
limit="${LIMIT_MS:-3000}"
work="${WORK_DIR:-/tmp/apnews-shaped}"
python3 -I "$here/gen.py" "$work" >/dev/null || exit 2
fail=0
for run in 1 2 3; do
  log="$work/run$run.log"
  MANUK_CASCADE_PROFILE=1 timeout 300 "$bin" render "file://$work/index.html" --gui-path -o "$work/run$run.png" 2>&1 \
    | sed 's/\x1b\[[0-9;]*m//g' > "$log"
  sum=$(grep "CASCADE PHASES" "$log" | python3 -I -c '
import re,sys
n=0; tot=0.0
for line in sys.stdin:
    m1=re.search(r"[ ]has_ms=([0-9.]+)", line); m2=re.search(r"[ ]recover_ms=([0-9.]+)", line)
    if m1 and m2:
        n+=1; tot+=float(m1.group(1))+float(m2.group(1))
print(f"{n} {tot:.1f}")')
  n=${sum% *}; ms=${sum#* }
  echo "run$run cascade_passes=$n has_ms+recover_ms=$ms chrome_ver=${MANUK_CHROME_PIN:-unset}"
  if [ "$n" -eq 0 ]; then echo "RED: run$run has no CASCADE PHASES lines"; fail=1; continue; fi
  if python3 -I -c "import sys; sys.exit(0 if float('$ms') < float('$limit') else 1)"; then :; else
    echo "RED: run$run sum $ms >= $limit"; fail=1; fi
done
if [ "$fail" -eq 0 ]; then echo "GREEN: 3/3 runs under $limit ms"; fi
exit "$fail"
