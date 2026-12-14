#!/usr/bin/env python3
"""Live probe behind docs/loop/GUI-CHECKLIST.md: drive the real `manuk` window with real X input.

Starts Xvfb, a local HTTP server and a throwaway profile, then prints one `PROBE` line per observed
behaviour. It reports; it does not pass or fail. The server's request log is the oracle for where a
key press actually navigated.

usage: [GUI_PROBE_ONLY=n2|n3] scripts/gui_probe.py [outdir]     (needs target/release/manuk, Xvfb, ffmpeg, libXtst)
"""
import ctypes
import http.server
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/manuk"
DISPLAY = ":97"
OUT = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp(prefix="gui-probe-"))
OUT.mkdir(parents=True, exist_ok=True)
HITS = []


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        HITS.append(self.path)
        ctype, extra = "text/html", {}
        if self.path == "/file.bin":
            body, ctype = b"x" * 4096, "application/octet-stream"
            extra = {"Content-Disposition": "attachment; filename=probe.bin"}
        else:
            if self.path == "/form":
                body = (b"<title>Page form</title><body style='margin:0'>"
                        b"<form action='/submit'><input name='q' style='display:block;width:400px;height:40px'></form>"
                        b"<a href='/blank' target='_blank' style='display:block;height:60px;background:#dec'>new tab link</a>")
                self.send_response(200)
                self.send_header("Content-Type", ctype)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return
            if self.path == "/slow":
                time.sleep(4)
            name = self.path.strip("/") or "root"
            body = (
                f"<title>Page {name}</title><body style='margin:0;font:20px sans-serif'>"
                f"<a href='/b' style='display:block;height:80px;background:#cde'>link to b</a>"
                f"<p>needle {name} needle</p><div style='height:3000px'></div>"
            ).encode()
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in extra.items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)


x11 = ctypes.CDLL("libX11.so.6")
xt = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XDefaultRootWindow.restype = ctypes.c_ulong
NAMES = {" ": "space", ".": "period", "/": "slash", ":": "colon", "-": "minus"}


class Browser:
    def __init__(self, state, url=None):
        env = dict(
            os.environ,
            DISPLAY=DISPLAY,
            # Software Vulkan (lavapipe): the probe must not depend on free GPU memory.
            VK_ICD_FILENAMES="/usr/share/vulkan/icd.d/lvp_icd.x86_64.json",
            MANUK_STATE=str(state),
            MANUK_DOWNLOAD_DIR=str(state / "downloads"),
            # No session bus: the profile is throwaway but the OS keyring is the real one, and a form
            # submit opens it (and blocks the UI forever on a locked keyring: checklist item N1).
            DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent",
            RUST_LOG="info,wgpu=error,winit=error,naga=error",
        )
        self.log = open(OUT / "manuk.log", "a")
        args = [str(BIN), "--allow-private-network", "browse"] + ([url] if url else [])
        self.p = subprocess.Popen(args, env=env, stdout=self.log, stderr=self.log)
        time.sleep(4)
        if self.p.poll() is not None:
            sys.exit(f"manuk exited at startup (rc={self.p.returncode}); see {OUT / 'manuk.log'}")
        self.d = ctypes.c_void_p(x11.XOpenDisplay(DISPLAY.encode()))
        self.focus()

    def focus(self):
        root = x11.XDefaultRootWindow(self.d)
        rr, pr, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
        kids = ctypes.POINTER(ctypes.c_ulong)()
        x11.XQueryTree(self.d, ctypes.c_ulong(root), *map(ctypes.byref, (rr, pr, kids, n)))
        for i in range(n.value):
            x11.XSetInputFocus(self.d, ctypes.c_ulong(kids[i]), 2, 0)
        x11.XFlush(self.d)

    def _code(self, name):
        return x11.XKeysymToKeycode(self.d, ctypes.c_ulong(x11.XStringToKeysym(name.encode())))

    def key(self, name, *mods, wait=0.3):
        for m in mods:
            xt.XTestFakeKeyEvent(self.d, self._code(m), 1, 0)
        xt.XTestFakeKeyEvent(self.d, self._code(name), 1, 0)
        xt.XTestFakeKeyEvent(self.d, self._code(name), 0, 0)
        for m in reversed(mods):
            xt.XTestFakeKeyEvent(self.d, self._code(m), 0, 0)
        x11.XFlush(self.d)
        time.sleep(wait)

    def type(self, text):
        for c in text:
            if c == ":":
                self.key("semicolon", "Shift_L", wait=0.05)
            else:
                self.key(NAMES.get(c, c), wait=0.05)

    def click(self, x, y, button=1, wait=0.8):
        xt.XTestFakeMotionEvent(self.d, 0, x, y, 0)
        x11.XFlush(self.d)
        time.sleep(0.2)
        xt.XTestFakeButtonEvent(self.d, button, 1, 0)
        xt.XTestFakeButtonEvent(self.d, button, 0, 0)
        x11.XFlush(self.d)
        time.sleep(wait)

    def shot(self, name):
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", "1024x768",
             "-i", DISPLAY, "-frames:v", "1", str(OUT / f"{name}.png")],
            check=False,
        )

    def go(self, url, wait=2.0):
        """Ctrl+L, erase whatever is there, type, Enter."""
        self.key("l", "Control_L")
        for _ in range(60):
            self.key("BackSpace", wait=0.01)
        self.type(url)
        self.key("Return", wait=wait)

    def close(self):
        self.p.kill()
        self.p.wait()


