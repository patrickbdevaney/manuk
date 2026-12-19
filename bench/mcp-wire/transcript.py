#!/usr/bin/env python3
"""FL.D1.3: record the stdio JSON-RPC transcript of manuk-mcp for a fixed request script.
usage: transcript.py <bin> <out.json>   (volatile fields are normalized; diff two outputs with diff.py)"""
import json, subprocess, sys, os, select

REQS = [
 ("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "wire", "version": "0"}}),
 ("NOTIFY", "notifications/initialized"),
 ("ping", None),
 ("tools/list", {}),
 ("tools/call", {"name": "no_such_tool", "arguments": {}}),
 ("tools/call", {"name": "evaluate", "arguments": {}}),
 ("tools/call", {"name": "observe", "arguments": {}}),
 ("tools/call", {"name": "navigate", "arguments": {"url": "data:text/html,<title>t</title><button>Go</button><p>hello</p>"}}),
 ("tools/call", {"name": "observe", "arguments": {"mode": "interactive"}}),
 ("tools/call", {"name": "screenshot", "arguments": {}}),
 ("tools/call", {"name": "webmcp_nothing", "arguments": {}}),
 ("tools/call", {}),
 ("no/such_method", {}),
 ("tools/list", {"cursor": "x"}),
 ("resources/list", {}),
 ("prompts/list", {}),
 ("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "wire", "version": "0"}}),
 ("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "wire", "version": "0"}}),
 ("initialize", {"protocolVersion": "1999-01-01", "capabilities": {}, "clientInfo": {"name": "wire", "version": "0"}}),
]

def run(binp):
    p = subprocess.Popen([binp, "--no-confine"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True, env=dict(os.environ, MANUK_BACKEND="engine"))
    out, i = [], 0
    def rd():
        if not select.select([p.stdout], [], [], 60)[0]: return {"TIMEOUT": True}
        return json.loads(p.stdout.readline())
    for m, params in REQS:
        if m == "NOTIFY":
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": params}) + "\n"); p.stdin.flush(); continue
        i += 1
        req = {"jsonrpc": "2.0", "id": i, "method": m}
        if params is not None: req["params"] = params
        p.stdin.write(json.dumps(req) + "\n"); p.stdin.flush()
        r = rd()
        while "id" not in r and "TIMEOUT" not in r:   # server-initiated notification
            out.append({"notification": r}); r = rd()
        out.append({"req": {"method": m, "params": params}, "resp": r})
    p.stdin.close()
    try: p.wait(10)
    except Exception: p.kill()
    return out

def norm(o):
    s = json.dumps(o)
    return json.loads(s)

if __name__ == "__main__":
    t = run(sys.argv[1])
    json.dump(t, open(sys.argv[2], "w"), indent=1, sort_keys=True)
    print(len(t), "entries ->", sys.argv[2])
