#!/usr/bin/env python3 -I
"""W7.H4.b.a.a.b gate: SVG element geometry (tests/fixtures/svg-geom). The fixture's `r ...` lines must be IDENTICAL on
manuk-mcp and on the pinned Chrome backend (`manuk-mcp --backend chrome`). usage: svg-geom-gate.py [--fixture FILE]
(--fixture swaps index.html, to prove the gate can go red). exit 0 pass, 1 fail."""
import os, sys, http.server, threading, functools, shutil, tempfile
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
d = tempfile.mkdtemp(); shutil.copytree(os.path.join(HERE, "..", "tests/fixtures/svg-geom"), d, dirs_exist_ok=True)
if "--fixture" in sys.argv: shutil.copy(sys.argv[sys.argv.index("--fixture") + 1], os.path.join(d, "index.html"))
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Q, directory=d))
threading.Thread(target=s.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{s.server_address[1]}/index.html"
BIN = os.environ.get("MANUK_MCP", os.path.join(HERE, "..", "target/release/manuk-mcp"))
def lines(argv):
    with Manuk(argv) as m:
        m.call("navigate", url=url); o = m.call("observe")
    return [l[4:] for l in o.splitlines() if l.startswith("- r ")]
mine, chrome = lines([BIN]), lines([BIN, "--backend", "chrome"])
ok = bool(chrome) and mine == chrome
print("PASS" if ok else "FAIL", f"{len(mine)} manuk lines, {len(chrome)} chrome lines")
for l in chrome: print("  chrome:", l)
if not ok:
    for a, b in zip(mine + [None] * 9, chrome + [None] * 9):
        if a != b: print("  manuk :", a, "\n  chrome:", b)
sys.exit(0 if ok else 1)
