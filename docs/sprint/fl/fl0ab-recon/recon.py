#!/usr/bin/env python3 -I
"""FL.0.a.b.a: reconcile the /heavy (42 MB) and trace-grid (73 MB) PSS-per-agent figures on ONE binary.
Modes (N=5, MANUK_MCP_BIN = a `-p manuk-mcp` build; harness.check_mcp_bin refuses the other):
  nav    navigate /heavy, settle 0.5 s, PSS/agent               (the FL.P1.6 method, the "42" figure)
  alone  each harness trace on fresh agents: peak and settled (alone/heavy = same page as nav, but the agent reads and clicks)
  ladder the harness traces cumulatively on the SAME agents, in grid order: peak and settled after each
The grid figure itself comes from `harness.py run` (see README.md). usage: recon.py OUT.tsv [--reps 3]"""
import bisect, random, statistics  # noqa: load stdlib before bench/conc (it has a bisect.py)
import hashlib, os, sys, threading, time
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "../../../../bench/conc"))
import harness, fixtures

N = 5


class Peak(threading.Thread):
    def __init__(self):
        super().__init__(daemon=True); self.peak, self.done = 0, threading.Event(); self.start()

    def run(self):
        while not self.done.is_set():
            self.peak = max(self.peak, sum(harness.pss_kb(p) for p in harness.tree_pids())); self.done.wait(0.02)

    def stop(self):
        self.done.set(); self.join()
        return self.peak / 1024 / N


def settled():
    time.sleep(0.5)
    return sum(harness.pss_kb(p) for p in harness.tree_pids()) / 1024 / N


class Cell:
    def __init__(self, base):
        self.arm = harness.Arm("engine-proc-full", N)
        iso = threading.Barrier(N)
        self.agents = [harness.Agent(self.arm, i, base, iso, []) for i in range(N)]
        for a in self.agents: a.cli = self.arm.connect()

    def each(self, fn):
        out = [False] * N
        def go(i): out[i] = fn(self.agents[i])
        ts = [threading.Thread(target=go, args=(i,)) for i in range(N)]
        for t in ts: t.start()
        for t in ts: t.join(600)
        return sum(out)

    def measure(self, fn):
        p = Peak(); ok = self.each(fn); peak = p.stop()
        return ok, peak, settled()

    def close(self):
        for a in self.agents: a.cli.close()
        self.arm.stop()


def nav_only(a):
    return not a.cli.tool("navigate", {"url": a.base + "/heavy"})[1]


def main():
    out = sys.argv[1]
    reps = int(sys.argv[sys.argv.index("--reps") + 1]) if "--reps" in sys.argv else 3
    binp = harness.mcp_bin()
    sha = hashlib.sha256(open(binp, "rb").read()).hexdigest()[:12]
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    traces = dict(fixtures.ISO); traces.update(fixtures.TRACES)  # the grid's order
    with open(out, "w") as f:
        f.write("chrome_ver\tcommit\tbin_sha\tmode\ttrace\trep\tok\tpeak_mb_per_agent\tsettled_mb_per_agent\thost_load1\n")
        def row(mode, trace, rep, ok, peak, rest):
            line = f"{harness.pin()}\t{harness.commit()}\t{sha}\t{mode}\t{trace}\t{rep}\t{ok}/{N}\t{peak:.2f}\t{rest:.2f}\t{os.getloadavg()[0]:.0f}"
            f.write(line + "\n"); f.flush(); print(line, flush=True)
        for rep in range(1, reps + 1):
            for mode, trace, fn in [("nav", "heavy", nav_only)] + [("alone", k, (lambda s: lambda a: a.run_trace(s))(v)) for k, v in traces.items()]:
                c = Cell(base)
                try: row(mode, trace, rep, *c.measure(fn))
                finally: c.close()
            c = Cell(base)
            try:
                for k, v in traces.items(): row("ladder", k, rep, *c.measure(lambda a: a.run_trace(v)))
            finally: c.close()
    srv.shutdown()


if __name__ == "__main__":
    main()
