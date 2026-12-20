#!/usr/bin/env python3 -I
"""FL.P1.7.a gate: per-agent r-x+r-- PSS of manuk-mcp (engine-proc-full, N=5, /heavy navigated twice then observe), ORDERED link
(hot functions contiguous) vs the CONTROL link of the same source, interleaved, R reps (run: python3 -I). PASS iff bands disjoint
AND control.min - ordered.max >= 1.0 MB. --mutate runs the "ordered" arm with the control binary (the red case).
usage: fl_p1_7_a_ab.py CONTROL_BIN ORDERED_BIN [R=3] [--mutate]
"""
import os, sys, time, threading, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.append(HERE); sys.path.append(os.path.join(HERE, "w7_p2_tools"))
import harness, fixtures, smaps_by_mapping as sm
cv = harness.pin()
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
ctl, ordd = os.path.realpath(pos[0]), os.path.realpath(pos[1]); R = int(pos[2]) if len(pos) > 2 else 3
mut = "--mutate" in sys.argv
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
def filepss(pid, exe):
    return sum(r["pss"] for r in sm.parse(pid) if os.path.realpath(r["name"].split(" (deleted)")[0]) == exe and r["perm"] in ("r-xp", "r--p")) / 1024
def cell(arm):
    exe = ctl if (arm == "ctl" or mut) else ordd
    cl = []
    try:
        for i in range(5):
            c = harness.Stdio([exe, "--backend", "engine", "--agent-profile=full"]); c.hello(); cl.append(c)
            for _ in range(2):
                text, err = c.tool("navigate", {"url": base + "/heavy"})
                if err: sys.exit(f"navigate failed: {text}")
            c.tool("observe", {})
        time.sleep(0.5)
        v = sum(filepss(c.p.pid, exe) for c in cl) / 5
        if v == 0: sys.exit("no mappings matched the binary")
        return v
    finally:
        for c in cl: c.close()
res = {"ord": [], "ctl": []}
print("chrome_ver\trep\tarm\tfile_text_rodata_pss_mb_per_agent_n5")
for r in range(R * 2):
    for arm in (("ord", "ctl") if r % 2 == 0 else ("ctl", "ord")):
        v = cell(arm); res[arm].append(v)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'ord' and mut else ''}\t{v:.2f}", flush=True)
band = lambda v: f"{statistics.mean(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
gap = min(res["ctl"]) - max(res["ord"])
for k in res: print(f"{cv}\tsummary\t{k}\t{band(res[k])} MB")
ok = gap >= 1.0
print(f"{cv}\tgap_mb\t{gap:.2f}\t{'PASS' if ok else 'FAIL'}"); sys.exit(0 if ok else 1)
