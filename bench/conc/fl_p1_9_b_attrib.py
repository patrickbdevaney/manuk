#!/usr/bin/env python3 -I
"""FL.P1.9.b: the two costs of the mix's `type` call that lie outside the session's own stages, split into sub-stages:
  ask_overhead (= call_ask - type_inner - type_pre_call - type_post_call) into ask_queue_busy, ask_queue_wake, ask_hub_pre,
  ask_phase_flush, ask_call_rest (Session::call minus pre/inner/post/flush), ask_hub_post, ask_reply_wake;
  webmcp_poll (= call_total - call_ask) into poll_queue_busy, poll_queue_wake, poll_hub_pre, poll_settle, poll_list_read (the tool list itself), poll_call_rest
  (Session::call minus those two), poll_hub_post, poll_reply_wake.
The stages come from contiguous stamps in mcp/src/server.rs (MANUK_PHASE_TIMING); the parents are timed by their own outer clock.
R runs (fresh manuk-mcp --backend engine each), per run an untimed warm-up and 3 untimed repeats, then K timed calls, each
navigate /form, observe, type (timed). One row per timed call (TSV, chrome_ver first). usage: [R=3] [K=15]; FL_P19B_THINK_MS
(default 30) is the pause after each call, MANUK_SPARE_REALM=0 is passed through to the server.
The sum check is scripts/fl_p1_9_b_gate.py."""
import json, os, re, subprocess, sys, tempfile, threading, time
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
THINK = float(os.environ.get("FL_P19B_THINK_MS", "30")) / 1000  # the pause between tool calls
ASK = ["ask_queue_busy", "ask_queue_wake", "ask_hub_pre", "ask_phase_flush", "ask_call_rest", "ask_hub_post", "ask_reply_wake"]
POLL = ["poll_queue_busy", "poll_queue_wake", "poll_hub_pre", "poll_settle", "poll_list_read", "poll_call_rest", "poll_hub_post", "poll_reply_wake"]
COLS = ["ask_overhead"] + ASK + ["webmcp_poll"] + POLL

def run_once():
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    env = dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1")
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
        time.sleep(THINK); errf.flush()
        with open(errf.name) as f: f.seek(pos0); lines = f.read().splitlines()
        assert not r["result"].get("isError"), r
        return "\n".join(b.get("text", "") for b in r["result"]["content"]), ms, lines
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p19b", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    def stages(lines):
        d = {}
        for l in lines:
            m = re.match(r"phase (\S+) ([\d.]+)", l)
            if m: d[m.group(1)] = d.get(m.group(1), 0) + float(m.group(2))
        need = ["call_ask", "call_total", "type_inner", "type_pre_call", "type_post_call", "type_phase_flush", "ask_session_call"]
        need += [s for s in ASK if s not in ("ask_phase_flush", "ask_call_rest")]
        need += ["poll_queue_busy", "poll_queue_wake", "poll_hub_pre", "poll_session_call", "poll_hub_post", "poll_reply_wake"]
        for k in need:
            if k not in d: raise SystemExit(f"stage {k} missing from the type call's stderr: {lines}")
        own = d["type_inner"] + d["type_pre_call"] + d["type_post_call"]
        d["ask_overhead"] = d["call_ask"] - own
        d["ask_phase_flush"] = d["type_phase_flush"]
        d["ask_call_rest"] = d["ask_session_call"] - own - d["type_phase_flush"]
        d["webmcp_poll"] = d["call_total"] - d["call_ask"]
        # absent lines = the poll answered "unchanged" without listing.
        d["poll_settle"] = d.get("webmcp_settle", 0.0)
        d["poll_list_read"] = d.get("webmcp_list_read", 0.0)
        d["poll_call_rest"] = d["poll_session_call"] - d["poll_settle"] - d["poll_list_read"]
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
    p.kill(); p.wait(); os.unlink(errf.name)
    return out

print("\t".join(["chrome_ver", "load1", "run", "call", "wall"] + COLS))
for r in range(1, R + 1):
    for n, (ms, d) in enumerate(run_once()):
        print("\t".join([cv, f"{os.getloadavg()[0]:.1f}", str(r), str(n), f"{ms:.3f}"] + [f"{d[s]:.3f}" for s in COLS]), flush=True)
