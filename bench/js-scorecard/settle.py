#!/usr/bin/env python3 -I
"""W7.T1.b JS-SCORECARD settle-time harness: SpiderMonkey (manuk-mcp navigate) vs V8 (pinned Chrome-for-Testing, CDP pipe)
on the 200-site trend corpus (docs/bench/corpus-crux-trend.txt), live web, N runs.
usage: settle.py [--runs 3] [--limit N] [--timeout 25] [--urls FILE] [--break-arm manuk|chrome] -> TSV rows on stdout.
settle_ms definitions (DIFFER by arm, both stated in JS-SCORECARD.md; this is a browser-level row, not engine-only):
  manuk : wall of the `navigate` tool call (it returns after manuk's own settle oracle: 0 fetch, timers<=2s, layout clean).
  chrome: ms from Page.navigate to the first instant after loadEventFired with 0 requests in flight for 500 ms (the 500 ms is subtracted).
--break-arm X forces arm X to fail every URL (deliberately broken input: the arm-completeness assert must go red)."""
import sys, os, json, time, subprocess, argparse, select, re
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.join(HERE, "..", "..")
sys.path.insert(0, os.path.join(ROOT, "python")); from manuk_client import Manuk
ap = argparse.ArgumentParser()
ap.add_argument("--runs", type=int, default=3); ap.add_argument("--limit", type=int, default=0)
ap.add_argument("--timeout", type=float, default=25); ap.add_argument("--urls", default=os.path.join(ROOT, "docs/bench/corpus-crux-trend.txt"))
ap.add_argument("--break-arm", default=""); ap.add_argument("--min-ok", type=float, default=0.3)
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN", "")
if not pin: sys.exit("MANUK_CHROME_PIN must be set")
urls = []
for l in open(a.urls):
    if l.startswith("#") or not l.strip(): continue
    urls.append(l.split()[-1])
if a.limit: urls = urls[:a.limit]
CHROME = os.path.expanduser("~/.local/chrome-cft/bin/chromium")
MCP = os.path.join(ROOT, "target/release/manuk-mcp")

def manuk_one(url):
    if a.break_arm == "manuk": return None
    import threading
    try:
        m = Manuk([MCP]); res = []
        def go():
            try:
                t0 = time.time(); m.call("navigate", url=url); res.append((time.time() - t0) * 1000)
            except Exception: pass
        th = threading.Thread(target=go, daemon=True); th.start(); th.join(a.timeout)
        m.p.kill(); m.p.wait()
        return res[0] if res else None   # None = no settle within --timeout (or error)
    except Exception: return None

class Chrome:
    def __init__(s):
        r1, w1 = os.pipe(); r2, w2 = os.pipe()  # w1: us->chrome (fd3), r2: chrome->us (fd4)
        def pre():
            os.dup2(r1, 3); os.dup2(w2, 4); os.set_inheritable(3, True); os.set_inheritable(4, True)
        s.p = subprocess.Popen([CHROME, "--headless=new", "--no-sandbox", "--disable-gpu", "--remote-debugging-pipe",
            "--user-data-dir=/tmp/manuk-settle-prof", "--no-first-run", "--mute-audio", "about:blank"],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, preexec_fn=pre, close_fds=False)
        os.close(r1); os.close(w2); s.w = os.fdopen(w1, "wb", 0); s.r = r2; s.buf = b""; s.id = 0
    def send(s, method, params=None, sid=None):
        s.id += 1; m = {"id": s.id, "method": method, "params": params or {}}
        if sid: m["sessionId"] = sid
        s.w.write(json.dumps(m).encode() + b"\0"); return s.id
    def recv(s, timeout):
        end = time.time() + timeout
        while True:
            i = s.buf.find(b"\0")
            if i >= 0:
                m = json.loads(s.buf[:i]); s.buf = s.buf[i + 1:]; return m
            left = end - time.time()
            if left <= 0: return None
            if select.select([s.r], [], [], min(left, 0.05))[0]:
                d = os.read(s.r, 1 << 20)
                if not d: raise RuntimeError("chrome closed")
                s.buf += d
    def call(s, method, params=None, sid=None, timeout=10):
        i = s.send(method, params, sid); end = time.time() + timeout
        while time.time() < end:
            m = s.recv(0.2)
            if m and m.get("id") == i:
                if "error" in m: raise RuntimeError(m["error"])
                return m.get("result", {})
        raise RuntimeError("cdp timeout " + method)
    def settle(s, url):
        if a.break_arm == "chrome": return None
        ctx = s.call("Target.createBrowserContext")["browserContextId"]
        try:
            tid = s.call("Target.createTarget", {"url": "about:blank", "browserContextId": ctx})["targetId"]
            sid = s.call("Target.attachToTarget", {"targetId": tid, "flatten": True})["sessionId"]
            s.call("Page.enable", sid=sid); s.call("Network.enable", sid=sid)
            t0 = time.time(); s.send("Page.navigate", {"url": url}, sid)
            inflight = set(); loaded = False; quiet_since = None; deadline = t0 + a.timeout; navfail = False
            while time.time() < deadline:
                m = s.recv(0.05)
                if m:
                    me = m.get("method"); p = m.get("params", {})
                    if me == "Network.requestWillBeSent": inflight.add(p["requestId"]); quiet_since = None
                    elif me in ("Network.loadingFinished", "Network.loadingFailed"): inflight.discard(p["requestId"])
                    elif me == "Page.loadEventFired": loaded = True
                    elif m.get("id") and "error" in m: navfail = True
                    if m.get("result", {}).get("errorText"): navfail = True
                if navfail: return None
                if loaded and not inflight:
                    if quiet_since is None: quiet_since = time.time()
                    elif time.time() - quiet_since >= 0.5: return (quiet_since - t0) * 1000
                else: quiet_since = None
            return None
        finally:
            try: s.call("Target.disposeBrowserContext", {"browserContextId": ctx}, timeout=5)
            except Exception: pass
    def close(s):
        try: s.p.kill()
        except Exception: pass

print("engine\turl\trun\tsettle_ms\tstatus\tchrome_ver", flush=True)
ok = {"spidermonkey": 0, "v8-chrome": 0}; tot = 0
ch = Chrome()
try:
    for r in range(1, a.runs + 1):
        for u in urls:
            tot += 1
            for eng, fn in (("spidermonkey", manuk_one), ("v8-chrome", ch.settle)):
                try: v = fn(u)
                except Exception: v = None
                if v is not None: ok[eng] += 1
                print(f"{eng}\t{u}\t{r}\t{'' if v is None else f'{v:.1f}'}\t{'OK' if v is not None else 'NOSETTLE'}\t{pin}", flush=True)
finally:
    ch.close()
for eng, n in ok.items():
    assert n >= a.min_ok * tot, f"arm {eng} produced only {n}/{tot} OK rows (< {a.min_ok:.0%}): arm incomplete"
