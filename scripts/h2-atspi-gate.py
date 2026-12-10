#!/usr/bin/env python3
"""W7.H2 gate: the GUI exposes the ENGINE a11y tree to AT-SPI, read back by a real AT-SPI client.

Runs `manuk browse` under Xvfb + a private dbus session (+ at-spi bus), connects as an AT client
(python Atspi — the same protocol Orca uses), and
  1. DUMP: for each of 5 fixture pages, walks the AT-SPI tree and scores it against the engine's own
     tree (MANUK_A11Y_DUMP): an engine node matches when an AT-SPI node has the same (role, name).
     Gate: mean match >= 95% over counted engine nodes (unnamed generic containers are not counted).
  2. TASK: read a heading, follow a link (Action), fill a field (EditableText), and confirm the page
     changed / the engine saw the value.
Run via:  dbus-run-session -- xvfb-run -a python3 scripts/h2-atspi-gate.py [--mutate drop-names]
--mutate drop-names: blanks every AT-SPI name before scoring (gate must go red).
"""
import os, subprocess, sys, time, tempfile, json
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIX = os.path.join(ROOT, "tests/fixtures/h2")
BIN = os.environ.get("MANUK_BIN", os.path.join(ROOT, "target/debug/manuk"))
PAGES = ["p1_news", "p2_task", "p3_docs", "p4_shop", "p5_search"]
MUTATE = "--mutate" in sys.argv and sys.argv[sys.argv.index("--mutate") + 1]

# accesskit Role (Debug name, as the dump writes it) -> AT-SPI role names it may surface as.
ROLEMAP = {
    "Heading": {"heading"}, "Link": {"link"}, "Button": {"push button", "button"},
    "TextInput": {"entry", "text"}, "SearchInput": {"entry", "text", "search"},
    "EmailInput": {"entry", "text"}, "CheckBox": {"check box"}, "Paragraph": {"paragraph", "text"},
    "ListItem": {"list item"}, "List": {"list"}, "Navigation": {"landmark", "navigation"},
    "Main": {"landmark", "main"}, "Banner": {"landmark"}, "ContentInfo": {"landmark"},
    "Article": {"article"}, "Label": {"label", "static"}, "Table": {"table"}, "Row": {"table row"},
    "Cell": {"table cell"}, "ColumnHeader": {"column header", "table column header"},
    "Caption": {"caption"}, "Document": {"document web", "document frame", "frame"},
    "Form": {"form"}, "Region": {"landmark", "section", "panel"}, "Search": {"landmark", "search"},
    "Code": {"section", "static", "text", "code"}, "Section": {"section", "panel"},
    "GenericContainer": {"section", "panel", "generic", "filler", "static"},
    "Group": {"panel", "grouping", "section"}, "SectionHeader": {"landmark", "header"},
    "SectionFooter": {"landmark", "footer"}, "TextRun": {"static", "text", "label"},
    "Window": {"frame", "window"},
}

def walk(a, depth=0, out=None):
    out = [] if out is None else out
    try:
        out.append((a.get_role_name(), a.get_name() or "", a))
        n = a.get_child_count()
    except Exception:
        return out
    for i in range(min(n, 5000)):
        try:
            c = a.get_child_at_index(i)
        except Exception:
            continue
        if c is not None:
            walk(c, depth + 1, out)
    return out

def find_app(timeout=40):
    t0 = time.time()
    while time.time() - t0 < timeout:
        desk = Atspi.get_desktop(0)
        for i in range(desk.get_child_count()):
            app = desk.get_child_at_index(i)
            if app and (app.get_name() or "").lower().startswith("manuk"):
                return app
        time.sleep(0.4)
    return None

def read_dump(path):
    rows = []
    for ln in open(path, encoding="utf-8").read().split("\n"):
        if ln:
            p = ln.split("\t") + ["", ""]
            rows.append((p[0], p[1], p[2]))
    return rows

