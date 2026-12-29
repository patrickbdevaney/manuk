#!/usr/bin/env python3
"""FL.H2.g gate: the window shows the parsed document while a page's scripts are still running.

Drives the real `manuk browse` window under Xvfb against a local server that holds the page's script:
  block15  body text, then a parser-blocking <script src> held 15 s
  defer15  body text, with a <script defer src> held 15 s
  block6   as block15, held 6 s (under the engine's 8 s subresource timeout, so the script does run)
Each must paint the text, with its stylesheet applied, within 2.0 s of launching the browser, and then move on
PageDown while the script is still held. block6 must then also show the script's change.
A script-free page is timed first and reported as the same-run control for startup cost.
Red control: MANUK_NO_INTERIM_PAINT=1. Exit 0 iff every row passes.
"""
import ctypes, http.server, subprocess, sys, threading, time
sys.dont_write_bytecode = True
import run

ROWS_RUN = (("block15", "block", 15), ("defer15", "defer", 15), ("block6", "block", 6))
ROWS = "".join(f"<p style='font-size:{18 + i % 7 * 4}px;margin:6px 20px'>paragraph {i} " + "text " * (i % 9 + 1) for i in range(120))
def page(attr):
    return (f"<!doctype html><title>slow {attr}</title><link rel=stylesheet href=/a.css><body style='margin:0'>"
            f"<div class=bar></div>{ROWS}<script {attr} src=/slow.js?HOLD></script>")
FILES = {"/block.html": (page(""), "text/html"), "/defer.html": (page("defer"), "text/html"),
         "/plain.html": (f"<!doctype html><link rel=stylesheet href=/a.css><body style='margin:0'><div class=bar></div>{ROWS}", "text/html"),
         "/a.css": (".bar{height:40px;background:rgb(0,160,0)}", "text/css")}
SCRIPT = "document.title='script ran'"

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        path, _, query = self.path.partition("?")
        if path == "/slow.js":
            time.sleep(int(query)); body, kind = SCRIPT, "text/javascript"
        else:
            body, kind = FILES.get(path, ("", "text/plain"))
            body = body.replace("HOLD", query or "15")
        body = body.encode()
        self.send_response(200); self.send_header("content-type", kind); self.send_header("cache-control", "no-store")
        self.send_header("content-length", str(len(body))); self.end_headers()
        try: self.wfile.write(body)
        except OSError: pass

# By dominant channel: the window's presentation shifts exact values (160 reads back as ~207).
def near(px, c): return all((v > 120) == (w > 120) and (w > 120 or v < 60) for v, w in zip(px, c))
def dark(im): return sum(1 for p in im.crop((0, 60, 600, 600)).convert("RGB").getdata() if max(p) < 96)
def document_shown(im): return near(im.convert("RGB").getpixel((900, 20)), (0, 160, 0)) and dark(im) > 500

def until(cond, limit, t0):
    while time.time() - t0 < limit:
        if cond(): return time.time() - t0
        time.sleep(0.1)
    return None

def row(arm, url, hold, want_final):
    arm.close_win(); (arm.state / "history.json").unlink(missing_ok=True)
    t0 = time.time()
    arm.p = subprocess.Popen([str(run.BIN), "--allow-private-network", "browse", url], env=arm.env(),
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    arm.d = ctypes.c_void_p(arm.x11.XOpenDisplay(arm.disp.encode()))
    time.sleep(0.5)
    shown = until(lambda: document_shown(arm.shot()), 6.0, t0)
    moved = False
    if shown is not None:
        arm._focus()
        s0 = arm.shot(); arm.pagedown(); arm.pagedown()
        moved = run.pdiff(s0, arm.shot()) >= run.SCROLL_MIN and time.time() - t0 < min(hold, 8)
    final = until(lambda: arm.title().startswith("script ran"), hold + 15, t0) if want_final else None
    return shown, moved, final

def fmt(s): return "never" if s is None else f"{s:.2f}s"

def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    ok = True
    arm = run.ManukArm(":132")
    try:
        control, _, _ = row(arm, f"{base}/plain.html", 1, False)
        print(f"INTERIM control (no script): document shown {fmt(control)}", flush=True)
        for name, page_name, hold in ROWS_RUN:
            shown, moved, final = row(arm, f"{base}/{page_name}.html?{hold}", hold, hold < 8)
            passed = shown is not None and shown <= 2.0 and moved and (hold >= 8 or final is not None)
            ok &= passed
            tail = f", script's change {fmt(final)}" if hold < 8 else ""
            print(f"INTERIM {name}: {'PASS' if passed else 'FAIL'} document shown {fmt(shown)}, "
                  f"scrolls while loading {moved}{tail}", flush=True)
    finally:
        arm.close()
    print("INTERIM_GATE", "PASS" if ok else "FAIL")
    return 0 if ok else 1

if __name__ == "__main__":
    sys.exit(main())
