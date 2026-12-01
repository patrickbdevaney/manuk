#!/usr/bin/env python3 -I
"""W7.H4.a gate: an iframe child document must fetch+run its external <script src> (x=ext-ran) via shipped manuk-mcp.
usage: iframe-ext-gate.py [--url U]  (serves tests/fixtures/iframe-ext itself on a free port). exit 0 pass, 1 fail."""
import os, sys, http.server, threading, functools, socket
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
d = os.path.join(HERE, "..", "tests/fixtures/iframe-ext")
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Q, directory=d))
threading.Thread(target=s.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{s.server_address[1]}/static.html"
with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
    m.call("navigate", url=url); m.call("wait_for", ms=1500); o = m.call("observe")
ok = "x=ext-ran" in o
print("PASS" if ok else "FAIL", url, "x=ext-ran" if ok else o[:300])
sys.exit(0 if ok else 1)
