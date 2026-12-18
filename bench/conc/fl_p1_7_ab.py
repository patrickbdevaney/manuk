#!/usr/bin/env python3 -I
"""FL.P1.7 gate: per-agent r-x+r-- PSS of the manuk-mcp binary (engine-proc-full, N=5, /heavy navigated twice then observe),
text trim on vs MANUK_TEXT_TRIM=0, same binary, interleaved, R reps (run: python3 -I). PASS iff bands disjoint AND off.min - on.max >= 1.0 MB.
--mutate runs "on" with MANUK_TEXT_TRIM=0 (the red case: the original link behaviour). usage: fl_p1_7_ab.py [R=3] [--mutate]
"""
import os, sys, time, threading, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.append(HERE); sys.path.append(os.path.join(HERE, "w7_p2_tools"))
import harness, fixtures, smaps_by_mapping as sm
cv = harness.pin()
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]; R = int(pos[0]) if pos else 3
mut = "--mutate" in sys.argv
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]
def filepss(pid):
    return sum(r["pss"] for r in sm.parse(pid) if r["name"].endswith("manuk-mcp") and r["perm"] in ("r-xp", "r--p")) / 1024
def cell(arm):
    env = {"MANUK_TEXT_TRIM": "0"} if arm == "off" or (arm == "on" and mut) else {}
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio(CMD, env); c.hello(); cl.append(c)
            for _ in range(2):
                text, err = c.tool("navigate", {"url": base + "/heavy"})
                if err: sys.exit(f"navigate failed: {text}")
            c.tool("observe", {})
        time.sleep(0.5)
        return sum(filepss(c.p.pid) for c in cl) / 5
    finally:
        for c in cl: c.close()
res = {"on": [], "off": []}
print("chrome_ver\trep\tarm\tfile_text_rodata_pss_mb_per_agent_n5")
for r in range(R * 2):
    for arm in (("on", "off") if r % 2 == 0 else ("off", "on")):
        v = cell(arm); res[arm].append(v)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'on' and mut else ''}\t{v:.2f}", flush=True)
band = lambda v: f"{statistics.mean(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
gap = min(res["off"]) - max(res["on"])
for k in res: print(f"{cv}\tsummary\t{k}\t{band(res[k])} MB")
ok = gap >= 1.0
print(f"{cv}\tgap_mb\t{gap:.2f}\t{'PASS' if ok else 'FAIL'}"); sys.exit(0 if ok else 1)
