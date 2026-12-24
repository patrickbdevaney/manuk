#!/usr/bin/env python3 -I
"""FL.P1.2.b.a: where the mix's p50 call (a `walk` click on a script-bearing page, ~12 ms) spends its wall time, stage by stage.

R runs (fresh manuk-mcp --backend engine each, MANUK_PHASE_TIMING + MANUK_ACT_TRACE on). Per run: untimed warm-up navigates (/form, /late,
as the mix runs those traces first), then K timed walks: navigate /p/1, observe, act click Next (CLICK1, the page-1 -> page-2 click),
observe, act click Next (CLICK2). The fixture pages are bench/conc/fixtures.py's (each carries an inline <script>).
Per timed click: client wall ms, and the server's directly-timed stages from stderr, disjoint and in order:
  ask_overhead (= call_ask - act_pre_receipts - act_inner - act_post_receipts: the tool dispatch outside act()),
  act_pre_receipts, tree+resolve, snapshot, dispatch (verify_landing + the click), settle, effect-diff, tail (ACT cumulative deltas),
  act_post_receipts, webmcp_poll (= call_total - call_ask).
The check, per run, on p50s: |wall - (sum(named) + NOOP_FLOOR)| <= 1 ms; NOOP_FLOOR = the bare round trip (W7.P1.b: 0.08-0.10 ms).
Exit 1 on a failed check. --mutate=<stage> drops that stage from the sum (the red case). usage: [R=3] [K=15] [--mutate=stage]
Rows (TSV, chrome_ver first) go to stdout."""
import json, os, re, subprocess, sys, tempfile, threading, time, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE); sys.path.append(os.path.join(ROOT, "scripts"))
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
import fixtures
from mcp_readline import readline as _rl
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3; K = int(pos[1]) if len(pos) > 1 else 15
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
NOOP_FLOOR = 0.10; TOL = 1.0
ACT_ORDER = ["tree+resolve", "snapshot", "dispatch", "settle", "effect-diff", "tail"]
# FL.P1.2.b.a.a: `dispatch` split into directly-timed sub-stages (held phase lines, written after its clock is read).
# The click's load is act_backend_click = act_pre_click + act_click_event + act_click_settle + the navigation
# (fetch_join_total, pre_load, load_async, finish_loading, service_websockets, nav_rest = build_loaded_total - the last four).
DISPATCH_SUB = ["act_verify_landing", "act_pre_click", "act_click_event", "act_click_settle", "fetch_join_total",
                "pre_load", "load_async", "finish_loading", "service_websockets"]
NAMED = (["ask_overhead", "act_pre_receipts"] + [a for a in ACT_ORDER if a != "dispatch"] + DISPATCH_SUB
         + ["act_post_receipts", "webmcp_poll"])
med = statistics.median

def run_once():
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    env = dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1", MANUK_ACT_TRACE="1")
    p = subprocess.Popen([os.environ.get("MANUK_MCP_BIN", f"{ROOT}/target/release/manuk-mcp"), "--backend", "engine", "--agent-profile=full"],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errf, env=env, text=True)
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
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1bba", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    def handle(txt):
        for l in txt.splitlines():
            if 'link "Next"' in l:
                m = re.search(r"\[(h\d+)\]", l)
                if m: return m.group(1)
        raise SystemExit("no Next link in:\n" + txt)
    def stages(lines):
        d = {}; last = 0.0
        for l in lines:
            m = re.match(r"phase (\S+) ([\d.]+)", l)
            if m: d[m.group(1)] = d.get(m.group(1), 0) + float(m.group(2))
            m = re.match(r"ACT (\S+) \+([\d.]+)ms", l)
            if m: d[m.group(1)] = float(m.group(2)) - last; last = float(m.group(2))
        for k in ("call_ask", "call_total", "act_inner", "act_pre_receipts", "act_post_receipts"):
            if k not in d: raise SystemExit(f"stage {k} missing from the click's stderr: {lines}")
        for k in ACT_ORDER:
            if k not in d: raise SystemExit(f"ACT stage {k} missing: {lines}")
        for k in DISPATCH_SUB: d.setdefault(k, 0.0)
        d["ask_overhead"] = d["call_ask"] - d["act_pre_receipts"] - d["act_inner"] - d["act_post_receipts"]
        d["webmcp_poll"] = d["call_total"] - d["call_ask"]
        return d
    for w in ("/form", "/late", "/p/1"): tool("navigate", {"url": base + w})
    out = {"click1": [], "click2": []}
    for k in range(K + 3):
        tool("navigate", {"url": base + "/p/1"})
        txt, _, _ = tool("observe", {})
        for name in ("click1", "click2"):
            txt, ms, ln = tool("act", {"handle": handle(txt), "action": "click"})
            if k >= 3: out[name].append((ms, stages(ln)))
            if name == "click1":
                txt, _, _ = tool("observe", {})
    p.kill(); p.wait()
    return out

print("chrome_ver\trun\tcall\tstage\tp50_ms")
ok = True
for r in range(1, R + 1):
    out = run_once()
    for name, calls in out.items():
        wall = med(c[0] for c in calls)
        row = {s: med(c[1][s] for c in calls) for s in NAMED}
        for s in NAMED: print(f"{cv}\t{r}\t{name}\t{s}\t{row[s]:.3f}")
        named = [s for s in NAMED if s != mut]
        named_all = named
        tot = sum(row[s] for s in named) + NOOP_FLOOR
        res = wall - tot
        worst = max(abs(c[0] - (sum(c[1][s] for s in named) + NOOP_FLOOR)) for c in calls)
        dsp = med(c[1]["dispatch"] for c in calls)
        sub = sum(row[x] for x in DISPATCH_SUB if x != mut)
        dres = med(c[1]["dispatch"] - sum(c[1][x] for x in DISPATCH_SUB if x != mut) for c in calls)
        print(f"{cv}\t{r}\t{name}\tdispatch_p50\t{dsp:.3f}")
        print(f"{cv}\t{r}\t{name}\tdispatch_subsum\t{sub:.3f}")
        print(f"{cv}\t{r}\t{name}\tdispatch_residual_p50\t{dres:.3f}")
        if abs(dres) > 0.5: ok = False
        print(f"{cv}\t{r}\t{name}\twall_p50\t{wall:.3f}")
        print(f"{cv}\t{r}\t{name}\tsum_named+floor\t{tot:.3f}")
        print(f"{cv}\t{r}\t{name}\tresidual_p50\t{res:.3f}")
        print(f"{cv}\t{r}\t{name}\tworst_single_call_residual\t{worst:.3f}")
        if abs(res) > TOL: ok = False
print(f"{cv}\tcheck\t-\t{'PASS' if ok else 'FAIL'}\tTOL={TOL}ms mutate={mut}")
sys.exit(0 if ok else 1)