def probe(name, value):
    print(f"PROBE {name}: {value}", flush=True)


def new_hits(mark):
    return [h for h in HITS[mark:] if h != "/favicon.ico"]


def buttons_and_editing(state, u):
    """Mouse affordances, in-page text editing and a full tab strip. Tab i spans x=210i..210i+210."""
    tab_y, bar_y = 16, 54
    b = Browser(state, u("/m1"))
    b.go(u("/m2"))
    for label, act in [
        ("back-button", lambda: b.click(16, bar_y, wait=1.5)),
        ("forward-button", lambda: b.click(42, bar_y, wait=1.5)),
        ("reload-button", lambda: b.click(72, bar_y, wait=1.5)),
        ("f5", lambda: b.key("F5", wait=1.5)),
        ("ctrl-r", lambda: b.key("r", "Control_L", wait=1.5)),
    ]:
        m = len(HITS)
        act()
        probe(label + " (empty = served from bfcache or dead; see screenshot)", new_hits(m))
        b.shot(f"20-{label}")
    b.key("t", "Control_L")
    b.type(u("/t2"))
    b.key("Return", wait=2)
    b.click(60, tab_y, wait=1.5)
    b.shot("21-click-first-tab")
    b.key("Tab", "Control_L", wait=1.5)
    b.shot("22-ctrl-tab")
    b.key("1", "Control_L", wait=1.0)
    b.shot("23-ctrl-1")
    xt.XTestFakeMotionEvent(b.d, 0, 60, tab_y, 0)
    xt.XTestFakeButtonEvent(b.d, 1, 1, 0)
    for x in range(80, 330, 40):
        xt.XTestFakeMotionEvent(b.d, 0, x, tab_y, 0)
        x11.XFlush(b.d)
        time.sleep(0.05)
    xt.XTestFakeButtonEvent(b.d, 1, 0, 0)
    x11.XFlush(b.d)
    time.sleep(1)
    b.shot("24-after-tab-drag")
    b.click(210 + 194, tab_y, wait=1.5)
    b.shot("25-close-button")
    b.click(994, bar_y)
    b.shot("26-menu")
    b.click(900, 76 + 4 + 4 * 30 + 15)  # fifth item: Downloads
    b.shot("27-downloads-panel")
    b.key("Escape")
    b.click(500, 500)
    b.key("h", "Control_L", wait=1.0)
    b.shot("28-ctrl-h")

    b.go(u("/form"))
    b.click(100, 96)
    b.type("ac")
    b.key("Left")
    b.type("b")
    m = len(HITS)
    b.key("Return", wait=2)
    probe("form-left-arrow-then-type (a browser submits q=abc)", new_hits(m))
    b.go(u("/form"))
    m = len(HITS)
    b.click(100, 146, wait=2)
    probe("target-blank-link", new_hits(m))
    b.shot("29-target-blank")

    for i in range(12):
        b.key("t", "Control_L", wait=0.3)
        b.key("Escape", wait=0.1)
    b.shot("30-many-tabs")
    b.close()


def omnibox_replace(state, u):
    """N2: focusing the address field (Ctrl+L or a click) selects the URL, so typing replaces it."""
    b = Browser(state, u("/a"))
    m = len(HITS)
    b.key("l", "Control_L")
    b.type(u("/n2key"))
    b.key("Return", wait=2)
    probe("N2 ctrl-l-then-type-url (expect ['/n2key'])", new_hits(m))
    m = len(HITS)
    b.click(400, 54)
    b.type(u("/n2click"))
    b.key("Return", wait=2)
    probe("N2 click-field-then-type-url (expect ['/n2click'])", new_hits(m))
    b.close()


def per_tab_history(state, u):
    """N3: tab 1 visits /h1 then /h2; a new tab visits /h3. Back there must not fetch tab 1's
    pages, and Back after returning to tab 1 must load /h1."""
    b = Browser(state, u("/h1"))
    b.go(u("/h2"))
    b.key("t", "Control_L")
    b.type(u("/h3"))
    b.key("Return", wait=2)
    m = len(HITS)
    b.key("Left", "Alt_L", wait=2)
    probe("N3 back-in-second-tab (expect no tab-1 page: [] )", [h for h in new_hits(m) if h in ("/h1", "/h2")])
    b.key("Tab", "Control_L", wait=1.5)
    m = len(HITS)
    t0 = time.monotonic()
    b.key("Left", "Alt_L", wait=0)
    while "/h1" not in HITS[m:] and time.monotonic() - t0 < 3:
        time.sleep(0.002)
    ms = round((time.monotonic() - t0) * 1000)
    time.sleep(1)
    probe("N3 back-in-first-tab (expect ['/h1'])", new_hits(m))
    probe("N3 latency alt-left to request (ms, X round trip included)", ms)
    b.close()


