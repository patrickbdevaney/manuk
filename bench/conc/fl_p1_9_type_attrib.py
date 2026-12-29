#!/usr/bin/env python3 -I
"""FL.P1.9: where the mix's `type` call (form trace, type "Ada" into Name on /form) spends its wall time, stage by stage.

R runs (fresh manuk-mcp --backend engine each, MANUK_PHASE_TIMING on). Per run: untimed warm-up navigate, then K timed calls, each
navigate /form, observe, type (the call timed), after 3 untimed repeats. Server stages from stderr, disjoint:
  ask_overhead (= call_ask - type_inner - type_pre_call - type_post_call), type_pre_call/type_post_call (the call wrapper),
  type_tree_resolve, type_reach, type_gate, type_snapshot, type_dispatch (split below),
  type_submit, type_settle, type_effect_diff, webmcp_poll (= call_total - call_ask).
type_dispatch is split into the engine's sub-stages: type_focus, type_select_all, type_keys (keydown+keyup), type_beforeinput,
type_input_event, type_input_relayout, type_trailing_events (selectionchange+change), type_final_relayout.
Two arms per run, interleaved: on (default) and off (the switch named by FL_P19_OFF, default MANUK_NO_KEYDOWN_QUIET: the Escape listener counts
again; FL.P1.9.a uses MANUK_NO_QUIET_INPUT, so input/beforeinput/focus/... dispatch even when unheard).
One row per timed call (TSV, chrome_ver first, one column per stage). usage: [R=3] [K=15]. The sum check is scripts/fl_p1_9_gate.py."""
import json, os, re, subprocess, sys, tempfile, threading, time, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE); sys.path.append(os.path.join(ROOT, "scripts"))
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
import fixtures
from mcp_readline import readline as _rl
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
R = int(sys.argv[1]) if len(sys.argv) > 1 else 3; K = int(sys.argv[2]) if len(sys.argv) > 2 else 15
BIN = os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp")
SUB = ["type_focus", "type_select_all", "type_keys", "type_beforeinput", "type_input_event", "type_input_relayout",
       "type_trailing_events", "type_final_relayout"]
TOP = ["ask_overhead", "type_pre_call", "type_post_call", "type_tree_resolve", "type_reach", "type_gate", "type_snapshot", "type_submit",
       "type_settle", "type_effect_diff", "webmcp_poll"]
med = statistics.median
OFF = os.environ.get("FL_P19_OFF", "MANUK_NO_KEYDOWN_QUIET")

def run_once(arm):
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    env = dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1")
    env.pop(OFF, None)
    if arm == "off": env[OFF] = "1"
    p = subprocess.Popen([BIN, "--backend", "engine", "--agent-profile=full"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=errf, env=env, text=True)
    i = [0]
    def rpc(m, params):
        i[0] += 1
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i[0], "method": m, "params": params}) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(_rl(p))
            if v.get("id") == i[0]: return v
    def tool(name, args):
        errf.flush(); pos0 = os.path.getsize(errf.name); t0 = time.perf_counter()
        r = rpc("tools/call", {"name": name, "arguments": args}); ms = (time.perf_counter() - t0) * 1000
        time.sleep(0.03); errf.flush()
        with open(errf.name) as f: f.seek(pos0); lines = f.read().splitlines()
        assert not r["result"].get("isError"), r
        return "\n".join(b.get("text", "") for b in r["result"]["content"]), ms, lines
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p19", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    def stages(lines):
        d = {}
        for l in lines:
            m = re.match(r"phase (\S+) ([\d.]+)", l)
            if m: d[m.group(1)] = d.get(m.group(1), 0) + float(m.group(2))
        for k in ["call_ask", "call_total", "type_inner", "type_dispatch"] + TOP[1:-1]:
            if k not in d: raise SystemExit(f"stage {k} missing from the type call's stderr: {lines}")
        for k in SUB: d.setdefault(k, 0.0)
        d["ask_overhead"] = d["call_ask"] - d["type_inner"] - d["type_pre_call"] - d["type_post_call"]
        d["webmcp_poll"] = d["call_total"] - d["call_ask"]
        return d
    tool("navigate", {"url": base + "/form"})
    out = []
    for k in range(K + 3):
        tool("navigate", {"url": base + "/form"})
        txt, _, _ = tool("observe", {})
        m = re.search(r'\[(h\d+)\] textbox "Name"', txt) or re.search(r'textbox "Name"[^\n]*\[(h\d+)\]', txt)
        if not m: raise SystemExit("no Name textbox in:\n" + txt)
        txt, ms, ln = tool("type", {"handle": m.group(1), "text": "Ada"})
        assert "typed 3 chars" in txt, txt
        if k >= 3: out.append((ms, stages(ln)))
    p.kill(); p.wait()
    return out

COLS = TOP + SUB + ["type_dispatch"]
print("\t".join(["chrome_ver", "arm", "run", "call", "wall"] + COLS))
for r in range(1, R + 1):
    for arm in (("on", "off") if r % 2 else ("off", "on")):
        for n, (ms, d) in enumerate(run_once(arm)):
            print("\t".join([cv, arm, str(r), str(n), f"{ms:.3f}"] + [f"{d[s]:.3f}" for s in COLS]), flush=True)
