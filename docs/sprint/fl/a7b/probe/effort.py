import json, sys, collections
sys.path.insert(0, "/tmp/a7b")
import gz as m
from variants import tl, msgs, mk
N = int(sys.argv[1])
for extra in [{"reasoning_effort": "low"}, {"reasoning_effort": "medium"}, {"reasoning_effort": "high"}]:
    res = collections.Counter(); ex = None
    for i in range(N):
        st, b = m.post({"model": m.MODEL, "messages": msgs, "tools": mk(tl), "temperature": 0, **extra})
        if st == 200:
            ch = b["choices"][0]["message"]
            r = "call:" + ch["tool_calls"][0]["function"]["name"] if ch.get("tool_calls") else "nocall"
            ex = ex or {k: (str(v)[:160]) for k, v in ch.items() if k != "tool_calls"}
        else:
            r = str(st)
        res[r] += 1
    print(extra, dict(res), ex, flush=True)
