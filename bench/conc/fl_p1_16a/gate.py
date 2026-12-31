#!/usr/bin/env python3
"""FL.P1.16.a gate: the 'layout boxes' holder at the /heavy peak, pre-change binary vs new, and the same observation texts.
usage: gate.py BASE_DIR NEW_DIR BASE_BIN NEW_BIN      (the DIRs are bench/conc/fl_p1_12/run.py captures of the two BINs)
PASS (exit 0) iff the largest NEW run is >= 0.5 MB (MiB, as report.py prints) below the smallest BASE run, and the digest of
every observation text over the form/walk/late/heavy traces is equal. Red: pass the pre-change dir and binary twice."""
import hashlib, os, subprocess, sys, threading, types
HERE = os.path.dirname(os.path.abspath(__file__)); CONC = os.path.dirname(HERE); sys.path.append(CONC)
import harness, fixtures
base_dir, new_dir, base_bin, new_bin = (os.path.abspath(a) for a in sys.argv[1:5])
cv = harness.pin()


def holder(d):
    p = subprocess.run([sys.executable, "-I", os.path.join(CONC, "fl_p1_12", "report.py"), d], capture_output=True, text=True)
    if p.returncode: sys.exit(f"report.py failed on {d}:\n{p.stdout}{p.stderr}")
    per_run = []
    # report.py prints a mean [min-max] band per holder, to 0.01 MB
    for l in p.stdout.splitlines():
        if l.startswith("| layout boxes |"):
            lo, hi = l.split("|")[2].split("[")[1].split("]")[0].split("-")
            per_run = [float(lo), float(hi)]
    return per_run or sys.exit(f"no 'layout boxes' row for {d}")


srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_address[1]}"


class Rec:
    def __init__(self, c): self.c, self.texts = c, []
    def tool(self, name, args):
        t, err = self.c.tool(name, args); self.texts.append(f"{name} {err} {t}")
        return t, err


def digest(binary):
    h = hashlib.sha256(); n = 0
    for name in ("form", "walk", "late", "heavy"):
        c = harness.Stdio([binary, "--backend", "engine", "--agent-profile=full"], {}); c.hello(); r = Rec(c)
        try:
            a = harness.Agent(types.SimpleNamespace(surface="manuk", shared_proc=None), 0, base, None, []); a.cli = r
            if not a.run_trace(fixtures.TRACES[name]): sys.exit(f"{name} trace failed with {binary}")
            r.tool("observe", {}); r.tool("observe", {"mode": "diff"})
            r.tool("navigate", {"url": base + "/heavy"}); r.tool("observe", {"mode": "diff"})
            r.tool("observe", {"mode": "interactive"})
        finally: c.close()
        for t in r.texts: h.update(t.replace(base, "BASE").encode()); n += 1
    return h.hexdigest()[:16], n


b, n = holder(base_dir), holder(new_dir)
gap = b[0] - n[1]
db, dn = digest(base_bin), digest(new_bin)
ok = gap >= 0.5 - 1e-9 and db == dn
print(f"{cv}\tlayout_boxes_mb\tbase={b[0]:.2f}-{b[1]:.2f}\tnew={n[0]:.2f}-{n[1]:.2f}\tgap={gap:.2f}")
print(f"{cv}\tdigest\tbase={db[0]} ({db[1]} results)\tnew={dn[0]} ({dn[1]} results)\tequal={db == dn}")
print("PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
