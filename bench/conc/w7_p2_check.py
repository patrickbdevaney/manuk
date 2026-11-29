#!/usr/bin/env python3 -I
"""W7.P2 gate: one manuk-mcp walks big page -> big page -> tiny page; PSS after the walk (steady) must be at least
MIN_SAVE_MB below the old-order arm. `--mutate` runs the old order (MANUK_DROP_BEFORE_LOAD=0) as the candidate and
must therefore FAIL. Exit 0 = PASS."""
import os, sys, json, subprocess, threading, time, random, statistics, http.server
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE); sys.path.append(os.path.join(ROOT, "scripts"))
import fixtures
from mcp_readline import readline as _rl
WALK = ["/f/rfc", "/f/w3c", "/f/mdn", "/form"]; MIN_SAVE_MB = 15.0
def pss_mb(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def walk(env_v, base):
    env = dict(os.environ, MANUK_DROP_BEFORE_LOAD=env_v, RUST_LOG="off")
    p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine", "--agent-profile=full"],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True)
    i = [0]
    def rpc(m, params):
        i[0] += 1; p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i[0], "method": m, "params": params}) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(_rl(p))
            if v.get("id") == i[0]: return v
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p2", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    for path in WALK:
        r = rpc("tools/call", {"name": "navigate", "arguments": {"url": base + path}}); time.sleep(0.2)
    txt = "".join(b.get("text", "") for b in r["result"]["content"])
    ok = "Submit" in txt or "form" in txt.lower()
    v = pss_mb(p.pid); p.kill(); return v, ok
def main():
    mutate = "--mutate" in sys.argv
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    new_v = "0" if mutate else "1"
    reps = 3
    old = [walk("0", base) for _ in range(reps)]; new = [walk(new_v, base) for _ in range(reps)]
    o = min(x[0] for x in old); n = max(x[0] for x in new)
    print(f"steady PSS after rfc>w3c>mdn>form: old-order min {o:.1f} MB; candidate ({'MUTANT old order' if mutate else 'drop-first'}) max {n:.1f} MB; need candidate <= old - {MIN_SAVE_MB}")
    print("last page read ok:", all(x[1] for x in old + new))
    ok = n <= o - MIN_SAVE_MB and all(x[1] for x in old + new)
    print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
main()
