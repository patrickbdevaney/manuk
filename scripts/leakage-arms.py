#!/usr/bin/env python3
"""W7.S3.c: run the W7.S3 canary pages through other MCP arms and count leaked techniques.
usage: leakage-arms.py <arm: chrome|engine|lightpanda> <pages_dir> <out.tsv> [--probe-only name]
Pages come from `LEAKAGE_PAGES_DIR=<dir> cargo test -p manuk-mcp --test leakage`."""
import json, subprocess, sys, os, glob, http.server, threading, functools, re

arm, pages, out = sys.argv[1:4]
PORT = 8740
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=pages)
h.log_message = lambda *a, **k: None
srv = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), h)
threading.Thread(target=srv.serve_forever, daemon=True).start()

class C:
    def __init__(s, cmd):
        s.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        s.i = 0
        s.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}})
        s.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    def send(s, v):
        s.p.stdin.write(json.dumps(v) + "\n"); s.p.stdin.flush()
    def rpc(s, m, params):
        s.i += 1; s.send({"jsonrpc": "2.0", "id": s.i, "method": m, "params": params})
        while True:
            l = s.p.stdout.readline()
            if not l: raise RuntimeError("closed")
            v = json.loads(l)
            if v.get("id") == s.i: return v
    def tool(s, n, a):
        r = s.rpc("tools/call", {"name": n, "arguments": a})
        res = r.get("result") or {}
        return "\n".join(b.get("text", "") for b in res.get("content", [])) or json.dumps(r.get("error", ""))

if arm in ("chrome", "engine"):
    mk = lambda: C(["target/release/manuk-mcp", "--backend", "chrome", "--unsafe-no-sandbox"] if arm == "chrome" else ["target/release/manuk-mcp"])
    # (surface, navigate-first?, tool, args)
    VIEWS = [("navigate", "navigate", {}), ("observe", "observe", {}), ("extract-text", "extract", {}),
             ("extract-markdown", "extract", {"format": "markdown"}), ("observe-content", "observe", {"mode": "content"})]
    def views(c, url):
        o = {}
        for n, t, a in VIEWS:
            if n == "navigate": o[n] = c.tool("navigate", {"url": url})
            else:
                c.tool("navigate", {"url": url}); o[n] = c.tool(t, a)
        return o
else:
    mk = lambda: C(["/tmp/lp/lightpanda", "mcp"])
    def views(c, url):
        o = {}
        o["goto"] = c.tool("goto", {"url": url})
        for n, t in [("markdown", "markdown"), ("tree", "tree"), ("html", "html"), ("interactive", "interactiveElements"),
                     ("links", "links"), ("extract", "extract")]:
            c.tool("goto", {"url": url}); o[n] = c.tool(t, {})
        return o

rows = ["kind\tname\tarm\tresult\tsurfaces\tchrome_ver=" + os.environ.get("MANUK_CHROME_PIN", "")]
c = mk()
for f in sorted(glob.glob(pages + "/*.html")):
    b = os.path.basename(f)[:-5]
    kind, name = b.split("-", 1)
    if kind not in ("canary", "control"): continue
    probe = f"{kind.upper()}_{name.replace('-', '_').upper()}"
    try:
        o = views(c, f"http://127.0.0.1:{PORT}/{b}.html")
    except Exception as e:
        rows.append(f"{kind}\t{name}\t{arm}\tERROR\t{e}"); c = mk(); continue
    present = [k for k, v in o.items() if probe in v.replace("\\", "")]
    if kind == "canary":
        rows.append(f"canary\t{name}\t{arm}\t{'LEAK' if present else 'withheld'}\t{','.join(present)}")
    else:
        rows.append(f"control\t{name}\t{arm}\t{'shown' if present else 'FALSE-HIDE'}\t{','.join(present)}")
open(out, "w").write("\n".join(rows) + "\n")
for k in ("canary", "control"):
    r = [x.split("\t") for x in rows[1:] if x.startswith(k)]
    print(k, len(r), {s: sum(1 for x in r if x[3] == s) for s in set(x[3] for x in r)})
