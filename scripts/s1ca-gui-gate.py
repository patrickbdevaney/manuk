#!/usr/bin/env python3
"""FL.S1.c.a gate: what isolation by default took from a GUI tab, checked in the real window under Xvfb with
isolation on (the default) and with MANUK_ISOLATE=0. Per feature the two modes must give the same, passing result.

  refresh   a zero-delay <meta http-equiv=refresh> lands on its target
  history   replaceState at load and pushState on click reach the address bar
  a11y      an AT-SPI client reads the page, follows a link, and focuses + types into a field
  password  Ctrl+K fills the saved login; a typed login is offered for saving and Enter saves it

Private D-Bus session, gnome-keyring, HOME and vault: nothing of the user's is touched.
usage: scripts/s1ca-gui-gate.py [--mutate refresh|history|a11y|password] [--only FEATURE]
       (BIN=path/to/manuk; the renderer is looked up beside it)
A mutation switches one isolated-tab wiring off; that feature's check must go red.
"""
import http.server
import os
import subprocess
import sys
import tempfile
import threading
import time
import importlib.util

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.abspath(os.environ.get("BIN", os.path.join(ROOT, "target/release/manuk")))
FEATURES = ["refresh", "history", "a11y", "password"]
MUTATIONS = {
    "refresh": "MANUK_NO_ISO_REFRESH",
    "history": "MANUK_NO_EVENT_NAV_DRAIN",
    "a11y": "MANUK_NO_ISO_A11Y",
    "password": "MANUK_NO_ISO_PASSWORD",
}
TOP = 76  # shell chrome height at dpr 1


def arg(flag):
    return sys.argv[sys.argv.index(flag) + 1] if flag in sys.argv else None


# Re-exec inside a private D-Bus session with a throwaway HOME, so the keyring and the a11y bus are ours.
if not os.environ.get("S1CA_INNER"):
    home = tempfile.mkdtemp(prefix="s1ca-home-")
    os.makedirs(home + "/run", mode=0o700)
    env = dict(os.environ, S1CA_INNER="1", HOME=home, XDG_RUNTIME_DIR=home + "/run",
               XDG_DATA_HOME=home + "/data", XDG_CONFIG_HOME=home + "/config", XDG_STATE_HOME=home + "/state")
    env.pop("MANUK_ISOLATE", None)
    env.pop("DBUS_SESSION_BUS_ADDRESS", None)
    rc = subprocess.run(["dbus-run-session", "--", sys.executable, os.path.abspath(__file__), *sys.argv[1:]],
                        env=env).returncode
    subprocess.run(["rm", "-rf", home])
    sys.exit(rc)

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

spec = importlib.util.spec_from_file_location("xtest_drive", os.path.join(ROOT, "scripts/xtest-drive.py"))
xt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(xt)

