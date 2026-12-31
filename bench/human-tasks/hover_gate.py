#!/usr/bin/env python3
"""FL.H2.h gate: in the real `manuk browse` window, pointing at a menu opens it.

fixtures/menu_hover.html has three dropdowns behind a CSS transition: `:hover` only, `mouseenter` script, click-toggled.
Each panel must be painted within 1.0 s of the pointer arriving (hover rows) or of the click (click row), and the
`:hover` panel must close when the pointer leaves. Red control: MANUK_NO_GUI_HOVER=1 (both hover rows fail).
Run for both tab paths: default, and MANUK_ISOLATE=0. Exit 0 iff every row passes.
"""
import http.server, sys, threading, time
sys.dont_write_bytecode = True
import run

class H(http.server.SimpleHTTPRequestHandler):
    def __init__(s, *a, **k): super().__init__(*a, directory=str(run.HERE / "fixtures"), **k)
    def log_message(self, *a): pass

def move(arm, x, y):
    arm.xt.XTestFakeMotionEvent(arm.d, 0, x, y + run.TOP, 0); arm.x11.XFlush(arm.d)

def open_at(arm, x):   # panel colour #06c under the trigger at x (the window shifts exact values: test dominance)
    r, g, b = arm.shot().getpixel((x + 200, 180))
    return b > 150 and r < 100

def within(cond, secs):
    t0 = time.time()
    while True:
        if cond(): return True
        if time.time() - t0 > secs: return False
        time.sleep(0.1)

def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
    arm = run.ManukArm(":143"); ok = True
    try:
        arm.goto(f"http://127.0.0.1:{srv.server_address[1]}/menu_hover.html")
        move(arm, 500, 500); time.sleep(0.5)
        rows = []
        rows.append(("closed at rest", not any(open_at(arm, x) for x in (0, 300, 600))))
        move(arm, 80, 20); rows.append(("css :hover opens", within(lambda: open_at(arm, 0), 1.0)))
        move(arm, 500, 500); rows.append(("css :hover closes", within(lambda: not open_at(arm, 0), 1.0)))
        move(arm, 380, 20); rows.append(("mouseenter opens", within(lambda: open_at(arm, 300), 1.0)))
        move(arm, 680, 20); time.sleep(0.3); arm.xt.XTestFakeButtonEvent(arm.d, 1, 1, 0); arm.xt.XTestFakeButtonEvent(arm.d, 1, 0, 0); arm.x11.XFlush(arm.d)
        rows.append(("click toggle opens", within(lambda: open_at(arm, 600), 1.0)))
        for name, passed in rows:
            print(f"{'PASS' if passed else 'FAIL'}  {name}"); ok &= passed
    finally:
        arm.close(); srv.shutdown()
    return 0 if ok else 1

if __name__ == "__main__":
    sys.exit(main())