def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"127.0.0.1:{srv.server_address[1]}"
    u = lambda p: f"http://{base}{p}"
    xvfb = subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", "1024x768x24"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    state = pathlib.Path(tempfile.mkdtemp(prefix="gui-probe-state-"))
    try:
        time.sleep(1)
        omnibox_replace(pathlib.Path(tempfile.mkdtemp(prefix="gui-probe-state-n2-")), u)
        if os.environ.get("GUI_PROBE_ONLY") == "n2":
            return
        per_tab_history(pathlib.Path(tempfile.mkdtemp(prefix="gui-probe-state-n3-")), u)
        if os.environ.get("GUI_PROBE_ONLY") == "n3":
            return
        buttons_and_editing(pathlib.Path(tempfile.mkdtemp(prefix="gui-probe-state2-")), u)

        m = len(HITS)
        b = Browser(state, u("/a"))
        probe("initial-load", new_hits(m))
        b.shot("01-loaded")

        m = len(HITS)
        b.key("l", "Control_L")
        b.type("zz")
        b.key("Return", wait=2)
        probe("ctrl-l-then-type (a browser replaces the URL)", new_hits(m))

        b.go(u("/a"))
        m = len(HITS)
        b.click(300, 120, wait=2)
        probe("link-click", new_hits(m))
        b.key("Left", "Alt_L", wait=1.5)
        b.shot("02-back")

        # Two tabs: tab 1 has visited a then c, tab 2 only d. Back in tab 2 has nowhere to go.
        b.go(u("/c"))
        b.key("t", "Control_L")
        b.type(u("/d"))
        b.key("Return", wait=2)
        m = len(HITS)
        b.key("Left", "Alt_L", wait=2)
        b.shot("03-back-in-second-tab")
        probe("back-in-fresh-second-tab (expect no fetch)", new_hits(m))

        m = len(HITS)
        b.key("t", "Control_L", "Shift_L")
        b.key("Escape")
        b.shot("04-ctrl-shift-t")
        probe("ctrl-shift-t-reopen (see 04: a blank tab means no)", new_hits(m))
        b.key("w", "Control_L", wait=1)

        b.go(u("/slow"), wait=1.0)
        b.shot("05-loading")
        m = len(HITS)
        b.key("Escape")
        time.sleep(4)
        b.shot("06-after-esc")
        probe("esc-while-loading (see 06: slow page shown means no stop)", new_hits(m))

        b.go("http://127.0.0.1:1/", wait=3)
        b.shot("07-connect-refused")

        b.go(u("/a"))
        b.key("f", "Control_L")
        b.type("needle")
        b.shot("08-find")
        b.key("Escape")

        b.key("equal", "Control_L", wait=1)
        b.shot("09-zoom")
        b.key("0", "Control_L", wait=1)

        b.click(500, 400, button=3)
        b.shot("10-right-click")
        m = len(HITS)
        b.click(300, 120, button=2, wait=2)
        b.shot("11-middle-click-link")
        probe("middle-click-link (expect a fetch of /b)", new_hits(m))

        m = len(HITS)
        b.key("space", wait=1)
        b.key("End", wait=1)
        b.shot("12-space-end")

        b.go(u("/file.bin"), wait=3)
        b.shot("13-download")
        d = state / "downloads"
        probe("download-files", sorted(p.name for p in d.iterdir()) if d.exists() else [])

        b.key("d", "Control_L")
        b.shot("14-bookmarked")

        b.go(u("/keep"), wait=2)
        b.key("t", "Control_L")
        b.type(u("/second"))
        b.key("Return", wait=2)
        b.close()  # SIGKILL: what survives a crash
        sess = state / "session.json"
        probe("tabs-saved-after-crash", sess.exists())
        probe("state-files-after-crash", sorted(p.name for p in state.iterdir()))

        b = Browser(state)
        b.shot("15-relaunch-after-crash")
        b.key("Escape")
        b.key("q", "Control_L", wait=2)
        b.close()

        b = Browser(state, u("/one"))
        b.key("t", "Control_L")
        b.type(u("/two"))
        b.key("Return", wait=2)
        b.key("q", "Control_L", wait=2)
        b.close()
        saved = json.loads(sess.read_text()) if sess.exists() else {}
        probe("session-after-clean-quit", [t.get("url", "")[len(u("")):] for t in saved.get("tabs", [])])
        b = Browser(state)
        b.shot("16-relaunch-after-quit")
        b.close()
    finally:
        xvfb.kill()
        srv.shutdown()
    probe("screenshots-and-log", OUT)


if __name__ == "__main__":
    main()
