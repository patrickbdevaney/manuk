#!/usr/bin/env python3 -I
"""W7.A1.b: named mechanism for opendining-8/9/10 (manuk 0-1/3 vs Playwright 3/3). The home page has 20 restaurant cards;
15 sit in aria-hidden carousel slides and each card's rating is an aria-label on a text-less node ("Rating: 3.74"). manuk-mcp
has no evaluate on its own backend, observe drops aria-hidden subtrees, and extract(include_hidden=true) emits TEXT only,
so no manuk tool can read the 15 hidden ratings (Playwright reads them with browser_evaluate).
Local reduction: one visible card and one aria-hidden-slide card, rating as aria-label only.
W7.A1.b.a (flipped): exit 0 iff extract(include_hidden=true) names the hidden card AND carries its rating, marked as
withheld-by-default, while a DEFAULT extract carries neither the rating nor the marker (I6: do not widen the default).
--mutate sets MANUK_HIDDEN_LABELS_MUTATE=off (the fix disabled): the rating vanishes again and the exit is 1."""
import json, os, subprocess, sys
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
mut = "--mutate" in sys.argv
rate = lambda r: f'<div aria-label="Rating: {r}"><i></i></div>'
env = dict(os.environ, **({"MANUK_HIDDEN_LABELS_MUTATE": "off"} if mut else {}))
html = f"""<!doctype html><title>cards</title><body>
<ul><li><p>The Royal Dine</p>{rate('4.02')}</li></ul>
<div style="overflow:hidden;width:200px"><ul aria-hidden="true" style="display:flex"><li style="min-width:300px"><p>Bar Central</p>{rate('3.74')}</li></ul></div>
</body>"""
path = "/tmp/w7a1b_cards.html"
open(path, "w").write(html)
p = subprocess.Popen([os.path.join(ROOT, "target/release/manuk-mcp")], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.DEVNULL, text=True, env=env)
n = 0
def rpc(method, params=None, note=False):
    global n
    m = {"jsonrpc": "2.0", "method": method, "params": params or {}}
    if not note:
        n += 1; m["id"] = n
    p.stdin.write(json.dumps(m) + "\n"); p.stdin.flush()
    while not note:
        r = json.loads(p.stdout.readline())
        if r.get("id") == n: return r
def tool(name, **a):
    r = rpc("tools/call", {"name": name, "arguments": a})["result"]
    return r["content"][0]["text"]
try:
    rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "probe", "version": "0"}})
    rpc("notifications/initialized", note=True)
    tool("navigate", url="file://" + path)
    d = tool("extract", format="text")
    e = tool("extract", format="text", include_hidden=True)
    row = {"hidden_card_named": "Bar Central" in e, "hidden_rating_present": "Bar Central: Rating: 3.74" in e,
           "marked_withheld": "withheld by default" in e,
           "default_leaks": "3.74" in d or "withheld by default" in d, "mutate": mut}
    print(json.dumps(row))
    ok = row["hidden_card_named"] and row["hidden_rating_present"] and row["marked_withheld"] and not row["default_leaks"]
    sys.exit(0 if ok else 1)
finally:
    p.stdin.close()
    try: p.wait(10)
    except subprocess.TimeoutExpired: p.kill()
