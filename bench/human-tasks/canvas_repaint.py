#!/usr/bin/env python3
"""FL.H2.c gate: a <canvas> 2D animation driven by setInterval repaints in the real manuk window.
    python3 bench/human-tasks/canvas_repaint.py [--arm manuk|chrome]
Serves fixtures/canvas.html, grabs the canvas rectangle 2 s apart; passes iff >= 1% of it differs and it is not all black."""
import argparse, http.server, pathlib, sys, threading, time
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import run
ap = argparse.ArgumentParser(); ap.add_argument("--arm", default="manuk"); ap.add_argument("--page", default="canvas.html", help="fixture; canvas_static.html is the deliberately-still control"); a = ap.parse_args()
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *x): pass
    def __init__(s, *x, **k): super().__init__(*x, directory=str(run.HERE / "fixtures"), **k)
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Q); threading.Thread(target=srv.serve_forever, daemon=True).start()
arm = run.ManukArm(":113") if a.arm == "manuk" else run.ChromeArm(9461)
try:
    arm.goto(f"http://127.0.0.1:{srv.server_address[1]}/{a.page}")
    r = (0, 0, 300, 150)
    s1 = arm.shot(); time.sleep(2.0); s2 = arm.shot()
    d, c = run.pdiff(s1, s2, r), run.colours(s2, r)
    ok = d >= 0.01 and c >= 3
    print(f"{a.arm} canvas_repaint {'PASS' if ok else 'FAIL'} diff={d:.3f} colours={c}"); sys.exit(0 if ok else 1)
finally: arm.close()
