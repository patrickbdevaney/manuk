#!/usr/bin/env python3 -I
"""W7.A0: the Lightpanda (pinned release binary, MCP stdio) arm of bench/conc/harness.py, on the SAME traces/fixtures.

Lightpanda has no layout, so it is only scored on what these traces ask of it (nav/read/click/fill by accessible name).
  python3 -I bench/conc/w7_lp_arm.py --n 1 --runs 3 --out FILE     (LP_BIN=/path/to/lightpanda)
Rows have the same columns as the harness grid (arm = lightpanda-mcp). Run it inside the same cage as the others.
"""
import argparse, json, os, re, sys, threading
sys.path[:0] = [os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../scripts")]
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import harness

LP = os.environ.get("LP_BIN", "/tmp/lp/lightpanda")
harness.TOOL["lp"] = dict(nav="goto", snap="tree", find="findElement", click="click", type="fill")
harness.ARMS.append("lightpanda-mcp")
_orig_init = harness.Arm.__init__
def _arm_init(self, name, n):
    _orig_init(self, name, n)
    if name == "lightpanda-mcp": self.surface = "lp"
harness.Arm.__init__ = _arm_init
_orig_cmd = harness.Arm._cmd
harness.Arm._cmd = lambda self: [LP, "mcp"] if self.name == "lightpanda-mcp" else _orig_cmd(self)

def lp_find(self, snap, role, label):
    for l in snap.splitlines():
        m = re.match(r"\s*(\d+) (?:\[i\] )?" + re.escape(role) + " '" + re.escape(label) + "'", l)
        if m: return m.group(1)
    return None
_orig_find = harness.Agent.find
def find(self, snap, role, label):
    return lp_find(self, snap, role, label) if self.arm.surface == "lp" else _orig_find(self, snap, role, label)
harness.Agent.find = find
_orig_step = harness.Agent.step
def step(self, kind, target, arg):
    if self.arm.surface != "lp": return _orig_step(self, kind, target, arg)
    if kind == "barrier": return _orig_step(self, kind, target, arg)
    if kind == "nav":
        out, err = self.act("nav", {"url": self.base + target.format(id=self.i)})
        if err: return False
        return self.poll(self.act("snap", {})[0], arg.format(id=self.i))
    snap, _ = self.act("snap", {})
    ref = self.find(snap, *target)
    if ref is None:  # big page: the tree is byte-budgeted; ask by role+name like manuk's find
        r, _ = self.act("find", {"role": target[0], "name": target[1]})
        try: ref = str(json.loads(r)[0]["backendNodeId"])
        except Exception: return False
    a = {"backendNodeId": int(ref)}
    if kind == "type": a["value"] = arg
    out, err = self.act(kind, a)
    return not err
harness.Agent.step = step

if __name__ == "__main__":
    ap = argparse.ArgumentParser(); ap.add_argument("--n", type=int, default=1); ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--out", required=True); a = ap.parse_args()
    new = not os.path.exists(a.out)
    for r in range(1, a.runs + 1):
        row = harness.run_cell("lightpanda-mcp", a.n, r)
        with open(a.out, "a") as f:
            if new: f.write("\t".join(harness.COLS) + "\n"); new = False
            f.write(harness.tsv(row) + "\n")
        print(f"lightpanda-mcp N={a.n} run={r} success={row['success']} pss={row['peak_pss_mb']}MB p50={row['p50_ms']}ms {row['per_trace']} {row['fail_reasons']}", flush=True)
