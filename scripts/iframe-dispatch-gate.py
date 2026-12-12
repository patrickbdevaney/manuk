#!/usr/bin/env python3 -I
"""W7.H4.b.a gate: a parent's dispatchEvent()/click() on a node of a child frame reaches the listeners the child's OWN
script registered (tests/fixtures/iframe-dispatch). This is the step Speedometer's TodoMVC workload needs (the runner adds
items by dispatching 'change'/'keypress' on the framed .new-todo, then click()s the framed checkboxes).
usage: iframe-dispatch-gate.py [--child FILE]  (--child swaps child.html, to prove the gate can go red). exit 0 pass, 1 fail."""
import os, sys, http.server, threading, functools, shutil, tempfile
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
src = os.path.join(HERE, "..", "tests/fixtures/iframe-dispatch")
d = tempfile.mkdtemp(); shutil.copytree(src, d, dirs_exist_ok=True)
if "--child" in sys.argv: shutil.copy(sys.argv[sys.argv.index("--child") + 1], os.path.join(d, "child.html"))
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Q, directory=d))
threading.Thread(target=s.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{s.server_address[1]}/parent.html"
want = "r=changed kp13 click:item"
with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
    m.call("navigate", url=url); m.call("wait_for", text="r=")
    o = m.call("observe")
ok = want in o
print("PASS" if ok else "FAIL", url, want if ok else o[:300])
# Second case: a frame navigated from script AFTER it loaded (`frame.src = ...`) must load the new document and fire load again.
if "--child" not in sys.argv:
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
        m.call("navigate", url=url.replace("parent.html", "renav.html")); m.call("wait_for", text="load2:B")
        o2 = m.call("observe")
    ok2 = "nav=load1:A,load2:B" in o2
    print("PASS" if ok2 else "FAIL", "renav", "nav=load1:A,load2:B" if ok2 else o2[:300])
    ok = ok and ok2
sys.exit(0 if ok else 1)
