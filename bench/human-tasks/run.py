#!/usr/bin/env python3
"""FL.H2 task-usability suite. One command runs both arms N times:
    python3 bench/human-tasks/run.py [--arms manuk,chrome] [--runs 3] [--tasks tasks.tsv] [--only h01,h02] [--jobs 3]
    python3 bench/human-tasks/run.py --fixtures        # harness self-check on bench/human-tasks/fixtures (local, no network)
    --mutate click                                      # red control: the pointer button is never pressed
Arms (same viewport 1024x692, same locator.js, same success rules):
  manuk  the real `manuk browse` window under Xvfb, driven by X events (XTEST pointer + keyboard). Targets are
         located by running locator.js in manuk's own engine (`render --gui-path`, MANUK_RENDER_EVAL), so a
         page manuk lays out differently is clicked where MANUK put the element, not where Chrome did.
         Address-bar state is read from the profile's session.json.
  chrome headless Chrome (pin) over CDP; locator.js runs in Chrome; input = CDP Input.dispatch* (browser-process
         input path); address-bar state from the target URL. Chrome is the CEILING arm.
Success rules (frozen in bench/human-tasks/README.md, written before the first run) are in KINDS below.
Output: one TSV row per (arm, task, run) -> --out; summary printed (task passes if >=2 of 3 runs pass)."""
import argparse, asyncio, ctypes, http.server, io, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time, urllib.request
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
BIN = pathlib.Path(os.environ.get("MANUK_BIN", ROOT / "target/release/manuk"))
CHROME = os.environ.get("CHROME_BIN", "/home/patrickd/.local/chrome-cft/bin/google-chrome")
W, H, TOP = 1024, 692, 76           # viewport; TOP = manuk's tab strip + toolbar (gui.rs CHROME_TOP)
LOCATOR = (HERE / "locator.js").read_text()
LOCATOR2 = (HERE / "locator_v2.js").read_text()   # v2 (README "H2 v2"); v1 keeps LOCATOR
RULES = "v1"                                       # set by --rules; v2 rules are pre-registered in README.md
SEARCH_TEXT, FORM_TEXT = "manuk browser", "manuk test"
PIN = os.environ.get("MANUK_CHROME_PIN") or (ROOT / "docs/sprint/CHROME_PIN").read_text().strip()

# ---------- frozen success rules (pixel thresholds are fractions of pixels whose max channel differs by >16) ----------
SCROLL_MIN = 0.05      # read_scroll: viewport changed by >=5% of pixels after 3 page-downs, and the first frame is not blank
MENU_MIN = 0.005       # menu: viewport changed by >=0.5% of pixels after the click (or the URL changed)
FORM_MIN = 0.01        # form: >=1% of the field's rect, inset 3px (hover/focus borders excluded), changed after typing
VIDEO_MIN = 0.02       # video: >=2% of the media rect differs between t+1s and t+11s, with >=8 quantised colours
FOLLOW_N = 3           # follow3: three clicks, each must change the URL, with Back between

def pdiff(a, b, box=None):
    if a.size != b.size: return 0.0
    if box: a, b = a.crop(box), b.crop(box)
    pa, pb = a.convert("RGB").tobytes(), b.convert("RGB").tobytes()
    n = len(pa) // 3
    if n == 0: return 0.0
    ch = sum(1 for i in range(0, len(pa), 3) if max(abs(pa[i] - pb[i]), abs(pa[i+1] - pb[i+1]), abs(pa[i+2] - pb[i+2])) > 16)
    return ch / n
def blank(im):
    px = list(im.convert("RGB").resize((160, 90)).getdata())
    from collections import Counter
    return Counter(px).most_common(1)[0][1] / len(px) >= 0.995
def colours(im, box):
    return len(set(im.crop(box).convert("RGB").quantize(64).getdata()))
def rect(b): return (max(0, b["l"]), max(0, b["t"]), min(W, b["l"] + b["w"]), min(H, b["t"] + b["h"]))

def touch():
    try: os.utime(ROOT / ".git/sprint-working")
    except OSError: pass

# ---------- arms: each exposes the same verbs ----------
class Arm:
    def goto(self, url): ...
    def click(self, x, y): ...
    def type(self, s): ...
    def key(self, name): ...
    def shot(self): ...          # PIL image of the 1024x692 viewport
    def url(self): ...           # address-bar state
    def back(self): ...
    def locate(self, url): ...   # -> dict from locator.js, or None
    def close(self): ...

