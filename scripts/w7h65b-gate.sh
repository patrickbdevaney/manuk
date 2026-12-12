#!/usr/bin/env bash
# W7.H6.5.b gate, real window: MANUK_ISOLATE=1 `manuk browse` under Xvfb with two tabs (A red @127.0.0.1, B green @localhost,
# two sites -> two renderers). SIGSTOP tab A's renderer, wheel on A (the request that hangs), Ctrl+Tab at once:
# the window must show tab B's page within 1 s while the hang deadline is still the default 10 s.
# Red control: MUT=sync -> MANUK_ISO_SYNC=1 (the UI thread waits for every renderer reply, the old behaviour).
# Prints HUNG_TAB_UI=pass|fail.
set -u
cd "$(dirname "$0")/.."
BIN=${BIN:-target/release/manuk}
D=:96
w=$(mktemp -d); [ -n "${KEEP:-}" ] && w=/tmp/h65b && mkdir -p $w; trap 'pkill -CONT -f "manuk-renderer --site" 2>/dev/null; pkill -x manuk; kill $SRV $XV 2>/dev/null; [ -n "${KEEP:-}" ] || rm -rf "$w"' EXIT
mkdir "$w/www"
echo "<html><head><title>A</title></head><body style='margin:0;background:#d33'><h1>tab A</h1><div style='height:3000px'></div></body></html>" > "$w/www/a.html"
echo "<html><head><title>B</title></head><body style='margin:0;background:#3a3'><h1>tab B</h1><div style='height:3000px'></div></body></html>" > "$w/www/b.html"
PORT=$((20000 + RANDOM % 20000))
(cd "$w/www" && exec python3 -m http.server $PORT --bind 0.0.0.0 >/dev/null 2>&1) & SRV=$!
Xvfb $D -screen 0 1280x800x24 >/dev/null 2>&1 & XV=$!
sleep 2
ENVS=(MANUK_ISOLATE=1)
[ "${MUT:-}" = sync ] && ENVS+=(MANUK_ISO_SYNC=1)
env DISPLAY=$D "${ENVS[@]}" timeout 120 "$BIN" --allow-private-network browse "http://127.0.0.1:$PORT/a.html" >"$w/gui.log" 2>&1 &
sleep 12
cat > "$w/drive.py" <<'PY'
import ctypes, sys, time, subprocess, struct, os
from PIL import Image
w, port = sys.argv[1], sys.argv[2]
x11 = ctypes.CDLL('libX11.so.6'); xt = ctypes.CDLL('libXtst.so.6')
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
d = ctypes.c_void_p(x11.XOpenDisplay(None))
def kc(n): return x11.XKeysymToKeycode(d, ctypes.c_ulong(x11.XStringToKeysym(n.encode())))
def key(name, mods=()):
    for m in mods: xt.XTestFakeKeyEvent(d, kc(m), 1, 0)
    xt.XTestFakeKeyEvent(d, kc(name), 1, 0); xt.XTestFakeKeyEvent(d, kc(name), 0, 0)
    for m in reversed(mods): xt.XTestFakeKeyEvent(d, kc(m), 0, 0)
    x11.XFlush(d); time.sleep(0.12)
names = {':': 'colon', '/': 'slash', '.': 'period'}
def shot(tag):
    p = f"{w}/{tag}.xwd"
    subprocess.run(["xwd", "-root", "-silent", "-out", p], check=True)
    dd = open(p, 'rb').read(); h = struct.unpack(">25I", dd[:100]); off = h[0] + h[19] * 12
    return Image.frombuffer("RGBA", (h[4], h[5]), dd[off:off + h[12] * h[5]], "raw", "BGRA", h[12], 1).convert("RGB").getpixel((900, 500))
def pid_of(site):
    out = subprocess.run(["pgrep", "-af", "manuk-renderer --site " + site], capture_output=True, text=True).stdout.split()
    return int(out[0]) if out else 0
root = x11.XDefaultRootWindow(d)
rr, pr = ctypes.c_ulong(), ctypes.c_ulong(); kids = ctypes.POINTER(ctypes.c_ulong)(); n = ctypes.c_uint()
x11.XQueryTree(d, ctypes.c_ulong(root), ctypes.byref(rr), ctypes.byref(pr), ctypes.byref(kids), ctypes.byref(n))
for i in range(n.value): x11.XSetInputFocus(d, ctypes.c_ulong(kids[i]), 2, 0)
xt.XTestFakeMotionEvent(d, 0, 700, 500, 0); x11.XFlush(d); time.sleep(0.3)
key('t', ['Control_L']); key('l', ['Control_L'])
for c in f"http://localhost:{port}/b.html": key('semicolon', ['Shift_L']) if c == ':' else key(names.get(c, c))
key('Return'); time.sleep(5)
red = lambda p: p[0] > p[1] + 60 and p[0] > p[2] + 60
green = lambda p: p[1] > p[0] + 60 and p[1] > p[2] + 60
pb = shot("b_live")
key('Tab', ['Control_L']); time.sleep(1.5)
pa = shot("a_live")
pa_pid, pb_pid = pid_of("127.0.0.1"), pid_of("localhost")
print(f"a_live={pa} b_live={pb} a_pid={pa_pid} b_pid={pb_pid}")
os.kill(pa_pid, 19)                      # SIGSTOP tab A's renderer
t0 = time.time()
xt.XTestFakeButtonEvent(d, 5, 1, 0); xt.XTestFakeButtonEvent(d, 5, 0, 0); x11.XFlush(d)   # wheel down on A: hangs its worker
time.sleep(0.4)
key('Tab', ['Control_L'])                # Ctrl+Tab -> B
time.sleep(0.6)
ps = shot("after")
dt = time.time() - t0
print(f"after_ctrl_tab={ps} elapsed_s={dt:.2f}")
ok = True
def chk(name, c):
    global ok; print(("PASS " if c else "FAIL ") + name); ok &= bool(c)
chk("two renderers up, tab A red / tab B green before the hang", red(pa) and green(pb) and pa_pid and pb_pid and pa_pid != pb_pid)
chk("within 1 s of Ctrl+Tab (A's renderer stopped, deadline 10 s) the window shows tab B's page", green(ps) and dt < 2.0)
os.kill(pa_pid, 18)
sys.exit(0 if ok else 1)
PY
DISPLAY=$D python3 -I "$w/drive.py" "$w" "$PORT"; rc=$?
echo "HUNG_TAB_UI=$([ $rc = 0 ] && echo pass || echo fail) mut=${MUT:-none}"
exit $rc
