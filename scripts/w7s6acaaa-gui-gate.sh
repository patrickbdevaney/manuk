#!/usr/bin/env bash
# W7.S6.a.c.a.a.a gate, real window under Xvfb, MANUK_ISOLATE=1: in an isolated tab a click whose handler fetch()es and
# then writes the DOM, and a click whose fetch reaction arms a 500 ms setTimeout, each change the frame with NO further input.
# Mutation: MANUK_ISO_NO_PUMP=1 (the tab's worker never runs the page's event loop between inputs) must go RED.
# usage: scripts/w7s6acaaa-gui-gate.sh   (BIN=path/to/manuk; the renderer is looked up beside it)
set -u
cd "$(dirname "$0")/.."
BIN=${BIN:-target/release/manuk}
D=:97
w=$(mktemp -d); APP=; SRV=; XV=
trap 'kill $APP $SRV $XV 2>/dev/null; rm -rf "$w"' EXIT
cat > "$w/server.py" <<'P'
import http.server, sys
A = b"""<html><head><title>A</title></head><body style='margin:0;background:#fff'>
<div id=bf style='position:absolute;left:100px;top:100px;width:200px;height:60px;background:#ccc' onclick="fetch('/api').then(r=>r.text()).then(t=>{var a=document.getElementById('a');a.textContent=t;a.style.background='#0000ff'})">fetch</div>
<div id=bt style='position:absolute;left:400px;top:100px;width:200px;height:60px;background:#ccc' onclick="fetch('/api2').then(function(){setTimeout(function(){document.getElementById('b').style.background='#00ff00'},500)})">timer</div>
<div id=a style='position:absolute;left:100px;top:300px;width:200px;height:100px;background:#fff'></div>
<div id=b style='position:absolute;left:400px;top:300px;width:200px;height:100px;background:#fff'></div></body></html>"""
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open(sys.argv[2], "a") as f:
            f.write(self.path + "\n")
        body = b"pong" if self.path.startswith("/api") else A
        self.send_response(200)
        self.send_header("content-type", "text/plain" if self.path.startswith("/api") else "text/html")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
P
PORT=$((20000 + RANDOM % 20000))
: > "$w/paths"
python3 -I "$w/server.py" $PORT "$w/paths" & SRV=$!
Xvfb $D -screen 0 1280x900x24 >/dev/null 2>&1 & XV=$!
sleep 2
DISPLAY=$D MANUK_ISOLATE=1 RUST_LOG=${RUST_LOG:-warn} NO_COLOR=1 \
  timeout 90 "$BIN" --allow-private-network browse "http://127.0.0.1:$PORT/a.html" >"$w/gui.log" 2>&1 & APP=$!
python3 - "$w" "$D" <<'P'
import importlib.util, struct, subprocess, sys, time
from PIL import Image
w, disp = sys.argv[1], sys.argv[2]
spec = importlib.util.spec_from_file_location("xtest_drive", "scripts/xtest-drive.py")
xt = importlib.util.module_from_spec(spec); spec.loader.exec_module(xt)
x = xt.Drive(disp)
TOP = 76
def shot():
    p = w + "/s.xwd"
    subprocess.run(["xwd", "-root", "-silent", "-display", disp, "-out", p], check=True)
    d = open(p, "rb").read(); h = struct.unpack(">25I", d[:100]); off = h[0] + h[19] * 12
    return Image.frombuffer("RGBA", (h[4], h[5]), d[off:off + h[12] * h[5]], "raw", "BGRA", h[12], 1).convert("RGB")
def px(img, X, Y):
    return img.getpixel((X, TOP + Y))
def until(f, secs):
    end = time.time() + secs
    while time.time() < end:
        if f():
            return True
        time.sleep(0.2)
    return False
ok = True
def chk(name, c):
    global ok
    print(("PASS " if c else "FAIL ") + name); ok &= bool(c)
chk("isolated page painted", until(lambda: px(shot(), 150, 120) == (231, 231, 231), 40))
chk("page is served by a renderer process", subprocess.run(["pgrep", "-x", "manuk-renderer"], capture_output=True).returncode == 0)
x.move(640, 600); time.sleep(1); x.focus_top(); time.sleep(1)
chk("areas start white", px(shot(), 200, 350) == (255, 255, 255) and px(shot(), 500, 350) == (255, 255, 255))
x.click(200, TOP + 130)   # fetch button: ONE click, then no input at all
chk("fetch().then(write DOM) updates the frame with no further input", until(lambda: px(shot(), 200, 350) == (0, 0, 255), 8))
x.click(500, TOP + 130)   # timer button (a 500 ms setTimeout armed from a fetch reaction)
chk("500 ms setTimeout updates the frame with no further input", until(lambda: px(shot(), 500, 350) == (0, 255, 0), 8))
sys.exit(0 if ok else 1)
P
rc=$?
[ -n "${KEEPLOG:-}" ] && cp "$w/gui.log" /tmp/gui.log
echo "server saw: $(tr '\n' ' ' < "$w/paths")"
exit $rc
