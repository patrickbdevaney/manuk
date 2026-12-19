import json, sys, copy
sys.path.insert(0, "/tmp/a7b")
import gz as m
tl = json.load(open("/tmp/a7b/tools.json"))
d = [json.loads(l) for l in open("/tmp/a7b/bodies.jsonl")]
msgs = d[-1]["msgs"]
def mk(tls):
    return [{"type": "function", "function": {"name": t["name"], "description": (t.get("description") or "")[:600], "parameters": t.get("inputSchema") or {"type": "object"}}} for t in tls]
def run(label, tls, msgs=msgs):
    st, b = m.post({"model": m.MODEL, "messages": msgs, "tools": mk(tls), "temperature": 0})
    if st == 200:
        ch = b["choices"][0]["message"]
        print(label, 200, json.dumps({k: ch.get(k) for k in ("content", "tool_calls")})[:200], flush=True)
    else:
        print(label, st, str(b)[:120], flush=True)
which = sys.argv[1:] if __name__ == "__main__" else []
V = {}
V["full"] = tl
t2 = copy.deepcopy(tl)
for t in t2:
    if t["name"] == "fill_form":
        t["inputSchema"]["properties"]["fields"]["items"]["properties"]["value"] = {"type": "string"}
V["fv_string"] = t2
t3 = copy.deepcopy(tl)
for t in t3:
    if t["name"] == "act":
        t["inputSchema"]["properties"]["at"] = {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}}
        t["inputSchema"]["properties"]["steps"]["items"] = {"type": "object", "properties": {"tool": {"type": "string"}}}
V["obj_props"] = t3
V["nodesc"] = [dict(t, description="") for t in tl]
V["act_only"] = [t for t in tl if t["name"] in ("act", "navigate", "observe", "extract")]
def _main():
  for w in which:
    run(w, V[w] or [])
