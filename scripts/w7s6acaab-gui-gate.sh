#!/usr/bin/env bash
# W7.S6.a.c.a.a.b gate, real window under Xvfb, MANUK_ISOLATE=1: an isolated tab (1) reflows when the window is resized,
# (2) enlarges the page on Ctrl+plus, (3) after a 302 shows the final page's title in the window title.
# Mutation: MANUK_ISO_NO_RELAYOUT=1 (the shell never sends the relayout request) must go RED.
# usage: scripts/w7s6acaab-gui-gate.sh   (BIN=path/to/manuk)
set -u
cd "$(dirname "$0")/.."
BIN=${BIN:-target/release/manuk}
D=:96
w=$(mktemp -d); APP=; SRV=; XV=
trap 'kill $APP $SRV $XV 2>/dev/null; rm -rf "$w"' EXIT
cat > "$w/server.py" <<'P'
import http.server, sys
F = b"""<html><head><title>Final Page</title></head><body style='margin:0;background:#fff'>
<div style='position:absolute;left:0;top:20px;width:100px;height:60px;background:#ff0000'></div>
<div style='position:absolute;left:0;top:150px;width:50%;height:60px;background:#0000ff'></div></body></html>"""
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/r":
            self.send_response(302); self.send_header("location", "/final.html"); self.send_header("content-length", "0"); self.end_headers(); return
        self.send_response(200)
        self.send_header("content-type", "text/html")
        self.send_header("content-length", str(len(F)))
        self.end_headers()
        self.wfile.write(F)
    def log_message(self, *a):
        pass
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
P
PORT=$((20000 + RANDOM % 20000))
python3 -I "$w/server.py" $PORT & SRV=$!
Xvfb $D -screen 0 1280x900x24 >/dev/null 2>&1 & XV=$!
sleep 2
DISPLAY=$D MANUK_ISOLATE=1 RUST_LOG=${RUST_LOG:-warn} NO_COLOR=1 \
  timeout 120 "$BIN" --allow-private-network browse "http://127.0.0.1:$PORT/r" >"$w/gui.log" 2>&1 & APP=$!
python3 - "$w" "$D" <<'P'
import ctypes, importlib.util, struct, subprocess, sys, time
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
def run_w(img, Y, col):
    n = 0
    for X in range(img.width):
        if img.getpixel((X, TOP + Y)) == col: n += 1
    return n
def until(f, secs):
    end = time.time() + secs
    while time.time() < end:
        if f():
            return True
        time.sleep(0.3)
    return False
def title():
    out = subprocess.run(["xprop", "-root", "-display", disp, "_NET_ACTIVE_WINDOW"], capture_output=True, text=True).stdout
    t = subprocess.run(["xwininfo", "-root", "-tree", "-display", disp], capture_output=True, text=True).stdout
    return t
def resize_top(W, H):
    X = xt.x11
    root = X.XDefaultRootWindow(x.d)
    r, parent, kids, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    X.XQueryTree(x.d, root, ctypes.byref(r), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n))
    best, area = None, 0
    for i in range(n.value):
        g = [ctypes.c_ulong(), ctypes.c_int(), ctypes.c_int()] + [ctypes.c_uint() for _ in range(4)]
        X.XGetGeometry(x.d, kids[i], *[ctypes.byref(v) for v in g])
        if g[3].value * g[4].value > area: best, area = kids[i], g[3].value * g[4].value
    X.XResizeWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_uint, ctypes.c_uint]
    X.XResizeWindow(x.d, best, W, H); X.XFlush(x.d)
ok = True
def chk(name, c):
    global ok
    print(("PASS " if c else "FAIL ") + name); ok &= bool(c)
RED, BLUE = (255, 0, 0), (0, 0, 255)
chk("isolated page painted", until(lambda: run_w(shot(), 40, RED) > 0, 40))
chk("page is served by a renderer process", subprocess.run(["pgrep", "-x", "manuk-renderer"], capture_output=True).returncode == 0)
x.move(640, 600); time.sleep(1); x.focus_top(); time.sleep(1)
wt = subprocess.run(["xprop", "-display", disp, "-root", "-notype", "_NET_CLIENT_LIST"], capture_output=True, text=True).stdout
img = shot(); b0 = run_w(img, 170, BLUE); r0 = run_w(img, 40, RED)
print("blue0", b0, "red0", r0)
chk("window title follows the 302 to the final page", until(lambda: "Final Page" in subprocess.run(["xwininfo", "-root", "-tree", "-display", disp], capture_output=True, text=True).stdout, 10))
resize_top(700, 700)
chk("resizing the window reflows the page (50% box narrows)", until(lambda: 0 < run_w(shot(), 170, BLUE) < b0 * 0.75, 10))
r1 = run_w(shot(), 40, RED)
x.key("equal", "Control_L")
chk("Ctrl+plus enlarges the page", until(lambda: run_w(shot(), 40, RED) > r1 * 1.05, 10))
sys.exit(0 if ok else 1)
P
rc=$?
[ -n "${KEEPLOG:-}" ] && cp "$w/gui.log" /tmp/gui.log
exit $rc
