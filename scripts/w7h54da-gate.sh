#!/bin/bash
# W7.H5.4.d.a gate: the scorecard reference capture retry. Proves, on local fixture pages and a Chrome wrapper that
# writes no PNG on a site's first capture (FLAKY=1) or on every capture (FLAKY=2):
#   A  retry OFF (legacy)        -> every flaky site is scored noref
#   B  retry ON, FLAKY=1         -> every site scored, each retry logged 'recovered'
#   C  retry ON, FLAKY=2         -> every site still noref, each retry logged 'failed' (broken-input control)
# Exits non-zero unless all three hold. Override the harness with HSC=... to prove the gate can go red (mutation).
# Usage: scripts/w7h54da-gate.sh   (needs google-chrome on PATH or REAL_CHROME=..., python3 + PIL)
set -u
cd "$(dirname "$0")/.."
touch .git/sprint-working 2>/dev/null || true
HSC=${HSC:-scripts/human-scorecard.py}
REAL_CHROME=${REAL_CHROME:-google-chrome}
LOG=${LOG:-docs/sprint/w7/HUMAN-SCORECARD-H54da-gate.txt}
W=$(mktemp -d /tmp/w7h54da.XXXXXX)
PORT=${PORT:-18765}
export MANUK_CHROME_PIN=${MANUK_CHROME_PIN:-$(cat docs/sprint/CHROME_PIN)}
mkdir -p "$W/site"
cat > "$W/site/a.html" <<'H'
<!doctype html><html><body style="margin:0;background:#fff"><h1 style="font:bold 48px sans-serif;color:#222;padding:40px">Alpha fixture</h1><div style="background:#c33;height:300px;margin:20px"></div></body></html>
H
cat > "$W/site/b.html" <<'H'
<!doctype html><html><body style="margin:0;background:#eef"><h1 style="font:bold 40px serif;padding:30px">Beta fixture</h1><p style="font:20px sans-serif;padding:0 30px">Body text for the beta page.</p><div style="background:#36c;height:200px;margin:30px"></div></body></html>
H
cat > "$W/site/c.html" <<'H'
<!doctype html><html><body style="margin:0;background:#fff"><h1 style="font:bold 36px sans-serif;padding:24px">Gamma fixture</h1><ul style="font:18px sans-serif"><li>one</li><li>two</li></ul><div style="background:#3a3;height:250px;width:60%;margin:20px"></div></body></html>
H
printf 'id\tcat\turl\nf1\tfixture\thttp://127.0.0.1:%s/a.html\nf2\tfixture\thttp://127.0.0.1:%s/b.html\nf3\tfixture\thttp://127.0.0.1:%s/c.html\n' "$PORT" "$PORT" "$PORT" > "$W/corpus.tsv"
cat > "$W/flaky-chrome.sh" <<EOS
#!/bin/bash
# url is the last argument. FLAKY=1: first capture of each url writes no PNG; FLAKY=2: no capture writes a PNG.
url="\${@: -1}"
state="$W/state-\${RUN_TAG:-x}"; mkdir -p "\$state"
key=\$(printf '%s' "\$url" | md5sum | cut -c1-16)
if [ "\$FLAKY" = "2" ]; then echo "flaky-chrome: no png (always) \$url" >&2; exit 0; fi
if [ "\$FLAKY" = "1" ] && [ ! -e "\$state/\$key" ]; then touch "\$state/\$key"; echo "flaky-chrome: no png (first call) \$url" >&2; exit 0; fi
exec "$REAL_CHROME" "\$@"
EOS
chmod +x "$W/flaky-chrome.sh"
(cd "$W/site" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
SRV=$!
trap 'kill $SRV 2>/dev/null; wait $SRV 2>/dev/null' EXIT
for _ in $(seq 50); do curl -s -o /dev/null "http://127.0.0.1:$PORT/a.html" && break; sleep 0.1; done

run() { # tag, flaky, extra-args, out-name
  local tag=$1 flaky=$2 extra=$3
  echo "=== $tag ==="
  touch .git/sprint-working 2>/dev/null || true
  CHROME_BIN="$W/flaky-chrome.sh" FLAKY=$flaky RUN_TAG=$tag python3 "$HSC" --runs 1 $extra \
    --corpus "$W/corpus.tsv" --out "$W/out-$tag" 2>&1
}
{
  echo "# W7.H5.4.d.a gate log (fixture pages on 127.0.0.1; Chrome wrapper flaky; chrome_ver=$MANUK_CHROME_PIN)"
  run A 1 ""
  run B 1 "--ref-retry"
  run C 2 "--ref-retry"
} > "$W/gate.log" 2>&1
cat "$W/gate.log"
cp "$W/gate.log" "$LOG"

# Assertions read the harness's own summary and rows.
fail=0
chk() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
summ() { cat "$W/out-$1/summary.txt"; }
rows() { python3 -I -c "import json,sys; r=json.load(open(sys.argv[1])); print(sum(1 for x in r if x['cls']=='noref'), sum(1 for x in r if x['cls']!='noref'))" "$W/out-$1/rows.json"; }
read -r A_noref A_scored < <(rows A)
read -r B_noref B_scored < <(rows B)
read -r C_noref C_scored < <(rows C)
chk "A legacy: all 3 flaky sites noref" "[ $A_noref -eq 3 ] && [ $A_scored -eq 0 ]"
chk "A legacy: no retry logged" "! grep -q 'reference retries' '$W/out-A/summary.txt'"
chk "B retry on: all 3 sites scored" "[ $B_scored -eq 3 ] && [ $B_noref -eq 0 ]"
chk "B retry on: 3 of 3 retries recovered and logged" "grep -q 'reference retries: 3 attempted, 3 recovered' '$W/out-B/summary.txt'"
chk "C retry on, always-flaky: still noref, retries logged failed" "[ $C_noref -eq 3 ] && grep -q 'reference retries: 3 attempted, 0 recovered' '$W/out-C/summary.txt'"
chk "rubric constants unchanged" "[ \"\$(git diff -U0 -- scripts/human-scorecard.py | grep -E '^[-+](W, H|GRID|USABLE_D|DEGRADED_D|INK_LO|BLANK_FRAC)' | wc -l)\" -eq 0 ]"
if [ $fail -eq 0 ]; then echo "GATE GREEN"; else echo "GATE RED"; fi
exit $fail
