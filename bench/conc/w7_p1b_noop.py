#!/usr/bin/env python3 -I
"""W7.P1.b: the fixed per-call cost OUTSIDE the engine, measured with no-op MCP calls on stdio.

Two no-op requests, each sent over one live stdio MCP session per (server, run):
  ping         JSON-RPC `ping`: transport + JSON + server dispatch only. No tool, no backend, no page.
  unknown      `tools/call` on a tool name that does not exist. Still a full round trip through the server's
               tool dispatch (manuk: through the backend channel, which replies without touching a page).
Both servers are driven on the same host, interleaved run by run:
  manuk        target/release/manuk-mcp --backend engine --agent-profile=full   (MANUK_MCP_BIN overrides)
  lightpanda   $LP_BIN mcp                                                        (default /tmp/lp/lightpanda)

Each (server, method, run) cell: WARMUP untimed calls, then CALLS timed calls, wall time per call measured client-side.
A call is a success only if a reply with the matching id arrives within the deadline and is not a transport error.

  python3 -I bench/conc/w7_p1b_noop.py --calls 200 --runs 3 --out docs/sprint/w7/p1/noop-raw.tsv

Exit status: 0 only if every cell has success > 0. A dead binary (MANUK_MCP_BIN=/nonexistent) therefore writes
success=0 rows and exits 1, which is the red case of the gate. Rows carry chrome_ver=$MANUK_CHROME_PIN; the script
refuses to run without it so no row can be diffed under an unknown pin.
"""
import argparse, json, os, subprocess, sys, time, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, os.path.join(ROOT, "scripts")); sys.path.insert(0, HERE)
from mcp_readline import readline as _rl

WARMUP = 20
COLS = ["chrome_ver", "server", "method", "run", "calls", "success", "p50_ms", "p95_ms", "mean_ms", "load1", "date"]

SERVERS = {
    "manuk": lambda: [os.environ.get("MANUK_MCP_BIN", os.path.join(ROOT, "target/release/manuk-mcp")),
                      "--backend", "engine", "--agent-profile=full"],
    "lightpanda": lambda: [os.environ.get("LP_BIN", "/tmp/lp/lightpanda"), "mcp"],
}


class Session:
    """One stdio MCP server process; `call` sends one request and waits for the reply with the same id."""
    def __init__(self, argv):
        self.p = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True)
        self.i = 0

    def call(self, method, params=None):
        self.i += 1
        msg = {"jsonrpc": "2.0", "id": self.i, "method": method}
        if params is not None:
            msg["params"] = params
        self.p.stdin.write(json.dumps(msg) + "\n"); self.p.stdin.flush()
        while True:
            line = _rl(self.p)
            if not line:
                raise RuntimeError("server closed stdout")
            v = json.loads(line)
            if v.get("id") == self.i:
                return v

    def close(self):
        try:
            self.p.stdin.close(); self.p.wait(timeout=5)
        except Exception:
            self.p.kill()


def request_for(method, i):
    if method == "ping":
        return "ping", None
    return "tools/call", {"name": "no_such_tool_noop_probe", "arguments": {}}


def run_cell(server, method, run, calls):
    """-> (success, [ms per timed call]). Returns (0, []) if the server cannot be started or initialised."""
    try:
        s = Session(SERVERS[server]())
    except OSError:
        return 0, []
    samples, ok = [], 0
    try:
        r = s.call("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                   "clientInfo": {"name": "noop-probe", "version": "0"}})
        if "result" not in r:
            return 0, []
        s.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); s.p.stdin.flush()
        for k in range(WARMUP + calls):
            m, params = request_for(method, k)
            t0 = time.perf_counter()
            r = s.call(m, params)
            dt = (time.perf_counter() - t0) * 1000
            if k < WARMUP:
                continue
            # ping -> {"result": {}}; unknown tool -> an error result (isError) or a JSON-RPC error. Either is a reply.
            if "result" in r or "error" in r:
                ok += 1; samples.append(dt)
    except (OSError, RuntimeError, TimeoutError, ValueError):
        pass
    finally:
        s.close()
    return ok, samples


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q / 100 * (len(xs) - 1))))] if xs else float("nan")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--calls", type=int, default=200)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--out", required=True)
    ap.add_argument("--servers", default="manuk,lightpanda")
    ap.add_argument("--methods", default="ping,unknown")
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN", "")
    if not pin:
        sys.exit("MANUK_CHROME_PIN is not set; every row must carry chrome_ver")
    new = not os.path.exists(a.out) or os.path.getsize(a.out) == 0
    any_zero = False
    with open(a.out, "a") as f:
        if new:
            f.write("\t".join(COLS) + "\n")
        for run in range(1, a.runs + 1):
            for server in a.servers.split(","):
                for method in a.methods.split(","):
                    ok, xs = run_cell(server, method, run, a.calls)
                    load1 = os.getloadavg()[0]
                    row = [pin, server, method, str(run), str(a.calls), str(ok),
                           f"{pct(xs, 50):.3f}", f"{pct(xs, 95):.3f}",
                           f"{statistics.fmean(xs):.3f}" if xs else "nan", f"{load1:.2f}",
                           time.strftime("%Y-%m-%dT%H:%M:%S")]
                    f.write("\t".join(row) + "\n"); f.flush()
                    print("\t".join(row), flush=True)
                    if ok == 0:
                        any_zero = True
    sys.exit(1 if any_zero else 0)