def launch(url, dump):
    env = dict(os.environ, MANUK_A11Y_DUMP=dump, GTK_A11Y="atspi", NO_AT_BRIDGE="0",
               WGPU_BACKEND="vulkan", MANUK_PROFILE_DIR=tempfile.mkdtemp(prefix="h2prof"))
    return subprocess.Popen([BIN, "browse", url], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

def settle(path, tries=100):
    for _ in range(tries):
        if os.path.exists(path):
            return True
        time.sleep(0.2)
    return False

def score(page):
    dump = tempfile.mktemp(suffix=".tsv")
    p = launch("file://" + os.path.join(FIX, page + ".html"), dump)
    try:
        app = find_app()
        if app is None:
            return None, "no AT-SPI application", 0, 0
        walk(app)  # an AT touching the app is what activates the adapter
        if not settle(dump):
            return None, "no engine dump (adapter never asked for the tree)", 0, 0
        time.sleep(1.5)
        eng = read_dump(dump)
        at = walk(app)
        pool = [(r, ((n if MUTATE != "drop-names" else "")).strip()) for r, n, _ in at]
        counted = [e for e in eng if not (e[0] in ("GenericContainer", "Unknown") and not e[1])]
        hit = 0
        for role, name, _ in counted:
            okroles = ROLEMAP.get(role)
            for i, (r, n) in enumerate(pool):
                if n == name.strip() and (okroles is None or r in okroles):
                    pool.pop(i); hit += 1; break
        return hit / max(1, len(counted)), "", hit, len(counted)
    finally:
        p.kill(); p.wait()

def task():
    """read heading -> follow link -> fill field, all through AT-SPI."""
    dump = tempfile.mktemp(suffix=".tsv")
    p = launch("file://" + os.path.join(FIX, "p2_task.html"), dump)
    log = []
    try:
        app = find_app()
        if app is None:
            return False, ["no app"]
        walk(app)
        if not settle(dump):
            return False, ["no dump"]
        time.sleep(1.5)
        nodes = walk(app)
        heads = [n for r, n, _ in nodes if r == "heading"]
        log.append(f"read heading: {heads[:1]}")
        ok = heads[:1] == ["Create your account"]
        # fill a field
        ent = next((a for r, n, a in nodes if r in ("entry", "text") and n == "Full name"), None)
        filled = False
        if ent is not None:
            # accesskit_unix exposes no EditableText, so a screen-reader user fills a field the way
            # Orca does: move focus to it (Component.grab_focus -> our Focus action), then type.
            try:
                filled = bool(ent.get_component_iface().grab_focus())
                # no window manager under Xvfb: focus the window as a WM would, then type with XTest
                # (the X-level path a physical keyboard takes; Atspi.generate_keyboard_event is not
                # delivered under bare Xvfb).
                x_focus_manuk()
                x_type("Ada Lovelace")
            except Exception as e:
                log.append(f"focus/type err {e}")
        time.sleep(1.5)
        vals = [r[2] for r in read_dump(dump)]
        field_ok = "Ada Lovelace" in vals
        log.append(f"fill field: ATSPI grab_focus+type={filled} engine saw value={field_ok}")
        # follow the link
        link = next((a for r, n, a in nodes if r == "link" and n == "Read the guide first"), None)
        followed = False
        if link is not None:
            act = link.get_action_iface()
            if act and act.get_n_actions() > 0:
                act.do_action(0)
                for _ in range(40):
                    time.sleep(0.3)
                    if any(h[1] == "Widget documentation" and h[0] == "Heading" for h in read_dump(dump)):
                        followed = True; break
        log.append(f"follow link: navigated to docs page = {followed}")
        return ok and field_ok and followed, log
    finally:
        p.kill(); p.wait()

def x_focus_manuk():
    # Xvfb has no window manager, so nothing focuses the window; do what a WM does (XSetInputFocus).
    import ctypes, re
    out = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    m = re.search(r'(0x[0-9a-f]+) "[^"]*manuk"', out)
    if not m:
        return False
    x = ctypes.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = ctypes.c_void_p
    d = x.XOpenDisplay(None)
    x.XSetInputFocus(ctypes.c_void_p(d), ctypes.c_ulong(int(m.group(1), 16)), 1, 0)
    x.XFlush(ctypes.c_void_p(d))
    return True

def x_type(text):
    import ctypes
    X = ctypes.CDLL("libX11.so.6"); T = ctypes.CDLL("libXtst.so.6")
    X.XOpenDisplay.restype = ctypes.c_void_p
    d = ctypes.c_void_p(X.XOpenDisplay(None))
    T.XTestFakeMotionEvent(d, 0, 400, 600, 0)
    shift = X.XKeysymToKeycode(d, ctypes.c_ulong(0xffe1))
    for ch in text:
        ks = 0xff80 + 0 if False else (0x20 if ch == " " else ord(ch.lower()))
        kc = X.XKeysymToKeycode(d, ctypes.c_ulong(ks))
        up = ch.isupper()
        if up: T.XTestFakeKeyEvent(d, shift, 1, 0)
        T.XTestFakeKeyEvent(d, kc, 1, 0); T.XTestFakeKeyEvent(d, kc, 0, 0)
        if up: T.XTestFakeKeyEvent(d, shift, 0, 0)
        X.XFlush(d); time.sleep(0.08)

def enable_at():
    # what a desktop does when a screen reader starts: flip org.a11y.Status.IsEnabled
    subprocess.run(["gdbus","call","--session","--dest","org.a11y.Bus","--object-path","/org/a11y/bus",
        "--method","org.freedesktop.DBus.Properties.Set","org.a11y.Status","IsEnabled","<true>"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

CORPUS = "docs/sprint/w7/human-corpus.tsv"
# real HUMAN-SCORECARD corpus pages, picked once by category spread (not by result); live fetch
CORPUS_IDS = ["h06", "h11", "h25", "h26", "h27", "h28", "h44", "h47", "h49", "h01", "h36", "h34"]

def stable_dump(path, timeout=60):
    """a real page streams in: wait until the dump stops changing for 4s (and has content)."""
    last, since, t0 = None, time.time(), time.time()
    while time.time() - t0 < timeout:
        if os.path.exists(path):
            cur = open(path, encoding="utf-8").read()
            if cur != last:
                last, since = cur, time.time()
            elif time.time() - since >= 4 and cur.count("\n") > 20:
                return True
        time.sleep(0.5)
    return last is not None and last.count("\n") > 20

def score_url(url):
    dump = tempfile.mktemp(suffix=".tsv")
    p = launch(url, dump)
    try:
        app = find_app()
        if app is None:
            return None, "no AT-SPI application", 0, 0
        walk(app)
        if not stable_dump(dump):
            return None, "page never produced a tree (load failed?)", 0, 0
        eng = read_dump(dump)
        at = walk(app)
        pool = [(r, ((n if MUTATE != "drop-names" else "")).strip()) for r, n, _ in at]
        counted = [e for e in eng if not (e[0] in ("GenericContainer", "Unknown") and not e[1])]
        hit = 0
        for role, name, _ in counted:
            okroles = ROLEMAP.get(role)
            for i, (r, n) in enumerate(pool):
                if n == name.strip() and (okroles is None or r in okroles):
                    pool.pop(i); hit += 1; break
        return hit / max(1, len(counted)), "", hit, len(counted)
    finally:
        p.kill(); p.wait()

def chrome_check():
    """the browser's own UI is reachable by AT: tab strip, toolbar buttons, omnibox (focus + value)."""
    dump = tempfile.mktemp(suffix=".tsv")
    p = launch("file://" + os.path.join(FIX, "p2_task.html"), dump)
    log = []
    try:
        app = find_app()
        if app is None:
            return False, ["no app"]
        walk(app)
        if not settle(dump):
            return False, ["no dump"]
        time.sleep(1.5)
        nodes = walk(app)
        omni = next((a for r, n, a in nodes if n == "Address and search bar"), None)
        names = {n for r, n, _ in nodes}
        have = all(x in names for x in ("Back", "Forward", "Reload", "New tab", "Tabs"))
        tab = any(r == "page tab" for r, n, _ in nodes)
        log.append(f"omnibox node: {omni is not None}; Back/Forward/Reload/New tab/Tabs: {have}; tab node: {tab}")
        focused = False
        if omni is not None:
            log.append(f"omnibox role={next(r for r, n, a in nodes if n == 'Address and search bar')}")
        if omni is not None and MUTATE != "no-omnibox":
            omni.get_component_iface().grab_focus()
            time.sleep(1.5)
            vals = [r for r in read_dump(dump) if r[1] == "Address and search bar"]
            focused = bool(vals) and vals[0][2].startswith("file://")
            log.append(f"omnibox after AT focus holds URL: {focused} ({vals[:1]})")
        return omni is not None and have and tab and focused, log
    finally:
        p.kill(); p.wait()

def corpus_main():
    enable_at()
    ids = {l.split("\t")[0]: l.rstrip("\n").split("\t") for l in open(os.path.join(ROOT, CORPUS))}
    res = []
    for i in CORPUS_IDS:
        _, cat, url = ids[i]
        r, why, h, c = score_url(url)
        res.append((i, r, why, h, c))
        print(f"{i} {cat} {url}: " + (f"{h}/{c} = {100*r:.1f}%" if r is not None else f"UNSCORED {why}"), flush=True)
    valid = [r for _, r, *_ in res if r is not None]
    mean = sum(valid) / len(valid) if valid else 0.0
    print(f"CORPUS scored {len(valid)}/{len(res)} pages, mean match {100*mean:.1f}% (gate: >=10 pages, mean >= 95%)")
    cok, log = chrome_check()
    for l in log: print("  " + l)
    print(f"CHROME-UI {'PASS' if cok else 'FAIL'}")
    sys.exit(0 if (len(valid) >= 10 and mean >= 0.95 and cok) else 1)

def main():
    if "--corpus" in sys.argv:
        return corpus_main()
    enable_at()
    res = []
    for pg in PAGES:
        r, why, h, c = score(pg)
        res.append((pg, r, why, h, c))
        print(f"{pg}: " + (f"{h}/{c} = {100*r:.1f}%" if r is not None else f"FAIL {why}"))
    valid = [r for _, r, *_ in res if r is not None]
    mean = sum(valid) / len(PAGES) if len(valid) == len(PAGES) else 0.0
    print(f"DUMP mean match {100*mean:.1f}% (gate >= 95%)")
    tok, log = task()
    for l in log: print("  " + l)
    print(f"TASK {'PASS' if tok else 'FAIL'}")
    sys.exit(0 if (mean >= 0.95 and tok) else 1)

main()
