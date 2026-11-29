#!/usr/bin/env python3 -I
"""W7.P1: per-call stage attribution for the engine arm. Runs the W7.A0 traces against manuk-mcp --backend engine with
MANUK_PHASE_TIMING/ACT_TRACE/BUILD_TRACE on, reads the stderr stage lines emitted during each call, and prints one row
per (trace, call): wall ms (client-side), the stage ms, and the unattributed remainder (IPC + serialisation + parse + render)."""
import os, sys, json, subprocess, tempfile, time, re, threading
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, "scripts"))
import fixtures
from mcp_readline import readline as _rl
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
errf = tempfile.NamedTemporaryFile("w+", delete=False)
env = dict(os.environ, RUST_LOG=os.environ.get("RUST_LOG", "off"), MANUK_PHASE_TIMING="1", MANUK_ACT_TRACE="1", MANUK_BUILD_TRACE="1")
p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine", "--agent-profile=full"],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errf, env=env, text=True)
i = 0
def rpc(m, params):
    global i; i += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": params}) + "\n"); p.stdin.flush()
    while True:
        v = json.loads(_rl(p))
        if v.get("id") == i: return v
def tool(name, args):
    errf.flush(); pos = os.path.getsize(errf.name); t0 = time.time()
    r = rpc("tools/call", {"name": name, "arguments": args}); ms = (time.time() - t0) * 1000; time.sleep(0.02)
    with open(errf.name) as f: f.seek(pos); lines = f.read().splitlines()
    txt = "\n".join(b.get("text", "") for b in r["result"]["content"])
    return txt, ms, lines
rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1", "version": "0"}})
p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
def stages(lines):
    d = {}
    for l in lines:
        m = re.match(r"phase (\S+) ([\d.]+)", l)
        if m: d[m.group(1)] = d.get(m.group(1), 0) + float(m.group(2))
        m = re.search(r"load phase done.*phase=(\S+) ms=(\d+)", l) or re.search(r"phase=(\S+) ms=(\d+) gave_up", l)
        if m: d["L:"+m.group(1)] = d.get("L:"+m.group(1), 0) + float(m.group(2))
        m = re.match(r"BUILDS (\S+) trees=(\d+) cascades=(\d+) layouts=(\d+)", l)
        if m: d["builds"] = f"t{m.group(2)}c{m.group(3)}l{m.group(4)}"
    return d
def handle(txt, role, label):
    for l in txt.splitlines():
        if f'{role} "{label}"' in l:
            m = re.search(r"\[(h\d+)\]", l)
            if m: return m.group(1)
plan = [("form", "/form", None), ("late", "/late", None), ("walk", "/p/1", None), ("heavy", "/heavy", None), ("rfc", "/f/rfc", None), ("w3c", "/f/w3c", None), ("mdn", "/f/mdn", None)]
reps = int(sys.argv[1]) if len(sys.argv) > 1 else 3
print("trace\tcall\twall_ms\tbuilds\tstages(ms)\tunattributed_ms")
for rep in range(reps):
    for name, path, _ in plan:
        txt, ms, ln = tool("navigate", {"url": base + path}); st = stages(ln)
        att = sum(v for k, v in st.items() if k in ("b_navigate_total", "settled", "tree_seed_snapshot"))
        print(f"{name}\tnav\t{ms:.1f}\t{st.pop('builds','-')}\t{json.dumps({k: round(v,1) for k,v in st.items()})}\t{ms-att:.1f}")
        txt, ms, ln = tool("observe", {}); st = stages(ln)
        print(f"{name}\tsnap\t{ms:.1f}\t{st.pop('builds','-')}\t{json.dumps({k: round(v,1) for k,v in st.items()})}\t-")
        if name in ("form", "late", "heavy"):
            lab = {"form": ("button", "Submit"), "late": ("button", "Go"), "heavy": ("button", "Pick 1337")}[name]
            h = handle(txt, *lab) or handle(tool("find", {"query": lab[1]})[0], *lab)
            if h:
                txt, ms, ln = tool("act", {"handle": h, "action": "click"}); st = stages(ln)
                acts = [l for l in ln if l.startswith("ACT ")]
                print(f"{name}\tclick\t{ms:.1f}\t{st.pop('builds','-')}\t{json.dumps({k: round(v,1) for k,v in st.items()})} {' | '.join(acts)}\t-")
p.kill()
