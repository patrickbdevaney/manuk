#!/usr/bin/env python3 -I
"""FL.P1.11: paired A/B of the lazily built rect map, one manuk-mcp binary, arms interleaved
(`on` = as shipped, `off` = MANUK_NO_LAZY_RECTS=1, the old eager build).

Fixtures: `heavy` (bench/conc/fixtures.py, unchanged: 1500 rows, a click handler that reads no geometry),
`heavylisten` (the same page plus document-level mouseover/mousedown listeners that read none, so the hover
and press path dispatch), and `walk` (the small page, expected unchanged).
Per click: act_click_event and its hover/press/activation sub-stages from MANUK_PHASE_TIMING.
Gate (the node's "act_click_event sub-stage drop"), on `heavylisten`: click_hover_events and click_pointer_pair each
drop >= 0.3 ms (median of run p50s) with disjoint run bands. The whole act_click_event is printed, not gated: its
activation stage is tens of ms on these pages and its run-to-run spread is larger than the saving.
--mutate=drop (off arm run without the switch) and --mutate=pin must go red.
usage: fl_p1_11_lazy_rects_ab.py [R=3] [K=15] [--mutate=drop|pin]; rows (TSV, chrome_ver first) on stdout."""
import json, os, re, statistics, subprocess, sys, tempfile, threading, time
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE); sys.path.append(os.path.join(ROOT, "scripts"))
cv = os.environ.get("MANUK_CHROME_PIN")
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
if mut == "pin": cv = None
if not cv: sys.exit("FAIL: MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
import fixtures
from mcp_readline import readline as _rl
med = statistics.median
fixtures.PAGES["/heavylisten"] = fixtures.heavy().replace("<script>", "<script>document.addEventListener('mouseover',function(e){});"
                                                          "document.addEventListener('mousedown',function(e){});", 1)
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3; K = int(pos[1]) if len(pos) > 1 else 15
CASES = {"heavy": ("/heavy", "button", "Pick 7", "PICKED-7"),
         "heavylisten": ("/heavylisten", "button", "Pick 7", "PICKED-7"),
         "walk": ("/p/1", "link", "Next", "Page 2")}
STAGES = ["act_click_event", "click_hover_events", "click_pointer_pair", "click_activation_event"]
GATED = ["click_hover_events", "click_pointer_pair"]

def run_once(off):
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    env = dict(os.environ, RUST_LOG="off", MANUK_PHASE_TIMING="1")
    env.pop("MANUK_NO_LAZY_RECTS", None)
    if off and mut != "drop": env["MANUK_NO_LAZY_RECTS"] = "1"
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
        errf.flush(); pos0 = os.path.getsize(errf.name)
        r = rpc("tools/call", {"name": name, "arguments": args}); time.sleep(0.03); errf.flush()
        with open(errf.name) as f: f.seek(pos0); lines = f.read().splitlines()
        assert not r["result"].get("isError"), r
        return "\n".join(b.get("text", "") for b in r["result"]["content"]), lines
    rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p111", "version": "0"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    out = {}
    for case, (path, role, label, want) in CASES.items():
        calls = []
        for k in range(K + 2):
            tool("navigate", {"url": base + path})
            txt, _ = tool("observe", {})
            m = next((m for l in txt.splitlines() if f'{role} "{label}"' in l for m in [re.search(r"\[(h\d+)\]", l)] if m), None)
            if not m: sys.exit(f"FAIL: no {role} {label!r} on {path}:\n{txt[:600]}")
            txt, lines = tool("act", {"handle": m.group(1), "action": "click"})
            after = txt + tool("observe", {})[0]
            if want not in after: sys.exit(f"FAIL: the click on {path} did not reach {want!r}")
            d = {}
            for l in lines:
                mm = re.match(r"phase (\S+) ([\d.]+)", l)
                if mm: d[mm.group(1)] = d.get(mm.group(1), 0) + float(mm.group(2))
            if "act_click_event" not in d: sys.exit(f"FAIL: no act_click_event line for {path}")
            if k >= 2: calls.append(d)
        out[case] = {s: med(c.get(s, 0.0) for c in calls) for s in STAGES}
    p.kill(); p.wait()
    return out

runs = {"on": [], "off": []}
print("chrome_ver\trun\tarm\tcase\tstage\tp50_ms\tload1", flush=True)
for r in range(1, R + 1):
    for arm in (("on", "off") if r % 2 else ("off", "on")):
        out = run_once(arm == "off"); runs[arm].append(out)
        for case, st in out.items():
            for s, v in st.items(): print(f"{cv}\t{r}\t{arm}\t{case}\t{s}\t{v:.3f}\t{os.getloadavg()[0]:.0f}", flush=True)
bad = []
for case in CASES:
    for stage in STAGES:
        on = [x[case][stage] for x in runs["on"]]; off = [x[case][stage] for x in runs["off"]]
        drop = med(off) - med(on)
        print(f"# {case} {stage}: on {med(on):.3f} [{min(on):.3f}-{max(on):.3f}] off {med(off):.3f} [{min(off):.3f}-{max(off):.3f}] drop {drop:.3f}", file=sys.stderr)
        if case == "heavylisten" and stage in GATED and not (drop >= 0.3 and max(on) < min(off)):
            bad.append(f"{case} {stage}: drop {drop:.3f} ms")
if bad: sys.exit("FAIL: " + "; ".join(bad))
print(f"PASS (heavylisten {' and '.join(GATED)} drop >= 0.3 ms each, bands disjoint, chrome_ver {cv})", file=sys.stderr)