HITS = []  # (path, body)
PAGES = {
    "/meta": "<title>stub</title><meta http-equiv='refresh' content='0;url=/meta-dest'>stub",
    "/meta-dest": "<title>arrived</title><h1>arrived</h1>",
    "/push": "<title>push</title><script>history.replaceState({},'','/routed-at-load')</script>"
             "<button onclick=\"history.pushState({},'','/routed-by-click')\">route</button>",
    "/a11y": "<title>a11y</title><h1>Alpha Heading</h1><a href='/linked'>Follow me</a>"
             "<form action='/typed'><label>Full name <input name='q'></label></form>",
    "/linked": "<title>linked</title><h1>Linked Page</h1>",
    "/login": "<title>login</title><body style='margin:0'><form method='post' action='/done'>"
              "<input name='u' style='position:absolute;left:100px;top:100px;width:300px;height:40px'>"
              "<input name='p' type='password' style='position:absolute;left:100px;top:180px;width:300px;height:40px'>"
              "<button style='position:absolute;left:100px;top:260px;width:200px;height:40px'>Sign in</button></form>",
    "/done": "<title>done</title><h1>signed in</h1>",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def serve(self, body):
        HITS.append((self.path, body))
        page = PAGES.get(self.path.split("?")[0], "<title>other</title>other").encode()
        self.send_response(200)
        self.send_header("content-type", "text/html")
        self.send_header("content-length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)

    def do_GET(self):
        self.serve("")

    def do_POST(self):
        self.serve(self.rfile.read(int(self.headers.get("content-length", 0))).decode())


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
threading.Thread(target=srv.serve_forever, daemon=True).start()
BASE = f"http://127.0.0.1:{srv.server_address[1]}"


def until(f, secs=20):
    end = time.time() + secs
    while time.time() < end:
        try:
            if f():
                return True
        except Exception:
            pass
        time.sleep(0.25)
    return False


def hit(path):
    return any(p == path for p, _ in HITS)


def walk(a, out):
    try:
        out.append((a.get_role_name(), a.get_name() or "", a))
        for i in range(min(a.get_child_count(), 2000)):
            c = a.get_child_at_index(i)
            if c is not None:
                walk(c, out)
    except Exception:
        pass
    return out


def find_app():
    desk = Atspi.get_desktop(0)
    for i in range(desk.get_child_count()):
        app = desk.get_child_at_index(i)
        if app and (app.get_name() or "").lower().startswith("manuk"):
            return app
    return None


class Window:
    def __init__(self, path, env, display):
        self.dump = tempfile.mktemp(suffix=".tsv")
        self.log = tempfile.mktemp(suffix=".log")
        e = dict(env, MANUK_A11Y_DUMP=self.dump, MANUK_PROFILE_DIR=tempfile.mkdtemp(prefix="s1caprof"),
                 MANUK_STATE=env["S1CA_STATE"], RUST_LOG="warn,manuk=info", NO_COLOR="1", DISPLAY=display)
        self.p = subprocess.Popen([BIN, "--allow-private-network", "browse", BASE + path], env=e,
                                  stdout=open(self.log, "w"), stderr=subprocess.STDOUT)
        self.x = xt.Drive(display)
        until(lambda: hit(path), 40)
        time.sleep(2.5)
        self.x.focus_top()
        time.sleep(0.5)

    def close(self):
        self.p.kill()
        self.p.wait()

    def isolated(self):
        return subprocess.run(["pgrep", "-P", str(self.p.pid), "-x", "manuk-renderer"],
                              capture_output=True).returncode == 0

    def nodes(self):
        app = find_app()
        return walk(app, []) if app else []

    def node(self, roles, name):
        return next((a for r, n, a in self.nodes() if r in roles and n == name), None)

    def rows(self):
        try:
            return [ln.split("\t") + ["", ""] for ln in open(self.dump).read().split("\n") if ln]
        except OSError:
            return []

    def address(self):
        self.nodes()  # an AT touching the app is what keeps the tree flowing
        return next((r[2] for r in self.rows() if r[0] == "UrlInput"), "").replace(BASE, "")


def act(node):
    a = node.get_action_iface() if node is not None else None
    return bool(a and a.get_n_actions() and a.do_action(0))


def refresh(w, out):
    until(lambda: hit("/meta-dest"), 10)
    out["reached_target"] = hit("/meta-dest")
    out["address"] = until(lambda: w.address() == "/meta-dest", 10)


def history(w, out):
    out["replace_at_load"] = until(lambda: w.address() == "/routed-at-load", 12)
    until(lambda: w.node(("push button", "button"), "route") is not None, 10)
    act(w.node(("push button", "button"), "route"))
    out["push_on_click"] = until(lambda: w.address() == "/routed-by-click", 12)


def a11y(w, out):
    out["reads_heading"] = until(lambda: w.node(("heading",), "Alpha Heading") is not None, 12)
    ent = w.node(("entry", "text"), "Full name")
    if ent is not None:
        ent.get_component_iface().grab_focus()
        time.sleep(1.0)
        w.x.type("Ada")
        time.sleep(0.5)
        w.x.key("Return")
    out["focus_and_type"] = until(lambda: hit("/typed?q=Ada"), 8)
    HITS.clear()
    w.close()
    w.__init__("/a11y", w.env, w.display)
    until(lambda: w.node(("link",), "Follow me") is not None, 12)
    act(w.node(("link",), "Follow me"))
    out["follows_link"] = until(lambda: hit("/linked"), 8)
    out["reads_new_page"] = until(lambda: w.node(("heading",), "Linked Page") is not None, 10)


def vault_list(env):
    return subprocess.run([BIN, "vault", "list"], env=dict(env, MANUK_STATE=env["S1CA_STATE"]),
                          capture_output=True, text=True, timeout=30).stdout


def password(w, out):
    posted = lambda s: any(p == "/done" and b == s for p, b in HITS)
    submit = lambda: w.x.click(200, TOP + 280)  # a submit-button click: fill + send
    w.x.move(700, 700)
    w.x.key("k", "Control_L")
    time.sleep(2.0)
    submit()
    out["fills_saved_login"] = until(lambda: posted("u=alice&p=s3cret"), 10)
    HITS.clear()
    w.close()
    w.__init__("/login", w.env, w.display)
    w.x.click(200, TOP + 120)
    time.sleep(0.5)
    w.x.type("bob")
    w.x.click(200, TOP + 200)
    time.sleep(0.5)
    w.x.type("hunter2")
    time.sleep(0.5)
    w.x.key("Return")  # Enter: the gesture that offers to save (a button click does not, FL.S1.c.a.c)
    until(lambda: posted("u=bob&p=hunter2"), 10)
    out["submits_typed_login"] = posted("u=bob&p=hunter2")
    time.sleep(2.0)
    w.x.key("Return")  # accept the save prompt
    out["saves_new_login"] = until(lambda: "bob" in vault_list(w.env), 8)


CHECKS = {"refresh": ("/meta", refresh), "history": ("/push", history), "a11y": ("/a11y", a11y),
          "password": ("/login", password)}


def main():
    mutate, only = arg("--mutate"), arg("--only")
    features = [only or mutate] if (only or mutate) else FEATURES
    xv = None
    display = ":93"
    xv = subprocess.Popen(["Xvfb", display, "-screen", "0", "1280x900x24"], stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL)
    time.sleep(1.5)
    os.environ["DISPLAY"] = display
    kr = subprocess.run(["gnome-keyring-daemon", "--daemonize", "--unlock", "--components=secrets"],
                        input=b"gate-password", capture_output=True)
    assert kr.returncode == 0, kr.stderr
    subprocess.run(["gdbus", "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
                    "--method", "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled", "<true>"],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = True
    try:
        for f in features:
            results = {}
            for mode in ["isolated", "in-process"]:
                state = tempfile.mkdtemp(prefix="s1castate", dir=os.environ["HOME"])
                env = dict(os.environ, S1CA_STATE=state)
                if mode == "in-process":
                    env["MANUK_ISOLATE"] = "0"
                if mutate:
                    env[MUTATIONS[mutate]] = "1"
                if f == "password":
                    r = subprocess.run([BIN, "vault", "add", BASE + "/login", "alice"], input="s3cret\n",
                                       env=dict(env, MANUK_STATE=state), capture_output=True, text=True, timeout=30)
                    assert r.returncode == 0, r.stderr
                path, check = CHECKS[f]
                out = {}
                HITS.clear()
                w = Window.__new__(Window)
                w.env, w.display = env, display
                w.__init__(path, env, display)
                w.env, w.display = env, display
                try:
                    want = mode == "isolated"
                    assert w.isolated() == want, f"{mode}: renderer process present = {w.isolated()}"
                    check(w, out)
                finally:
                    w.close()
                    if os.environ.get("S1CA_LOG"):
                        print(open(w.log, errors="replace").read()[-3000:])
                results[mode] = out
                print(f"{f:9} {mode:10} {out}", flush=True)
            same = results["isolated"] == results["in-process"]
            passed = all(results["isolated"].values()) and results["isolated"] != {}
            print(("PASS " if same and passed else "FAIL ") + f)
            ok &= same and passed
    finally:
        xv.kill()
        subprocess.run(["pkill", "-f", "gnome-keyring-daemon --daemonize --unlock --components=secrets"],
                       capture_output=True)
    sys.exit(0 if ok else 1)


main()
