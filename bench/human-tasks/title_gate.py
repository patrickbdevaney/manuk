#!/usr/bin/env python3
"""FL.H2.e gate: the window title follows `document.title` / `pushState` and is set at navigation commit.

Drives the real `manuk browse` window under Xvfb (the H2 harness's manuk arm) against a local server, on both the
sandboxed-renderer path (default) and the in-process path (MANUK_ISOLATE=0):
  spa    a link whose handler calls preventDefault, pushState and `document.title =`: new title within 1 s of the click
  slow   a link to a page with a blocking script the server holds for 20 s: its <title> within 2 s of the click
  timer  a `document.title =` from a timer armed by a click: seen within 3 s
Red control: MANUK_NO_TITLE_SYNC=1 (title only when a load finishes). Exit 0 iff every row passes.
"""
import http.server, os, sys, threading, time
sys.dont_write_bytecode = True
import run

PAGES = {
    "/spa.html": """<title>spa home</title><body style="margin:0;font:18px sans-serif">
<a href="/never" style="display:block;height:60px;background:#cde">route</a><script>
document.querySelector('a').addEventListener('click',function(e){e.preventDefault();
history.pushState({},'','/routed');document.title='spa routed'})</script>""",
    "/start.html": """<title>start page</title><body style="margin:0;font:18px sans-serif">
<a href="/slow.html" style="display:block;height:60px;background:#dec">slow</a>""",
    "/slow.html": """<!doctype html><title>slow target</title><script src="/slow.js"></script><p>done""",
    "/timer.html": """<title>before timer</title><body style="margin:0"><button style="display:block;width:200px;height:60px">go</button>
<script>document.querySelector('button').addEventListener('click',function(){setTimeout(function(){document.title='after timer'},800)})</script>""",
}
HOLD = 20

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path == "/slow.js":
            time.sleep(HOLD); body, kind = b"", "text/javascript"
        else:
            body, kind = PAGES.get(self.path, "<title>not here</title>").encode(), "text/html"
        self.send_response(200); self.send_header("content-type", kind); self.send_header("cache-control", "no-store")
        self.send_header("content-length", str(len(body))); self.end_headers()
        try: self.wfile.write(body)
        except OSError: pass

def waited(arm, want, limit):
    t0 = time.time()
    while True:
        got = arm.title()
        if got == f"{want} \u2014 manuk": return True, time.time() - t0, got
        if time.time() - t0 > limit: return False, time.time() - t0, got
        time.sleep(0.1)

def press(arm, x, y):
    """A real XTEST click that returns at the button release (ManukArm.click sleeps 1.5 s after it)."""
    arm.xt.XTestFakeMotionEvent(arm.d, 0, x, y + run.TOP, 0); arm.x11.XFlush(arm.d); time.sleep(0.25)
    arm.xt.XTestFakeButtonEvent(arm.d, 1, 1, 0); arm.xt.XTestFakeButtonEvent(arm.d, 1, 0, 0); arm.x11.XFlush(arm.d)

def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    ok = True
    for disp, path, isolate in ((":130", "isolated", None), (":131", "in-process", "0")):
        if isolate is None: os.environ.pop("MANUK_ISOLATE", None)
        else: os.environ["MANUK_ISOLATE"] = isolate
        arm = run.ManukArm(disp)
        try:
            for name, start, want, limit in (("spa", "/spa.html", "spa routed", 1.0),
                                                    ("slow", "/start.html", "slow target", 2.0),
                                                    ("timer", "/timer.html", "after timer", 3.0)):
                arm.goto(base + start)
                press(arm, 40, 30)
                passed, secs, got = waited(arm, want, limit)
                ok &= passed
                print(f"TITLE {path} {name}: {'PASS' if passed else 'FAIL'} {secs:.2f}s title={got!r}", flush=True)
        finally:
            arm.close()
    print("TITLE_GATE", "PASS" if ok else "FAIL")
    return 0 if ok else 1

if __name__ == "__main__":
    sys.exit(main())
