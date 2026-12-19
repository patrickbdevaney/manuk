import json, sys, copy, collections
sys.path.insert(0, "/tmp/a7b")
import gz as m
from variants import tl, msgs, mk
def cleaned(tls, dlen=120):
    out = copy.deepcopy(tls)
    def fix(s):
        if isinstance(s, dict):
            s.pop("enum", None) if False else None
            if s.get("required") == []: del s["required"]
            if s.get("type") == "object" and "properties" not in s: s["properties"] = {}
            for k in list(s): fix(s[k])
        elif isinstance(s, list):
            for x in s: fix(x)
    for t in out:
        fix(t["inputSchema"]); t["description"] = (t.get("description") or "")[:dlen]
    return out
variants = {"full": tl, "cleaned": cleaned(tl), "nodesc_fill": [dict(t, description="") for t in tl]}
N = int(sys.argv[1]); names = sys.argv[2:] or list(variants)
for name in names:
    res = collections.Counter(); detail = []
    for i in range(N):
        st, b = m.post({"model": m.MODEL, "messages": msgs, "tools": mk(variants[name]), "temperature": 0})
        if st == 200:
            ch = b["choices"][0]["message"]
            r = "call:" + ch["tool_calls"][0]["function"]["name"] if ch.get("tool_calls") else "nocall"
        else:
            r = str(st)
        res[r] += 1; detail.append(r)
    print(name, dict(res), flush=True)
