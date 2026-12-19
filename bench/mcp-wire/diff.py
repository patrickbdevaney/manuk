#!/usr/bin/env python3
"""FL.D1.3: diff two transcripts from transcript.py. Exit 1 on any difference outside the declared allowlist:
  - page ids in the `page: pXXXXXX:N` footer (random per process)
  - serverInfo.name/version (rmcp's build-env identity -> manuk-mcp's own)
  - tools/call with no params: rmcp answered -32601 (its deserialiser fell through to method-not-found); we answer -32602.
usage: diff.py <baseline.json> <candidate.json>"""
import json, re, sys
def norm(e):
    s = json.dumps(e, sort_keys=True)
    s = re.sub(r"p[0-9a-f]{6}:", "pXXXXXX:", s)
    e = json.loads(s)
    r = e.get("resp", {})
    si = r.get("result", {}).get("serverInfo")
    if si: si.pop("name", None); si.pop("version", None)
    if e.get("req", {}).get("method") == "tools/call" and not e["req"].get("params"):
        r.get("error", {}).pop("code", None); r.get("error", {}).pop("message", None)
    return e
a, b = (json.load(open(f)) for f in sys.argv[1:3])
bad = 0
if len(a) != len(b): print(f"length {len(a)} != {len(b)}"); bad += 1
for i, (x, y) in enumerate(zip(a, b)):
    x, y = norm(x), norm(y)
    if x != y:
        bad += 1
        m = x.get("req", {}).get("method")
        print(f"entry {i} ({m}) differs:\n  base: {json.dumps(x, sort_keys=True)[:400]}\n  cand: {json.dumps(y, sort_keys=True)[:400]}")
print(f"{len(a)} entries, {bad} differing")
sys.exit(1 if bad else 0)