class ManukArm(Arm):
    def __init__(self, disp, mutate=None):
        self.disp, self.mutate = disp, mutate
        self.x11 = ctypes.CDLL("libX11.so.6"); self.xt = ctypes.CDLL("libXtst.so.6")
        self.x11.XOpenDisplay.restype = ctypes.c_void_p; self.x11.XKeysymToKeycode.restype = ctypes.c_ubyte
        self.x11.XStringToKeysym.restype = ctypes.c_ulong; self.x11.XDefaultRootWindow.restype = ctypes.c_ulong
        self.xv = subprocess.Popen(["Xvfb", disp, "-screen", "0", "1024x768x24"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.2)
        self.state = pathlib.Path(tempfile.mkdtemp(prefix="ht-manuk-")); self.p = None; self.d = None
    def env(self):
        return dict(os.environ, DISPLAY=self.disp, VK_ICD_FILENAMES="/usr/share/vulkan/icd.d/lvp_icd.x86_64.json",
                    MANUK_STATE=str(self.state), MANUK_DOWNLOAD_DIR=str(self.state / "dl"),
                    DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent", RUST_LOG="warn,wgpu=error,winit=error,naga=error")
    def locate(self, url):
        try:
            o = subprocess.run([str(BIN), "--allow-private-network", "render", url, "--gui-path", "--width", str(W), "--height", str(H), "-o", os.devnull],
                               capture_output=True, text=True, timeout=120, env=dict(self.env(), MANUK_RENDER_EVAL="console.warn('HTLOC'+" + LOCATOR + ")")).stderr
        except subprocess.TimeoutExpired: return None
        for ln in o.splitlines():
            if "HTLOC" in ln:
                try: return json.loads(ln.split("HTLOC", 1)[1])
                except ValueError: return None
        return None
    def locate2(self, url):
        """v2: -> (locator dict or None, class in ok|LOCATE_TIMEOUT|LOCATE_ERROR). Separate from v1 locate()."""
        try:
            o = subprocess.run([str(BIN), "--allow-private-network", "render", url, "--gui-path", "--width", str(W), "--height", str(H), "-o", os.devnull],
                               capture_output=True, text=True, timeout=120, env=dict(self.env(), MANUK_RENDER_EVAL="console.warn('HTLOC'+" + LOCATOR2 + ")")).stderr
        except subprocess.TimeoutExpired: return None, "LOCATE_TIMEOUT"
        for ln in o.splitlines():
            if "HTLOC" in ln:
                try: return json.loads(ln.split("HTLOC", 1)[1]), "ok"
                except ValueError: break
        return None, "LOCATE_ERROR"
    def page_down_measured(self, docH):
        """v2 scroll step: one PageDown; S = min(0.9*H, docH-H) (gui.rs PageDown = 0.9 x viewport height, clamped)."""
        self.pagedown()
        return min(0.9 * H, max(0.0, float(docH) - H))
    def text(self): return ""   # the window exposes no DOM text to an outside observer
    def goto(self, url):
        self.close_win(); (self.state / "history.json").unlink(missing_ok=True)
        self.p = subprocess.Popen([str(BIN), "--allow-private-network", "browse", url], env=self.env(), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.d = ctypes.c_void_p(self.x11.XOpenDisplay(self.disp.encode()))
        time.sleep(4)
        if self.p.poll() is not None: raise RuntimeError("manuk exited at startup")
        self._focus()
        # wait for the page to settle: two identical grabs 1.5 s apart (min 3 s, max 45 s)
        t0, prev = time.time(), None
        while time.time() - t0 < 45:
            cur = self.shot(); 
            if prev is not None and time.time() - t0 > 3 and pdiff(prev, cur) < 0.001: break
            prev = cur; time.sleep(1.5)
        for _ in range(10):   # the visit log + window title lag the first paint; wait so the pre-click oracle state is final
            if "|" in self.url() and not self.url().startswith("|") and not self.url().endswith("|"): break
            time.sleep(1)
    def _focus(self):
        root = self.x11.XDefaultRootWindow(self.d)
        rr, pr, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint(); kids = ctypes.POINTER(ctypes.c_ulong)()
        self.x11.XQueryTree(self.d, ctypes.c_ulong(root), *map(ctypes.byref, (rr, pr, kids, n)))
        for i in range(n.value): self.x11.XSetInputFocus(self.d, ctypes.c_ulong(kids[i]), 2, 0)
        self.x11.XFlush(self.d)
    def _kc(self, name): return self.x11.XKeysymToKeycode(self.d, ctypes.c_ulong(self.x11.XStringToKeysym(name.encode())))
    def key(self, name, *mods, wait=0.3):
        for m in mods: self.xt.XTestFakeKeyEvent(self.d, self._kc(m), 1, 0)
        self.xt.XTestFakeKeyEvent(self.d, self._kc(name), 1, 0); self.xt.XTestFakeKeyEvent(self.d, self._kc(name), 0, 0)
        for m in reversed(mods): self.xt.XTestFakeKeyEvent(self.d, self._kc(m), 0, 0)
        self.x11.XFlush(self.d); time.sleep(wait)
    def type(self, s):
        for c in s: self.key({" ": "space"}.get(c, c), wait=0.06)
    def click(self, x, y):
        self.xt.XTestFakeMotionEvent(self.d, 0, x, y + TOP, 0); self.x11.XFlush(self.d); time.sleep(0.25)
        if self.mutate != "click":
            self.xt.XTestFakeButtonEvent(self.d, 1, 1, 0); self.xt.XTestFakeButtonEvent(self.d, 1, 0, 0)
        self.x11.XFlush(self.d); time.sleep(1.5)
    def pagedown(self): self.key("Next", wait=0.6)
    def back(self): self.key("Left", "Alt_L", wait=2.5)
    def shot(self):
        r = subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", "1024x768", "-i", self.disp, "-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"],
                           capture_output=True, env=dict(os.environ, DISPLAY=self.disp))
        return Image.open(io.BytesIO(r.stdout)).convert("RGB").crop((0, TOP, W, TOP + H))
    back_tracked = False   # neither history.json nor the window title is a faithful "current URL" after Back
    def title(self):
        try:
            o = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True, env=dict(os.environ, DISPLAY=self.disp), timeout=10).stdout
        except Exception: return ""
        for ln in o.splitlines():
            if "manuk" in ln and '"' in ln and "1024x768" in ln: return ln.split('"')[1]
        return ""
    def url(self):
        # The window cannot expose its address bar to an outside observer. Two proxies, joined: the profile's
        # visit log (written for omnibox/form navigations, not for link clicks) and the window title, which the
        # shell sets from the document title on every committed navigation. A navigation to a page with the
        # same title and the same visit log is INVISIBLE to this oracle and scores as a fail (bias against manuk).
        try:
            es = json.loads((self.state / "history.json").read_text()).get("entries", [])
            h = max(es, key=lambda e: e.get("last_visit", 0))["url"] if es else ""
        except Exception: h = ""
        return h + "|" + self.title()
    def close_win(self):
        if self.p and self.p.poll() is None: self.p.kill(); self.p.wait()
        self.p = None
    def close(self):
        self.close_win(); self.xv.kill(); shutil.rmtree(self.state, ignore_errors=True)

class ChromeArm(Arm):
    def __init__(self, port, mutate=None):
        import websockets  # noqa
        self.port, self.mutate = port, mutate
        self.dir = tempfile.mkdtemp(prefix="ht-chrome-")
        self.p = subprocess.Popen([CHROME, "--headless=new", "--disable-gpu", "--no-sandbox", f"--remote-debugging-port={port}", f"--user-data-dir={self.dir}",
                                   f"--window-size={W},{H + 100}", "--hide-scrollbars", "--mute-audio", "--autoplay-policy=no-user-gesture-required", "about:blank"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.loop = asyncio.new_event_loop(); self.ws = None; self.mid = 0
        for _ in range(60):
            try: urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=1); break
            except Exception: time.sleep(0.5)
        self.run(self._connect())
    def run(self, c): return self.loop.run_until_complete(c)
    async def _connect(self):
        import websockets
        tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{self.port}/json").read())
        pg = [t for t in tabs if t["type"] == "page"][0]
        self.ws = await websockets.connect(pg["webSocketDebuggerUrl"], max_size=64 * 2**20)
        await self.cmd("Page.enable")
        await self.cmd("Emulation.setDeviceMetricsOverride", width=W, height=H, deviceScaleFactor=1, mobile=False)
    async def cmd(self, method, **params):
        self.mid += 1; mid = self.mid
        await self.ws.send(json.dumps({"id": mid, "method": method, "params": params}))
        while True:
            m = json.loads(await asyncio.wait_for(self.ws.recv(), 60))
            if m.get("id") == mid: return m.get("result", {})
    def c(self, method, **p): return self.run(self.cmd(method, **p))
    def goto(self, url):
        self.c("Page.navigate", url=url); time.sleep(3)
        t0, prev = time.time(), None
        while time.time() - t0 < 45:
            cur = self.shot()
            if prev is not None and pdiff(prev, cur) < 0.001: break
            prev = cur; time.sleep(1.5)
    def locate(self, url):
        self.goto(url)
        r = self.c("Runtime.evaluate", expression=LOCATOR, returnByValue=True).get("result", {}).get("value")
        return json.loads(r) if r else None
    def locate2(self, url):
        """v2: -> (locator dict or None, class in ok|LOCATE_TIMEOUT|LOCATE_ERROR)."""
        self.goto(url)
        try: r = self.c("Runtime.evaluate", expression=LOCATOR2, returnByValue=True).get("result", {}).get("value")
        except asyncio.TimeoutError: return None, "LOCATE_TIMEOUT"
        if not r: return None, "LOCATE_ERROR"
        try: return json.loads(r), "ok"
        except ValueError: return None, "LOCATE_ERROR"
    def scroll_y(self):
        return float(self.c("Runtime.evaluate", expression="window.scrollY", returnByValue=True).get("result", {}).get("value") or 0)
    def page_down_measured(self, docH):
        y0 = self.scroll_y(); self.pagedown(); return self.scroll_y() - y0
    def text(self):
        try:
            return self.c("Runtime.evaluate", expression="(document.title||'')+' '+(document.body?document.body.innerText.slice(0,20000):'')", returnByValue=True).get("result", {}).get("value") or ""
        except Exception: return ""
    def click(self, x, y):
        self.c("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y); time.sleep(0.2)
        if self.mutate != "click":
            self.c("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=1)
            self.c("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=1)
        time.sleep(1.5)
    def type(self, s):
        for ch in s:
            self.c("Input.dispatchKeyEvent", type="keyDown", text=ch, key=ch); self.c("Input.dispatchKeyEvent", type="keyUp", key=ch); time.sleep(0.04)
    def key(self, name, *mods, wait=0.3):
        if name == "Return": self.c("Input.dispatchKeyEvent", type="keyDown", key="Enter", code="Enter", windowsVirtualKeyCode=13, text="\r"); self.c("Input.dispatchKeyEvent", type="keyUp", key="Enter", code="Enter", windowsVirtualKeyCode=13)
        time.sleep(wait)
    def pagedown(self):
        self.c("Input.dispatchKeyEvent", type="rawKeyDown", key="PageDown", code="PageDown", windowsVirtualKeyCode=34)
        self.c("Input.dispatchKeyEvent", type="keyUp", key="PageDown", code="PageDown", windowsVirtualKeyCode=34); time.sleep(0.6)
    def back(self):
        h = self.c("Page.getNavigationHistory"); i = h["currentIndex"]
        if i > 0: self.c("Page.navigateToHistoryEntry", entryId=h["entries"][i - 1]["id"])
        time.sleep(2.5)
    def shot(self):
        d = self.c("Page.captureScreenshot", format="png")["data"]
        import base64
        return Image.open(io.BytesIO(base64.b64decode(d))).convert("RGB").crop((0, 0, W, H))
    def url(self):
        h = self.c("Page.getNavigationHistory"); return h["entries"][h["currentIndex"]]["url"]
    def close(self):
        try: self.run(self.ws.close())
        except Exception: pass
        self.p.kill(); self.p.wait(); shutil.rmtree(self.dir, ignore_errors=True)

# ---------- task kinds: (arm, located, url) -> (ok, detail) ----------
def need(loc, k):
    return loc.get(k) if loc else None
def t_read_scroll(a, loc, url):
    s0 = a.shot()
    if blank(s0): return False, "first frame blank"
    for _ in range(3): a.pagedown()
    d = pdiff(s0, a.shot()); return d >= SCROLL_MIN, f"scroll_diff={d:.3f}"
def t_menu(a, loc, url):
    b = need(loc, "menu")
    if not b: return False, "no menu control located"
    s0, u0 = a.shot(), a.url(); a.click(b["x"], b["y"]); time.sleep(1.0)
    d = pdiff(s0, a.shot()); u1 = a.url()
    return (d >= MENU_MIN or u1 != u0), f"menu_diff={d:.3f} url_changed={u1 != u0}"
def t_search(a, loc, url):
    b = need(loc, "search")
    if not b: return False, "no search field located"
    u0 = a.url(); a.click(b["x"], b["y"]); a.type(SEARCH_TEXT); a.key("Return", wait=0.5)
    for _ in range(20):
        time.sleep(1.0); u = a.url()
        if u != u0 and "manuk" in u.lower(): return True, f"url={u[:90]}"
    return False, f"url_after={a.url()[:90]}"
def t_form(a, loc, url):
    b = need(loc, "form")
    if not b: return False, "no form field located"
    s0 = a.shot(); a.click(b["x"], b["y"]); a.type(FORM_TEXT); time.sleep(0.6)
    l, t, r, bt = rect(b); d = pdiff(s0, a.shot(), (l + 3, t + 3, max(l + 4, r - 3), max(t + 4, bt - 3))); return d >= FORM_MIN, f"field_diff={d:.3f}"
def t_follow3(a, loc, url):
    links = (loc or {}).get("links") or []
    if len(links) < FOLLOW_N: return False, f"only {len(links)} links located"
    for i, b in enumerate(links[:FOLLOW_N]):
        u0 = a.url(); a.click(b["x"], b["y"])
        for _ in range(15):
            if a.url() != u0: break
            time.sleep(1.0)
        else: return False, f"link {i + 1} did not navigate"
        a.back()
        if getattr(a, "back_tracked", True) and a.url() != u0:
            for _ in range(8):
                time.sleep(1.0)
                if a.url() == u0: break
    return True, "3 navigations"
def t_video(a, loc, url):
    b = need(loc, "video")
    if not b: return False, "no video/play control located"
    r = rect(b); a.click(b["x"], b["y"]); time.sleep(1.0); s1 = a.shot(); time.sleep(10.0); s2 = a.shot()
    d = pdiff(s1, s2, r); c = colours(s2, r)
    return (d >= VIDEO_MIN and c >= 8), f"media_diff={d:.3f} colours={c}"
KINDS = dict(read_scroll=t_read_scroll, menu=t_menu, search=t_search, form=t_form, follow3=t_follow3, video=t_video)

def one(arm, task, run, locs):
    key = (arm.__class__.__name__, task["id"])
    t0 = time.time()
    try:
        if key not in locs:
            locs[key] = arm.locate(task["url"]) if task["kind"] != "read_scroll" else {}
        arm.goto(task["url"]); touch()
        ok, det = KINDS[task["kind"]](arm, locs[key], task["url"])
    except Exception as e:
        ok, det = False, f"error:{type(e).__name__}:{str(e)[:80]}"
    finally:
        if isinstance(arm, ManukArm): arm.close_win()
    return ok, det, time.time() - t0

# ---------- H2 v2 (README "H2 v2"; pre-registered). v1 functions above are unchanged. ----------
BOT_RE = re.compile(r"captcha|are you a robot|verify you are human|unusual traffic|access denied|just a moment|attention required|request blocked", re.I)
GEO_RE = re.compile(r"not available in your (country|region|area)|unavailable in your (country|region|location)|region is not supported", re.I)
CONSENT_MIN = 0.05     # consent dismissed = the consent rectangle changed by >= 5% of its pixels after the click
def fail(cls, msg): return False, f"class={cls};{msg}"
def v2_target(a, loc, lcls, key, docH):
    """-> (box in viewport coords, S) or (None, failure detail). A below-fold box is scrolled by one PageDown (V2-3)."""
    if loc is None: return None, f"class={lcls};no locator result"
    b = loc.get(key)
    if not b: return None, f"class=EMPTY_LOCATE;no {key} candidate in first viewport or scroll band"
    if not b.get("below"): return dict(b), 0.0
    S = a.page_down_measured(docH)
    yy = b["y"] - S
    if not (0 <= yy < H): return None, f"class=ACTION_FAIL;{key} below fold, off-screen after scroll S={S:.0f}"
    nb = dict(b); nb["y"] = int(round(yy)); nb["t"] = int(round(b["t"] - S)); return nb, S
def consent_step(a, loc):
    c = (loc or {}).get("consent")
    if not c: return "none"
    im0 = a.shot(); a.click(c["x"], c["y"]); im1 = a.shot()
    return "dismissed" if pdiff(im0, im1, rect(c)) >= CONSENT_MIN else "still_present"
def v2_read_scroll(a, loc, lcls, url, docH):
    s0 = a.shot()
    if blank(s0): return fail("ACTION_FAIL", "first frame blank")
    for _ in range(3): a.pagedown()
    d = pdiff(s0, a.shot())
    return (True, f"scroll_diff={d:.3f}") if d >= SCROLL_MIN else fail("ACTION_FAIL", f"scroll_diff={d:.3f}")
def v2_menu(a, loc, lcls, url, docH):
    b, S = v2_target(a, loc, lcls, "menu", docH)
    if b is None: return False, S
    s0, u0 = a.shot(), a.url(); a.click(b["x"], b["y"]); time.sleep(1.0)
    d = pdiff(s0, a.shot()); u1 = a.url()
    det = f"menu_diff={d:.3f} url_changed={u1 != u0} S={S:.0f}"
    return (True, det) if (d >= MENU_MIN or u1 != u0) else fail("ACTION_FAIL", det)
def v2_search(a, loc, lcls, url, docH):
    b, S = v2_target(a, loc, lcls, "search", docH)
    if b is None: return False, S
    u0 = a.url(); a.click(b["x"], b["y"]); a.type(SEARCH_TEXT); a.key("Return", wait=0.5)
    for _ in range(20):
        time.sleep(1.0); u = a.url()
        if u != u0 and "manuk" in u.lower(): return True, f"S={S:.0f} url={u[:90]}"
    return fail("ACTION_TIMEOUT", f"url_after={a.url()[:90]}")
def v2_form(a, loc, lcls, url, docH):
    b, S = v2_target(a, loc, lcls, "form", docH)
    if b is None: return False, S
    s0 = a.shot(); a.click(b["x"], b["y"]); a.type(FORM_TEXT); time.sleep(0.6)
    l, t, r, bt = rect(b); d = pdiff(s0, a.shot(), (l + 3, t + 3, max(l + 4, r - 3), max(t + 4, bt - 3)))
    det = f"field_diff={d:.3f} S={S:.0f}"
    return (True, det) if d >= FORM_MIN else fail("ACTION_FAIL", det)
def v2_video(a, loc, lcls, url, docH):
    b, S = v2_target(a, loc, lcls, "video", docH)
    if b is None: return False, S
    r = rect(b); a.click(b["x"], b["y"]); time.sleep(1.0); s1 = a.shot(); time.sleep(10.0); s2 = a.shot()
    d = pdiff(s1, s2, r); c = colours(s2, r)
    det = f"media_diff={d:.3f} colours={c} S={S:.0f}"
    return (True, det) if (d >= VIDEO_MIN and c >= 8) else fail("ACTION_FAIL", det)
def v2_follow3(a, loc, lcls, url, docH):
    if loc is None: return fail(lcls, "no locator result")
    links = loc.get("links") or []
    if len(links) < FOLLOW_N: return fail("EMPTY_LOCATE", f"only {len(links)} links located (first viewport + band)")
    for i, b in enumerate(links[:FOLLOW_N]):
        if b.get("below"):
            a.goto(url); touch()       # fresh load: scroll 0, then one PageDown inside _v2_link
        bb, S = _v2_link(a, b, docH)
        if bb is None: return False, S
        u0 = a.url(); a.click(bb["x"], bb["y"])
        for _ in range(15):
            if a.url() != u0: break
            time.sleep(1.0)
        else: return fail("ACTION_TIMEOUT", f"link {i + 1} did not navigate")
        a.back()
        if getattr(a, "back_tracked", True) and a.url() != u0:
            for _ in range(8):
                time.sleep(1.0)
                if a.url() == u0: break
    return True, "3 navigations"
def _v2_link(a, b, docH):
    if not b.get("below"): return dict(b), 0.0
    S = a.page_down_measured(docH)
    yy = b["y"] - S
    if not (0 <= yy < H): return None, f"class=ACTION_FAIL;link below fold, off-screen after scroll S={S:.0f}"
    nb = dict(b); nb["y"] = int(round(yy)); nb["t"] = int(round(b["t"] - S)); return nb, S
V2KINDS = dict(read_scroll=v2_read_scroll, menu=v2_menu, search=v2_search, form=v2_form, follow3=v2_follow3, video=v2_video)

def label2(arm, det, consent):
    """V2-4 labels for FAILED Chrome runs; precedence bot > geo > consent > no element > unlabelled."""
    txt = arm.text()
    if BOT_RE.search(txt): return "bot wall"
    if GEO_RE.search(txt): return "geo"
    if consent == "still_present": return "consent"
    if "class=EMPTY_LOCATE" in det: return "no element"
    return "unlabelled"

def one2(arm, task, run, locs):
    """v2 run: locate (cached per arm/task) -> goto -> consent dismissal -> kind (V2-1..V2-4)."""
    key = (arm.__class__.__name__, task["id"]); t0 = time.time(); consent = "none"
    try:
        if key not in locs: locs[key] = arm.locate2(task["url"])
        loc, lcls = locs[key]
        arm.goto(task["url"]); touch()
        consent = consent_step(arm, loc)
        docH = (loc or {}).get("docH", 0)
        ok, det = V2KINDS[task["kind"]](arm, loc, lcls, task["url"], docH)
    except Exception as e:
        ok, det = False, f"class=ARM_ERROR;error:{type(e).__name__}:{str(e)[:80]}"
    finally:
        if isinstance(arm, ManukArm): arm.close_win()
    det = f"{det};consent={consent}"
    if not ok and isinstance(arm, ChromeArm):
        try: det += f";label={label2(arm, det, consent)}"
        except Exception as e: det += f";label=unlabelled;label_error={type(e).__name__}"
    return ok, det, time.time() - t0

def read_tasks(path):
    rows = [l.rstrip("\n").split("\t") for l in open(path)]
    h = rows[0]; return [dict(zip(h, r)) for r in rows[1:]]

def worker(arm_name, tasks, runs, jobs_idx, mutate, out_rows, lock, base_disp, base_port):
    arm = ManukArm(f":{base_disp + jobs_idx}", mutate) if arm_name == "manuk" else ChromeArm(base_port + jobs_idx, mutate)
    locs = {}
    try:
        for t in tasks:
            for r in range(1, runs + 1):
                ok, det, secs = (one2 if RULES == "v2" else one)(arm, t, r, locs)
                row = (arm_name, t["id"], t["kind"], r, int(ok), f"{secs:.0f}", det.replace("\t", " "), PIN)
                with lock: out_rows.append(row); print("\t".join(map(str, row)), flush=True)
                touch()
    finally:
        arm.close()

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--arms", default="manuk,chrome"); ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--tasks", default=str(HERE / "tasks.tsv")); ap.add_argument("--only", default="")
    ap.add_argument("--jobs", type=int, default=2); ap.add_argument("--mutate", default=None)
    ap.add_argument("--fixtures", action="store_true"); ap.add_argument("--out", default=None)
    ap.add_argument("--nav-fixtures", action="store_true", help="FL.H2.d: script navigations/submits asked for by page events")
    ap.add_argument("--report", default=None, help="print the H2 row from an existing results TSV and exit")
    ap.add_argument("--rules", default="v1", choices=["v1", "v2"], help="v1 = frozen first run; v2 = pre-registered in README.md (H2 v2)")
    a = ap.parse_args()
    global RULES; RULES = a.rules
    if a.report: report(a.report); return breakdown(a.report)
    srv = None
    if a.fixtures or a.nav_fixtures:
        h = lambda *x, **k: http.server.SimpleHTTPRequestHandler(*x, directory=str(HERE / "fixtures"), **k)
        class Q(http.server.SimpleHTTPRequestHandler):
            def log_message(self, *x): pass
            def __init__(s, *x, **k): super().__init__(*x, directory=str(HERE / "fixtures"), **k)
        srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Q); threading.Thread(target=srv.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{srv.server_address[1]}/index.html"
        tasks = [dict(id=f"fx-{k}", kind=k, url=base) for k in KINDS]
        if RULES == "v2":   # consent banner + targets only below the first viewport (README V2-2, V2-3)
            cb = f"http://127.0.0.1:{srv.server_address[1]}/consent.html"
            tasks += [dict(id="fx-v2-follow3", kind="follow3", url=cb), dict(id="fx-v2-form", kind="form", url=cb)]
        a.out = a.out or f"/tmp/ht-fixtures-{RULES}.tsv"
        if a.nav_fixtures:
            root = f"http://127.0.0.1:{srv.server_address[1]}/"
            tasks = [dict(id=f"fx-nav-{n}", kind=k, url=root + f"nav_{n}.html") for n, k in
                     (("click", "follow3"), ("keydown", "search"), ("timer", "follow3"), ("fetch", "search"))]
    else:
        tasks = read_tasks(a.tasks); a.out = a.out or str(HERE / ("results.tsv" if RULES == "v1" else "results-v2.tsv"))
    if a.only: tasks = [t for t in tasks if t["id"] in a.only.split(",")]
    rows, lock, ths = [], threading.Lock(), []
    for arm_name in a.arms.split(","):
        n = max(1, min(a.jobs, len(tasks)))
        for j in range(n):
            th = threading.Thread(target=worker, args=(arm_name, tasks[j::n], a.runs, j, a.mutate, rows, lock, 110 if arm_name == "manuk" else 0, 9400 + (0 if arm_name == "manuk" else 50)))
            th.start(); ths.append(th)
        for th in ths: th.join()
    with open(a.out, "w") as f:
        f.write("arm\ttask\tkind\trun\tpass\tsecs\tdetail\tchrome_ver\n")
        for r in sorted(rows, key=lambda r: (r[0], r[1], r[3])): f.write("\t".join(map(str, r)) + "\n")
    summarize(rows, tasks)
    if srv: srv.shutdown()

def summarize(rows, tasks):
    by = {}
    for r in rows: by.setdefault((r[0], r[1]), []).append(r[4])
    for arm in sorted({r[0] for r in rows}):
        ps = {t["id"]: sum(by.get((arm, t["id"]), [])) >= 2 for t in tasks if (arm, t["id"]) in by}
        runs = max((len(v) for (ar, _), v in by.items() if ar == arm), default=0)
        per_run = [sum(v[i] for (ar, _), v in by.items() if ar == arm and len(v) > i) for i in range(runs)]
        print(f"SUMMARY {arm}: tasks passing (>=2 of {runs} runs) {sum(ps.values())}/{len(ps)}; per-run passes {per_run}")
def report(path):
    rows = [l.rstrip("\n").split("\t") for l in open(path)][1:]
    arms = sorted({r[0] for r in rows}); tasks = sorted({r[1] for r in rows}); out = {}
    for arm in arms:
        rs = sorted({int(r[3]) for r in rows if r[0] == arm})
        per_run = [100.0 * sum(int(r[4]) for r in rows if r[0] == arm and int(r[3]) == k) / max(1, len({r[1] for r in rows if r[0] == arm and int(r[3]) == k})) for k in rs]
        tp = {t: sum(int(r[4]) for r in rows if r[0] == arm and r[1] == t) >= 2 for t in tasks}
        out[arm] = (per_run, tp)
        print(f"H2 {arm}: per-run pass% {', '.join(f'{x:.1f}' for x in per_run)} (band {min(per_run):.1f}-{max(per_run):.1f}); tasks passing (>=2 of runs) {sum(tp.values())}/{len(tp)}")
    if "manuk" in out and "chrome" in out:
        ch = [t for t, v in out["chrome"][1].items() if v]
        mk = sum(out["manuk"][1][t] for t in ch)
        print(f"H2 manuk on Chrome-passing tasks: {mk}/{len(ch)} = {100.0 * mk / max(1, len(ch)):.1f}%  chrome_ver={rows[0][7]}")
        kinds = sorted({r[2] for r in rows})
        for k in kinds:
            tk = {r[1] for r in rows if r[2] == k}
            print(f"  {k:12s} manuk {sum(out['manuk'][1][t] for t in tk)}/{len(tk)}  chrome {sum(out['chrome'][1][t] for t in tk)}/{len(tk)}")
def breakdown(path):
    """V2-5: failure classes per arm, consent states, Chrome failure labels, and the Chrome ceiling (mean per-run pass %)."""
    from collections import Counter
    rows = [l.rstrip("\n").split("\t") for l in open(path)][1:]
    for arm in sorted({r[0] for r in rows}):
        rs = [r for r in rows if r[0] == arm]
        fails = [r[6] for r in rs if r[4] == "0"]
        cls = Counter(m.group(1) for d in fails for m in [re.search(r"class=([A-Z_]+)", d)] if m)
        lab = Counter(m.group(1) for d in fails for m in [re.search(r"label=([a-z ]+)", d)] if m)
        cons = Counter(m.group(1) for r in rs for m in [re.search(r"consent=([a-z_]+)", r[6])] if m)
        print(f"V2 {arm}: failed runs {len(fails)}/{len(rs)}; classes {dict(cls.most_common())}")
        if lab: print(f"   labels {dict(lab.most_common())}")
        print(f"   consent states {dict(cons.most_common())}")
    chrome = [r for r in rows if r[0] == "chrome"]
    if chrome:
        ks = sorted({int(r[3]) for r in chrome})
        per = [100.0 * sum(int(r[4]) for r in chrome if int(r[3]) == k) / max(1, len({r[1] for r in chrome if int(r[3]) == k})) for k in ks]
        print(f"CHROME CEILING: mean per-run pass {sum(per)/len(per):.1f}% (runs {', '.join(f'{x:.1f}' for x in per)}) vs v1 46%")

if __name__ == "__main__": main()
