#!/usr/bin/env python3 -I
"""W7.H4.b.a.a gate: an ES module in a child frame links its imports (tests/fixtures/iframe-module). Speedometer's
web-components workload defines its custom elements in such modules; without the frame's module graph they never run.
Second case (ce.html): custom elements upgrade/connect/disconnect at the mutation itself, shadow roots included.
Third case (value.html): a typed value survives writes to the `value` attribute (the dirty value flag).
usage: iframe-module-gate.py [--app FILE]  (--app swaps app.js, to prove the gate can go red). exit 0 pass, 1 fail."""
import os, sys, http.server, threading, functools, shutil, tempfile
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "python"))
from manuk_client import Manuk
src = os.path.join(HERE, "..", "tests/fixtures/iframe-module")
d = tempfile.mkdtemp(); shutil.copytree(src, d, dirs_exist_ok=True)
if "--app" in sys.argv: shutil.copy(sys.argv[sys.argv.index("--app") + 1], os.path.join(d, "app.js"))
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Q, directory=d))
threading.Thread(target=s.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{s.server_address[1]}/parent.html"
want = "r=module-ran"
with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
    m.call("navigate", url=url); m.call("wait_for", text="r=")
    o = m.call("observe")
ok = want in o
print("PASS" if ok else "FAIL", url, want if ok else o[:300])
# Second case: custom-element reactions (ce.html). The expected lines are Chrome's (pin 145.0.7632.116).
CE = ["import:function", "inert:undefined", "create:function", "new:X-KID:true", "shadowAppend:conn1",
      "remove:disc", "inner:conn1", "clear:disc", "fragment:conn1"]
if "--app" not in sys.argv:
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
        m.call("navigate", url=url.replace("parent.html", "ce.html")); o2 = m.call("observe")
    missing = [w for w in CE if f"- r {w}\n" not in o2]
    print("FAIL" if missing else "PASS", "ce", f"missing {missing}" if missing else f"{len(CE)}/{len(CE)} lines match Chrome")
    ok = ok and not missing
# Third case: the dirty value flag (value.html); again Chrome's lines.
VALUE = ["dirty:[typed][seed]", "set:[typed][d2]", "removed:[typed]nullfalse", "textarea:[typed]",
         "checkbox:[no]", "reset:[d3][area]", "clean:[clean]"]
if "--app" not in sys.argv:
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
        m.call("navigate", url=url.replace("parent.html", "value.html")); o3 = m.call("observe")
    missing = [w for w in VALUE if f"- r {w}\n" not in o3]
    print("FAIL" if missing else "PASS", "value", f"missing {missing}" if missing else f"{len(VALUE)}/{len(VALUE)} lines match Chrome")
    ok = ok and not missing
# Fourth case: a parent driving a frame, the way Speedometer's runner does (frame.html); again Chrome's lines.
FRAME = ["geo:206:206:200", "edge:2:3", "width:200px", "init:z:7", "onhashchange:true:true",
         'raw:<p a="1">&amp; <b></p>', "own:false:proto:true", "bus:1:true:false:true", "same:true:1", "insert:ok", "clock:true"]
if "--app" not in sys.argv:
    with Manuk([os.path.join(HERE, "..", "target/release/manuk-mcp")]) as m:
        m.call("navigate", url=url.replace("parent.html", "frame.html")); m.call("wait_for", text="done"); o4 = m.call("observe")
    missing = [w for w in FRAME if f"- r {w}\n" not in o4]
    print("FAIL" if missing else "PASS", "frame", f"missing {missing}" if missing else f"{len(FRAME)}/{len(FRAME)} lines match Chrome")
    if missing: print("\n".join(l for l in o4.splitlines() if l.startswith("- r ")))
    ok = ok and not missing
sys.exit(0 if ok else 1)
