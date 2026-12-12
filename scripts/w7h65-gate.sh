#!/usr/bin/env bash
# W7.H6.5 gate: crash isolation in the shell. Two isolated tabs (MANUK_ISOLATE=1, each its own manuk-renderer):
#  (1) SIGKILL tab A's renderer  -> A shows the crash page, B's frame is byte-identical and still scrolls, reload respawns A;
#  (2) SIGSTOP A's new renderer (a hung tab) -> the shell's paint of A returns within the hang deadline with the crash
#      page, the stopped renderer is killed, B still paints/scrolls, reload respawns A.
# Red controls: MUT=crash -> MANUK_ISO_SKIP_CRASH_PAGE=1; MUT=hang -> MANUK_ISO_HANG_MS=0 (no deadline: the probe
# freezes on the hung tab and is cut by the outer 60 s guard).
# usage: scripts/w7h65-gate.sh [path/to/manuk]   (renderer is looked up beside it). Prints CRASH_ISOLATION=pass|fail.
set -u
cd "$(dirname "$0")/.."
BIN=${1:-target/release/manuk}
work=$(mktemp -d); trap 'kill $SRV 2>/dev/null; pkill -KILL -f "manuk-renderer --site 127.0.0.1" 2>/dev/null; rm -rf "$work"' EXIT
mkdir "$work/www"
echo "<html><head><title>A</title></head><body style='margin:0;background:#d33'><h1 style='color:#fff'>tab A page</h1><div style='height:2000px'></div></body></html>" > "$work/www/a.html"
echo "<html><head><title>B</title></head><body style='margin:0;background:#3a3'><h1 style='color:#fff'>tab B page</h1><div style='height:2000px'></div></body></html>" > "$work/www/b.html"
PORT=$((20000 + RANDOM % 20000))
(cd "$work/www" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) & SRV=$!
sleep 1
ENVS=(MANUK_ISOLATE=1 MANUK_ISO_HANG_MS=3000)
case "${MUT:-}" in
  crash) ENVS+=(MANUK_ISO_SKIP_CRASH_PAGE=1);;
  hang) ENVS+=(MANUK_ISO_HANG_MS=0);;
esac
# The 60 s guard is the gate's own clock on the PROBE (not on the wall): a frozen shell must end the run red.
env "${ENVS[@]}" timeout -s KILL 60 "$BIN" --allow-private-network iso-probe "http://127.0.0.1:$PORT/a.html" "http://127.0.0.1:$PORT/b.html" --out "$work/out" > "$work/probe.txt" 2> "$work/err.txt"
echo "probe exit=$? mut=${MUT:-none}"; cat "$work/probe.txt"
python3 -I - "$work" <<'P'
import sys, os
from PIL import Image
w=sys.argv[1]
def im(n): return Image.open(f"{w}/out/{n}.png").convert("RGB")
def px(n,x=500,y=300):
    try: return im(n).getpixel((x,y))
    except Exception: return (0,0,0)
def same(a,b):
    try: return im(a).tobytes()==im(b).tobytes()
    except Exception: return False
kv=dict(t.split("=",1) for l in open(f"{w}/probe.txt") for t in l.split() if "=" in t)
ok=True
def chk(name,c):
    global ok
    print(("PASS " if c else "FAIL ")+name); ok&=bool(c)
red=lambda p:p[0]>180 and p[1]<80
green=lambda p:p[1]>140 and p[0]<100
crashpg=lambda p:not red(p) and p[0]>200 and p[1]>200
chk("A live before kill (red)", kv.get("a_state0")=="live" and red(px("a0")))
chk("B live before kill (green)", green(px("b0")))
chk("kill: A crashed, frame is the crash page", kv.get("a_state1")=="crashed" and crashpg(px("a1")))
chk("kill: B frame unchanged and scrolls", kv.get("b_state1")=="live" and same("b0","b1") and kv.get("b_scroll_ok")=="true")
chk("kill: reload respawned A (new pid, red)", kv.get("a_state2")=="live" and kv.get("a_pid2") not in (None,"0",kv.get("a_pid")) and red(px("a2")))
hw=int(kv.get("hang_wait_ms","999999"))
chk(f"hang: shell got A's frame back in {hw} ms (deadline 3000 + 2000 slack)", hw<=5000)
chk("hang: A crashed, frame is the crash page, stopped renderer reaped", kv.get("a_state3")=="crashed" and crashpg(px("a3")) and kv.get("hung_pid_gone")=="true")
chk("hang: B (scrolled 60px earlier) still paints its page and scrolls", kv.get("b_state3")=="live" and green(px("b3")) and kv.get("b_scroll_ok3")=="true")
chk("hang: reload respawned A (red)", kv.get("a_state4")=="live" and red(px("a4")))
print("CRASH_ISOLATION="+("pass" if ok else "fail"))
sys.exit(0 if ok else 1)
P
