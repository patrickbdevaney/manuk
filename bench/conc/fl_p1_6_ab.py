#!/usr/bin/env python3 -I
"""FL.P1.6 gate: PSS per agent (engine-proc-full, N=5) on the /heavy fixture, net workers capped (default 2) vs MANUK_NET_WORKERS=0
(every box allocates its extension = the old footprint), same binary, interleaved, R reps (alternating order).
PASS iff the ext-on band (min-max of R means) is disjoint from the off band AND off.min - on.max >= 1.5 MB.
--mutate runs the "on" arm with MANUK_NET_WORKERS=0 as well (the red case). usage: fl_p1_6_ab.py [R=3] [--mutate]
Rows: chrome_ver first."""
import os, sys, time, threading, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import harness, fixtures
cv = harness.pin()
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]; R = int(pos[0]) if pos else 3
mut = "--mutate" in sys.argv
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]
def pss(pid):
    for l in open(f"/proc/{pid}/smaps_rollup"):
        if l.startswith("Pss:"): return int(l.split()[1]) / 1024
def cell(arm):
    env = {"MANUK_NET_WORKERS": "0"} if arm == "off" or (arm == "on" and mut) else {"MANUK_NET_WORKERS": "2"}
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio(CMD, env); c.hello(); cl.append(c)
            text, err = c.tool("navigate", {"url": base + "/heavy"})
            if err: sys.exit(f"navigate failed: {text}")
        time.sleep(0.5)
        return sum(pss(c.p.pid) for c in cl) / 5
    finally:
        for c in cl: c.close()
res = {"on": [], "off": []}
print("chrome_ver\trep\tarm\tpss_mb_per_agent_n5_heavy")
for r in range(R * 2):
    for arm in (("on", "off") if r % 2 == 0 else ("off", "on")):
        v = cell(arm); res[arm].append(v)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'on' and mut else ''}\t{v:.2f}", flush=True)
band = lambda v: f"{statistics.mean(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
gap = min(res["off"]) - max(res["on"])
for k in res: print(f"{cv}\tsummary\t{k}\t{band(res[k])} MB")
ok = gap >= 1.5
print(f"{cv}\tgap_mb\t{gap:.2f}\t{'PASS' if ok else 'FAIL'}"); sys.exit(0 if ok else 1)
