#!/usr/bin/env bash
# W7.S6.a.c.a.a gate, real window under Xvfb, MANUK_ISOLATE=1: in an isolated tab, drag-select + Ctrl+C copies the
# line; a click focuses an input and typing changes the frame; Enter submits the typed value to the server; Ctrl+F
# scrolls to and highlights a match far below the fold; and during a 2 s page load the UI thread takes keys with
# no key waiting >= 50 ms. Mutations: MANUK_ISO_DROP_KEYS=1 (keys route nowhere) and MANUK_ISO_SYNC=1 (load on the UI
# thread) must each go RED.
# usage: scripts/w7s6acaa-gui-gate.sh   (BIN=path/to/manuk; the renderer is looked up beside it)
set -u
cd "$(dirname "$0")/.."
BIN=${BIN:-target/release/manuk}
D=:96
w=$(mktemp -d); APP=; SRV=; XV=
trap 'kill $APP $SRV $XV 2>/dev/null; rm -rf "$w"' EXIT
cat > "$w/server.py" <<'P'
import http.server, sys, time
A = b"""<html><head><title>A</title></head><body style='margin:0;background:#fff;font-size:24px'>
<form action='/s' method='get'><input name='q' style='position:absolute;left:100px;top:100px;width:400px;height:40px;font-size:24px'></form>
<div style='position:absolute;left:100px;top:200px'>alpha bravo charlie</div>
<div style='position:absolute;left:100px;top:1800px'>zebraneedle</div><div style='height:2600px'></div></body></html>"""
SLOW = b"<html><head><title>slow</title></head><body style='margin:0;background:#3a3'>slow page</body></html>"
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open(sys.argv[2], "a") as f:
            f.write(self.path + "\n")
        if self.path.startswith("/slow"):
            time.sleep(2)
        body = SLOW if self.path.startswith("/slow") else A
        self.send_response(200)
        self.send_header("content-type", "text/html")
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
DISPLAY=$D MANUK_ISOLATE=1 RUST_LOG=warn,manuk=info,manuk::input=trace NO_COLOR=1 \
  timeout 120 "$BIN" --allow-private-network browse "http://127.0.0.1:$PORT/a.html" >"$w/gui.log" 2>&1 & APP=$!
python3 - "$w" "$D" "$PORT" <<'P'
import datetime, importlib.util, re, struct, subprocess, sys, time
from PIL import Image, ImageChops
w, disp, port = sys.argv[1], sys.argv[2], sys.argv[3]
spec = importlib.util.spec_from_file_location("xtest_drive", "scripts/xtest-drive.py")
xt = importlib.util.module_from_spec(spec); spec.loader.exec_module(xt)
x = xt.Drive(disp)
TOP = 76  # shell chrome height at dpr 1
def shot():
    p = w + "/s.xwd"
    subprocess.run(["xwd", "-root", "-silent", "-display", disp, "-out", p], check=True)
    d = open(p, "rb").read(); h = struct.unpack(">25I", d[:100]); off = h[0] + h[19] * 12
    return Image.frombuffer("RGBA", (h[4], h[5]), d[off:off + h[12] * h[5]], "raw", "BGRA", h[12], 1).convert("RGB")
def log():
    return re.sub(r"\x1b\[[0-9;]*m", "", open(w + "/gui.log", errors="replace").read())
def paths():
    return open(w + "/paths").read().split()
def until(f, secs=15):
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

# the isolated page is on screen (the input's border / text below the chrome)
def painted():
    return len(shot().crop((90, TOP + 90, 520, TOP + 240)).getcolors(100000) or []) > 2
chk("isolated page painted", until(painted, 40))
chk("page is served by a renderer process", subprocess.run(["pgrep", "-x", "manuk-renderer"], capture_output=True).returncode == 0)
x.move(640, 500)
time.sleep(1)
x.focus_top()
time.sleep(1)

# 1. selection + copy
x.drag(101, TOP + 213, 500, TOP + 213)
time.sleep(1)
x.key("c", "Control_L")
chk("drag-select + Ctrl+C copies the line (19 bytes)", until(lambda: re.search(r"copied to clipboard bytes=19\b", log()), 8))

# 2. focus + typing changes the frame
x.click(200, TOP + 120)
time.sleep(1.5)
box = (100, TOP + 100, 500, TOP + 140)
before = shot().crop(box)
x.type("zzzz")
time.sleep(1.5)
after = shot().crop(box)
chk("typing into the input changes the frame", ImageChops.difference(before, after).getbbox() is not None)
x.key("Return")
chk("Enter submits the typed value (server saw /s?q=zzzz)", until(lambda: "/s?q=zzzz" in paths(), 8))
time.sleep(2)

# 3. find-in-page: a match far below the fold is scrolled to and highlighted
def yellow(img):
    c = img.crop((0, TOP, 1280, 768)).getcolors(1 << 20) or []
    return sum(n for n, (r, g, b) in c if r > 200 and g > 100 and b < 170)
y0 = yellow(shot())
x.key("f", "Control_L")
time.sleep(0.5)
x.type("zebraneedle")
chk("find reports one match", until(lambda: 'find "zebraneedle": 1 match' in log() or "find zebraneedle: 1 match" in log(), 8))
time.sleep(2)
y1 = yellow(shot())
print(f"highlight pixels before={y0} after={y1}")
chk("Ctrl+F scrolls to and highlights the match", y1 > y0 + 200)
x.key("Escape")
time.sleep(1)

# 4. a slow (2 s) load leaves the chrome live
x.key("l", "Control_L")
time.sleep(0.3)
x.key("a", "Control_L")
for _ in range(80):
    x.key("BackSpace")
    time.sleep(0.005)
x.type(f"http://127.0.0.1:{port}/slow", gap=0.01)
time.sleep(1)
x.key("Return")
chk("slow page requested", until(lambda: "/slow" in paths(), 8))
x.key("l", "Control_L")
time.sleep(0.2)
sent_at = []
end = time.time() + 1.4
while time.time() < end:
    sent_at.append(time.time())
    x.key("a")
    time.sleep(0.01)
sent = len(sent_at)
time.sleep(3)
stamps = [datetime.datetime.fromisoformat(l.split()[0].replace("Z", "+00:00")).timestamp()
          for l in log().splitlines() if "key press" in l][-sent:]
# Send-to-handled latency per key, not spacing between handled keys: a UI thread blocked for 2 s drains the queue
# in one burst, so spacing would read ~0 (MANUK_ISO_SYNC=1 is the control for exactly this).
gap = max((h - s for s, h in zip(sent_at, stamps)), default=99) * 1000
print(f"keys sent={sent} handled={len(stamps)} max_input_gap_ms={gap:.1f}")
chk("chrome takes every key during the load, max input gap < 50 ms", len(stamps) == sent and gap < 50)
x.key("Escape")
def green():
    r, g, _ = shot().getpixel((900, 500))
    return g - r > 60
chk("the slow page then shows", until(green, 8))
sys.exit(0 if ok else 1)
P
rc=$?
[ -n "${KEEP_LOG:-}" ] && cp "$w/gui.log" "$KEEP_LOG"
exit $rc
