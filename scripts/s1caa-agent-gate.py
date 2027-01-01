#!/usr/bin/env python3
"""FL.S1.c.a.a gate: the in-window agent (Ctrl+J) on an isolated tab, in the real window under Xvfb with a
scripted model (MANUK_AGENT_FIXTURE), with isolation on (the default) and with MANUK_ISOLATE=0.

  handoff   the agent scrolls after calling `handoff`: the human types and clicks in the window, presses
            Ctrl+Shift+R, the agent finishes, and the human goes on using the page
  takeover  the human presses Ctrl+Shift+T mid-run, types and clicks, presses Ctrl+Shift+R; then the same

Both modes must end the same: the same reports from the page (typed text, its click counter, which lives only in
the page's script state, and the scroll offset), one GET of the page (never reloaded), and the run finished.
Isolated must have a manuk-renderer child throughout; in-process must have none.

usage: scripts/s1caa-agent-gate.py [--mutate lend|giveback] [--only handoff|takeover]
       (BIN=path/to/manuk; the renderer is looked up beside it)
A mutation switches one isolated-tab wiring off; the gate must go red.
"""
import http.server
import importlib.util
import os
import subprocess
import sys
import tempfile
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.abspath(os.environ.get("BIN", os.path.join(ROOT, "target/release/manuk")))
MUTATIONS = {"lend": "MANUK_NO_ISO_AGENT", "giveback": "MANUK_NO_ISO_AGENT_GIVEBACK"}
TOP = 76  # shell chrome height at dpr 1

spec = importlib.util.spec_from_file_location("xtest_drive", os.path.join(ROOT, "scripts/xtest-drive.py"))
xt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(xt)

HITS = []
PAGE = """<title>order</title><body style='margin:0;height:4000px'>
<input id=n aria-label=Name style='position:fixed;left:20px;top:20px;width:300px;height:40px'>
<button id=b style='position:fixed;left:340px;top:20px;width:160px;height:40px'>Send</button>
<script>let c=0,send=()=>fetch('/sent?n='+n.value+'&c='+(++c)+'&y='+scrollY);b.onclick=send;
// The page body reports too: after the agent has scrolled, a click there proves the page is live.
document.addEventListener('click',e=>{if(e.target===document.body||e.target===document.documentElement)send()});
fetch('/ready')</script>"""


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        HITS.append(self.path)
        body = (PAGE if self.path == "/order" else "ok").encode()
        self.send_response(200)
        self.send_header("content-type", "text/html")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def until(f, secs=40):
    end = time.time() + secs
    while time.time() < end:
        if f():
            return True
        time.sleep(0.2)
    return False


def sent():
    return [p for p in HITS if p.startswith("/sent")]


def scenario(name, mode, mutate, base, display):
    HITS.clear()
    env = dict(os.environ, DISPLAY=display, NO_COLOR="1", RUST_LOG="warn,manuk=info",
               MANUK_PROFILE_DIR=tempfile.mkdtemp(prefix="s1caaprof"), MANUK_STATE=tempfile.mkdtemp(prefix="s1caast"),
               MANUK_AGENT_FIXTURE="2:300:handoff" if name == "handoff" else "3:4000")
    env.pop("MANUK_ISOLATE", None)
    if mode == "in-process":
        env["MANUK_ISOLATE"] = "0"
    if mutate:
        env[MUTATIONS[mutate]] = "1"
    log = tempfile.mktemp(suffix=".log")
    p = subprocess.Popen([BIN, "--allow-private-network", "browse", base + "/order"], env=env,
                         stdout=open(log, "w"), stderr=subprocess.STDOUT)
    text = lambda: open(log, errors="replace").read()
    renderer = lambda: subprocess.run(["pgrep", "-P", str(p.pid), "-x", "manuk-renderer"],
                                      capture_output=True).returncode == 0
    out, renderers = {}, []
    try:
        x = xt.Drive(display)
        assert until(lambda: "/ready" in HITS), "page never loaded:\n" + text()[-2000:]
        time.sleep(2.5)
        x.focus_top()
        x.move(700, 500)
        time.sleep(0.5)
        x.key("j", "Control_L")
        x.type("go")
        x.key("Return")
        renderers.append(renderer())

        def human():
            x.click(100, TOP + 40)
            time.sleep(0.8)
            x.type("ada")
            time.sleep(0.8)
            x.click(420, TOP + 40)
            return until(lambda: len(sent()) >= 1, 15)

        if name == "handoff":
            # The first thing the fixture does is `handoff`: wait for the window to hand the page over.
            time.sleep(4.0)
            out["human_reached_page"] = human()
            out["not_finished_before_resume"] = "fixture done" not in text()
        else:
            time.sleep(2.0)  # the opening observe is done, the model is thinking
            x.key("t", "Control_L", "Shift_L")
            time.sleep(2.0)
            out["human_reached_page"] = human()
            out["not_finished_before_resume"] = "fixture done" not in text()
        renderers.append(renderer())
        x.key("r", "Control_L", "Shift_L")
        out["agent_finished"] = until(lambda: "[agent] fixture done" in text(), 40)
        time.sleep(2.0)
        renderers.append(renderer())
        # The page is the human's again: same document, same typed text, the agent's scroll.
        x.click(700, TOP + 400)
        out["page_alive_after"] = until(lambda: len(sent()) >= 2, 15)
        time.sleep(0.5)
        out["sent"] = sent()
        out["page_gets"] = HITS.count("/order")
    finally:
        p.kill()
        p.wait()
        if os.environ.get("S1CAA_LOG"):
            print(text()[-4000:])
    return out, renderers


def main():
    arg = lambda f: sys.argv[sys.argv.index(f) + 1] if f in sys.argv else None
    mutate, only = arg("--mutate"), arg("--only")
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    display = os.environ.get("S1CAA_DISPLAY", ":92")
    xv = subprocess.Popen(["Xvfb", display, "-screen", "0", "1280x900x24"], stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL)
    time.sleep(1.5)
    ok = True
    try:
        for name in [only] if only else ["handoff", "takeover"]:
            results = {}
            for mode in ["isolated", "in-process"]:
                out, renderers = scenario(name, mode, mutate, base, display)
                results[mode] = out
                print(f"{name:8} {mode:10} renderer={renderers} {out}", flush=True)
                if renderers != [mode == "isolated"] * 3:
                    print(f"{name}: {mode}: wrong renderer processes {renderers}")
                    ok = False
            a, b = results["isolated"], results["in-process"]
            flags = [v for k, v in a.items() if k not in ("sent", "page_gets")]
            # The last report is from the page the agent handed back: same text, counter 2 (never reloaded).
            good = (a == b and all(flags) and a["page_gets"] == 1 and len(a["sent"]) == 2
                    and "n=ada&c=2&" in a["sent"][-1] and not a["sent"][-1].endswith("y=0"))
            print(("PASS " if good else "FAIL ") + name)
            ok &= good
    finally:
        xv.kill()
    sys.exit(0 if ok else 1)


main()
