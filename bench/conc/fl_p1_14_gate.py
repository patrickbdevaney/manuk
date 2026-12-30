#!/usr/bin/env python3 -I
"""FL.P1.14 gate: per-agent peak PSS on /heavy at N=5, lazy inline-handler compile ON vs MANUK_LAZY_HANDLERS=eager,
interleaved, plus a digest of every observation text (nav, click, snapshots, observe full/diff over the form/walk/late/heavy traces).
usage: fl_p1_14_gate.py [R=3] [--mutate]   MANUK_MCP_BIN=<release -p manuk-mcp>
PASS (exit 0) iff mean(eager) - mean(lazy) >= 1.0 MB AND max(lazy) < min(eager) AND the digest is the same in both arms.
--mutate runs the "lazy" arm eager too: the red case (gap ~0)."""
import hashlib, os, statistics, sys, threading, time, types
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.append(HERE)  # append: bench/conc/bisect.py shadows the stdlib
import harness, fixtures

cv = harness.pin()
mut = "--mutate" in sys.argv
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3
N = 5
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"
CMD = [harness.mcp_bin(), "--backend", "engine", "--agent-profile=full"]


def arm_env(arm):
    return {"MANUK_LAZY_HANDLERS": "eager" if arm == "eager" or mut else "lazy"}


class Rec:
    """harness.Stdio that keeps every tool result text, for the digest."""
    def __init__(self, c): self.c, self.texts = c, []
    def tool(self, name, args):
        t, err = self.c.tool(name, args); self.texts.append(f"{name} {err} {t}")
        return t, err


def agent(cli, i):
    a = harness.Agent(types.SimpleNamespace(surface="manuk", shared_proc=None), i, base, None, [])
    a.cli = cli
    return a


def cell(arm):
    cl = []
    try:
        for i in range(N):
            c = harness.Stdio(CMD, arm_env(arm)); c.hello(); cl.append(c)
        peak = [0] * N; stop = threading.Event(); failed = []
        def watch():
            while not stop.is_set():
                for i, c in enumerate(cl): peak[i] = max(peak[i], harness.pss_kb(c.p.pid))
                time.sleep(0.001)
        def run(i):
            try:
                if not agent(cl[i], i).run_trace(fixtures.TRACES["heavy"]): failed.append(i)
            except Exception as e: failed.append(f"{i}: {e}")
        w = threading.Thread(target=watch); w.start()
        ts = [threading.Thread(target=run, args=(i,)) for i in range(N)]
        for t in ts: t.start()
        for t in ts: t.join()
        time.sleep(0.2); stop.set(); w.join()
        if failed: sys.exit(f"heavy trace failed in arm {arm}: {failed}")
        return sum(peak) / N / 1024
    finally:
        for c in cl: c.close()


def digest(arm):
    h = hashlib.sha256(); n = 0
    for name in ("form", "walk", "late", "heavy"):
        c = harness.Stdio(CMD, arm_env(arm)); c.hello(); r = Rec(c)
        try:
            if not agent(r, 0).run_trace(fixtures.TRACES[name]): sys.exit(f"{name} trace failed in arm {arm}")
            r.tool("observe", {}); r.tool("observe", {"mode": "diff"})
            r.tool("navigate", {"url": base + "/heavy"}); r.tool("observe", {"mode": "diff"})
            r.tool("observe", {"mode": "interactive"})
        finally: c.close()
        for t in r.texts: h.update(t.replace(base, "BASE").encode()); n += 1
    return h.hexdigest()[:16], n


dig = {a: digest(a) for a in ("lazy", "eager")}
print("chrome_ver\trep\tarm\tpeak_pss_mb_per_agent_n5")
res = {"lazy": [], "eager": []}
for r in range(R):
    for arm in (("lazy", "eager") if r % 2 == 0 else ("eager", "lazy")):
        v = cell(arm); res[arm].append(v)
        print(f"{cv}\t{r+1}\t{arm}{'(mutant)' if arm == 'lazy' and mut else ''}\t{v:.2f}", flush=True)
band = lambda v: f"{statistics.mean(v):.2f} [{min(v):.2f}-{max(v):.2f}]"
for k in res: print(f"{cv}\tsummary\t{k}\t{band(res[k])} MB")
gap = statistics.mean(res["eager"]) - statistics.mean(res["lazy"])
disjoint = max(res["lazy"]) < min(res["eager"])
same = dig["lazy"] == dig["eager"]
ok = gap >= 1.0 and disjoint and same
print(f"{cv}\tdigest\tlazy={dig['lazy'][0]} ({dig['lazy'][1]} results)\teager={dig['eager'][0]}\tequal={same}")
print(f"{cv}\tgap_mb\t{gap:.2f}\tdisjoint={disjoint}\t{'PASS' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
