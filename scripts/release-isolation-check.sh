#!/usr/bin/env bash
# FL.S1.c.b gate: the release download isolates by itself. Copies ONE file (the `manuk` binary) into an empty
# directory and, with MANUK_ISOLATE and MANUK_RENDERER unset, loads two http tabs through `iso-probe`. While page A's
# script is being fetched the server inspects /proc: a child of that same file must be running as `--site`, with
# every thread under a seccomp filter. Linux with Landlock only.
#
# usage: scripts/release-isolation-check.sh [--bin PATH]     (default target/release/manuk)
#   red control: MANUK_RENDERER=/nonexistent (the renderer is left out) must fail.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$ROOT/target/release/manuk"
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN="$2"; shift 2 ;;
    *) echo "release-isolation: unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -f "$BIN" ] || { echo "release-isolation: FAIL no binary at $BIN" >&2; exit 1; }
W="$(mktemp -d)"; SRV=""; trap '[ -n "$SRV" ] && kill "$SRV" 2>/dev/null; rm -rf "$W"' EXIT
mkdir "$W/unpacked" "$W/state" "$W/out"
install -m 755 "$BIN" "$W/unpacked/manuk"

cat > "$W/serve.py" <<'PY'
import glob, http.server, os, sys
exe, seen, port = os.path.realpath(sys.argv[1]), sys.argv[2], sys.argv[3]
def renderers():
    for d in glob.glob("/proc/[0-9]*"):
        try:
            if os.readlink(d + "/exe") != exe or b"--site" not in open(d + "/cmdline", "rb").read().split(b"\0"):
                continue
            modes = [l.split()[1] for t in glob.glob(d + "/task/*/status") for l in open(t) if l.startswith("Seccomp:")]
        except OSError:
            continue
        yield "pid=%s threads=%d seccomp=%s" % (d[6:], len(modes), ",".join(sorted(set(modes))))
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/probe.js":
            with open(seen, "a") as f:
                f.write("".join(r + "\n" for r in renderers()))
            body, kind = b"", "text/javascript"
        else:
            src = '<script src="/probe.js"></script>' if self.path == "/a.html" else ""
            body, kind = ("<title>t</title><h1>%s</h1>%s" % (self.path, src)).encode(), "text/html"
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
open(port, "w").write(str(s.server_address[1]))
s.serve_forever()
PY
python3 -I "$W/serve.py" "$W/unpacked/manuk" "$W/seen" "$W/port" & SRV=$!
for _ in $(seq 100); do [ -s "$W/port" ] && break; sleep 0.1; done
P=$(cat "$W/port")

(cd "$W/unpacked" && env -u MANUK_ISOLATE -u MANUK_ISO_SKIP_CRASH_PAGE MANUK_STATE="$W/state" timeout -s KILL 120 \
  ./manuk --allow-private-network iso-probe "http://127.0.0.1:$P/a.html" "http://127.0.0.1:$P/b.html" --out "$W/out") \
  > "$W/probe.txt" 2> "$W/err.txt"
RC=$?
fail() { echo "release-isolation: FAIL $*"; sed 's/^/  | /' "$W/probe.txt"; tail -5 "$W/err.txt" | sed 's/^/  ! /'; exit 1; }
[ $RC = 0 ] || fail "iso-probe rc=$RC"
[ "$(ls -A "$W/unpacked")" = manuk ] || fail "the directory holds more than the one file: $(ls -A "$W/unpacked")"
[ -s "$W/seen" ] || fail "no renderer child of the unpacked file was running while the page loaded"
grep -vq ' seccomp=2$' "$W/seen" && fail "a renderer thread has no seccomp filter: $(cat "$W/seen")"
A=$(sed -n 's/^a_pid=//p' "$W/probe.txt")
grep -q "^pid=$A " "$W/seen" || fail "tab A's renderer (pid $A) is not one of: $(cat "$W/seen")"
echo "release-isolation: PASS $(head -2 "$W/seen" | tr '\n' ' ')"
