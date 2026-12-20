#!/usr/bin/env python3 -I
"""FL.P1.7.a: collect the first-touch function order of manuk-mcp over a navigate/observe workload (training set =
the gate's /heavy twice + observe, plus the other fixture pages). usage: profile.py UNSTRIPPED SYMS OUT"""
import os, sys, threading
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.append(os.path.dirname(HERE))
import harness, fixtures
unstripped, syms, out = sys.argv[1:4]
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
c = harness.Stdio(["/tmp/ptprof", syms, out, "--", unstripped, "--backend", "engine", "--agent-profile=full"]); c.hello()
for path in ["/heavy", "/heavy", "/form", "/p/1", "/late", "/f/rfc", "/f/w3c", "/f/mdn", "/heavy"]:
    t, err = c.tool("navigate", {"url": base + path})
    if err: sys.exit(f"navigate {path}: {t}")
    c.tool("observe", {})
c.close()
