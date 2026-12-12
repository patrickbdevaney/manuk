#!/usr/bin/env bash
# W7.S6.a.c.a gate: with MANUK_ISOLATE=1 the shell's tabs are IsoTabs. SIGKILL tab A's renderer from outside:
# A's window frame becomes the crash page, tab B's frame is byte-identical and still scrolls, Ctrl+R-style reload
# respawns A (new pid, page back). MANUK_ISO_SKIP_CRASH_PAGE=1 is the mutation (must go RED).
# usage: scripts/w7s6aca-gate.sh [path/to/manuk]   (renderer is looked up beside it)
set -u
cd "$(dirname "$0")/.."
BIN=${1:-target/release/manuk}
work=$(mktemp -d); trap 'kill $SRV 2>/dev/null; rm -rf "$work"' EXIT
mkdir "$work/www"
echo "<html><head><title>A</title></head><body style='margin:0;background:#d33'><h1 style='color:#fff'>tab A page</h1><div style='height:2000px'></div></body></html>" > "$work/www/a.html"
echo "<html><head><title>B</title></head><body style='margin:0;background:#3a3'><h1 style='color:#fff'>tab B page</h1><div style='height:2000px'></div></body></html>" > "$work/www/b.html"
PORT=$((20000 + RANDOM % 20000))
(cd "$work/www" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) & SRV=$!
sleep 1
MANUK_ISOLATE=1 "$BIN" --allow-private-network iso-probe "http://127.0.0.1:$PORT/a.html" "http://127.0.0.1:$PORT/b.html" --out "$work/out" > "$work/probe.txt" 2> "$work/err.txt"
echo "probe exit=$?"; cat "$work/probe.txt"
python3 -I - "$work" <<'P'
import sys
from PIL import Image
w=sys.argv[1]
def im(n): return Image.open(f"{w}/out/{n}.png").convert("RGB")
def px(n,x=500,y=300): return im(n).getpixel((x,y))
kv=dict(t.split("=",1) for l in open(f"{w}/probe.txt") for t in l.split())
ok=True
def chk(name,c):
    global ok
    print(("PASS " if c else "FAIL ")+name); ok&=bool(c)
red=lambda p:p[0]>180 and p[1]<80
green=lambda p:p[1]>140 and p[0]<100
chk("A live before kill (red page below chrome)", kv.get("a_state0")=="live" and red(px("a0")))
chk("B live before kill (green)", green(px("b0")))
chk("A crashed after SIGKILL", kv.get("a_state1")=="crashed")
chk("A window frame is the crash page (not red, light bg)", not red(px("a1")) and px("a1")[0]>200)
chk("B still painting, frame unchanged", kv.get("b_state1")=="live" and im("b1").tobytes()==im("b0").tobytes())
chk("B still answers scroll", kv.get("b_scroll_ok")=="True" or kv.get("b_scroll_ok")=="true")
chk("reload respawned A (live, new pid, red again)", kv.get("a_state2")=="live" and kv.get("a_pid2")!=kv.get("a_pid") and red(px("a2")))
sys.exit(0 if ok else 1)
P
