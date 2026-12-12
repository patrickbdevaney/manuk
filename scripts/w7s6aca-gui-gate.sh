#!/usr/bin/env bash
# W7.S6.a.c.a gate, real window: MANUK_ISOLATE=1 `manuk browse` under Xvfb; the page paints from a renderer process;
# SIGKILL that renderer from outside; the window screenshot (xwd of the X root) changes to the crash page by itself.
# MANUK_ISO_SKIP_CRASH_PAGE=1 is the mutation (window stays on the stale page -> must go RED).
set -u
cd "$(dirname "$0")/.."
BIN=${BIN:-target/release/manuk}
D=:97
w=$(mktemp -d); trap 'pkill -x manuk; kill $SRV $XV 2>/dev/null; rm -rf "$w"' EXIT
mkdir "$w/www"; echo "<html><body style='margin:0;background:#d33'><h1>isolated tab</h1></body></html>" > "$w/www/a.html"
PORT=$((20000 + RANDOM % 20000))
(cd "$w/www" && exec python3 -m http.server $PORT --bind 127.0.0.1 >/dev/null 2>&1) & SRV=$!
Xvfb $D -screen 0 1280x800x24 >/dev/null 2>&1 & XV=$!
sleep 2
DISPLAY=$D MANUK_ISOLATE=1 timeout 90 "$BIN" --allow-private-network browse "http://127.0.0.1:$PORT/a.html" >"$w/gui.log" 2>&1 &
sleep 20
P=$(pgrep -x manuk-renderer | head -1); echo "renderer_pid=${P:-none}"
DISPLAY=$D xwd -root -silent -out "$w/live.xwd"
[ -n "$P" ] && kill -9 "$P"
sleep 4
DISPLAY=$D xwd -root -silent -out "$w/dead.xwd"
python3 -I - "$w" <<'P'
import struct,sys
from PIL import Image
def load(p):
    d=open(p,'rb').read(); h=struct.unpack(">25I",d[:100]); off=h[0]+h[19]*12
    return Image.frombuffer("RGBA",(h[4],h[5]),d[off:off+h[12]*h[5]],"raw","BGRA",h[12],1).convert("RGB")
w=sys.argv[1]; live=load(w+"/live.xwd"); dead=load(w+"/dead.xwd")
pl,pd=live.getpixel((900,500)),dead.getpixel((900,500))
print("live page px",pl,"after kill px",pd)
ok=True
def chk(n,c):
    global ok; print(("PASS " if c else "FAIL ")+n); ok&=bool(c)
chk("window shows the renderer's page (red-ish) before the kill", pl[0]>200 and pl[1]<160)
chk("window shows the crash page (light grey) after the kill, with no input", pd[0]>230 and pd[1]>230 and pd[2]>230)
sys.exit(0 if ok else 1)
P
