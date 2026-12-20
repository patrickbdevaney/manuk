#!/usr/bin/env python3
"""FL.A5.d: model-driven slice of the 40-task suite (suite-v1, Haiku driver, manuk arm) on ONE manuk-mcp process tree.

  python3 -I bench/agent-tasks/fl_a5d_run.py --runs-from 1 --runs-to 8 [--outdir docs/sprint/fl/a5d]
        [--timeout 300] [--inject crash@RUN.IDX | hang@RUN.IDX ...]

The pool is ONE `manuk-mcp --zygote <sock>` process, started once and kept alive across invocations (its pid is in
<outdir>/zygote.pid). Every claude run connects its MCP server to that pool through zygote_shim.py, so each session is
one forked child of the same persistent process tree, the way a long-lived agent host uses it.

Counted (process health; the verdicts are recorded but are NOT the gate):
  crash  = a session child died mid-run (the shim saw the session socket close while claude still held stdin:
           shim_state EARLY_EOF), or the MCP server was not "connected" in the stream-json init event, or the pool
           root exited (it is restarted, and the restart row is a crash).
  hang   = the run exceeded --timeout (run_arm.run_claude kills it; stderr ends in TIMEOUT).
  leftover_procs = pool descendants still alive 2 s after the session ended (killed after counting).
  zygote_rss_mb  = PSS summed over the pool tree after the task; slope = least squares, MB per 100 task runs.
Every crash or hang writes a repro JSON (repro/) and a line in repro.tsv.
Outputs: rows.tsv (run_arm COLS + process-health columns, one row per task run), summary.json (cumulative).
Run with python3 -I. Requires MANUK_CHROME_PIN (rows carry chrome_ver). Touches .git/sprint-working once per task.
"""
import argparse, csv, json, os, shutil, signal, socket, subprocess, sys, time
import psutil

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import fixtures, run_arm, verify  # noqa: E402

ROOT = run_arm.ROOT
ARM = "manuk-zygote"
SHIM = os.path.join(HERE, "zygote_shim.py")
EXTRA = ["idx", "event", "mcp_status", "shim_state", "timed_out", "zygote_pid", "zygote_rss_mb", "leftover_procs"]
ROWCOLS = run_arm.COLS + EXTRA
REPRO_COLS = ["run", "idx", "task", "event", "shim_state", "mcp_status", "file"]
INJECT_AFTER = 6  # control: the session child is killed / stopped after this many client lines


def touch():
    os.utime(os.path.join(ROOT, ".git/sprint-working"), None)


def sock_ok(path):
    if not os.path.exists(path):
        return False
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        s.connect(path)
        return True
    except OSError:
        return False
    finally:
        s.close()


def alive(pid):
    try:
        p = psutil.Process(pid)
        return p.is_running() and p.status() != psutil.STATUS_ZOMBIE
    except psutil.Error:
        return False


def descendants(pid):
    try:
        return psutil.Process(pid).children(recursive=True)
    except psutil.Error:
        return []


class Zygote:
    """The one persistent pool. A previous invocation's pool is adopted if its pid and socket are still alive."""

    def __init__(self, outdir):
        # runtime state (socket, pid, log, cfg, shim logs) lives outside the repo; only results go to outdir
        self.state = os.path.join("/tmp/manuk-a5d", os.path.basename(os.path.normpath(outdir)))
        os.makedirs(self.state, exist_ok=True)
        self.sock = os.path.join(self.state, "zygote.sock")
        self.pidfile = os.path.join(self.state, "zygote.pid")
        self.pid = None
        self.starts = 0
        if os.path.exists(self.pidfile):
            pid = int(open(self.pidfile).read().strip() or 0)
            if alive(pid) and sock_ok(self.sock):
                self.pid = pid

    def ensure(self):
        """Start (or restart) the pool if it is not up. Returns True when it had to be (re)started."""
        if self.pid and alive(self.pid) and sock_ok(self.sock):
            return False
        restarted = self.pid is not None
        if self.pid and alive(self.pid):
            os.kill(self.pid, signal.SIGKILL)
        if os.path.exists(self.sock):
            os.unlink(self.sock)
        log = open(os.path.join(self.state, "zygote.log"), "a")
        p = subprocess.Popen([run_arm.mcp_bin(), "--zygote", self.sock], stdout=log, stderr=log,
                             start_new_session=True, env=dict(os.environ))
        for _ in range(300):
            if sock_ok(self.sock):
                break
            if p.poll() is not None:
                raise SystemExit(f"zygote exited at start: rc={p.returncode} (see zygote.log)")
            time.sleep(0.1)
        else:
            raise SystemExit("zygote did not open its socket within 30 s")
        self.pid = p.pid
        self.starts += 1
        open(self.pidfile, "w").write(str(self.pid))
        return restarted

    def kill_session(self, pid):
        if not alive(pid):
            return
        for c in descendants(pid) + [psutil.Process(pid)]:
            try:
                c.kill()
            except psutil.Error:
                pass


def parse_init(out):
    for l in out.splitlines():
        if l.startswith("{"):
            try:
                e = json.loads(l)
            except json.JSONDecodeError:
                continue
            if e.get("type") == "system" and e.get("subtype") == "init":
                for s in e.get("mcp_servers") or []:
                    if s.get("name") == "browser":
                        return s.get("status", "?")
                return "absent"
    return "noinit"


def parse_shim(path):
    """(state, session_pid): state is CLEAN, EARLY_EOF, or '-' when the shim never reached its session."""
    if not os.path.exists(path):
        return "-", None
    words = open(path).read().split()
    session = next((int(words[i + 1]) for i, w in enumerate(words) if w == "SESSION" and i + 1 < len(words)), 0)
    state = next((w for w in words if w in ("CLEAN", "EARLY_EOF")), "-")
    return state, session or None


def injections(specs):
    out = {}
    for s in specs or []:
        kind, _, rest = s.partition("@")
        run, _, idx = rest.partition(".")
        if kind not in ("crash", "hang") or not (run.isdigit() and idx.isdigit()):
            raise SystemExit(f"bad --inject {s!r}: want crash@RUN.IDX or hang@RUN.IDX")
        out[(int(run), int(idx))] = f"{kind}:{INJECT_AFTER}"
    return out


def summarize(rows_path, summary_path):
    rows = list(csv.DictReader(open(rows_path), delimiter="\t"))
    xs, ys = [], []
    for i, r in enumerate(rows):
        if r["zygote_rss_mb"] not in ("", "0.0"):
            xs.append(i); ys.append(float(r["zygote_rss_mb"]))
    slope = None
    if len(xs) > 2:
        mx, my = sum(xs) / len(xs), sum(ys) / len(ys)
        den = sum((x - mx) ** 2 for x in xs)
        slope = 100 * sum((x - mx) * (y - my) for x, y in zip(xs, ys)) / den if den else None
    pids = sorted({r["zygote_pid"] for r in rows if r["zygote_pid"]})
    runs = sorted({int(r["run"]) for r in rows})
    left = [int(r["leftover_procs"] or 0) for r in rows]
    summ = {
        "runs": len(runs), "run_ids": [runs[0], runs[-1]] if runs else [], "task_runs": len(rows),
        "crashes": sum(r["event"] == "crash" for r in rows), "hangs": sum(r["event"] == "hang" for r in rows),
        "zygote_pids_seen": pids, "zygote_pool_restarts": max(0, len(pids) - 1),
        "rss_slope_mb_per_100_task_runs": None if slope is None else round(slope, 3),
        "rss_first_mb": ys[0] if ys else None, "rss_last_mb": ys[-1] if ys else None,
        "leftover_procs_max": max(left) if left else None,
        "leftover_task_runs": sum(1 for x in left if x), "chrome_ver": sorted({r["chrome_ver"] for r in rows}),
        "suite_hash": sorted({r["suite_hash"] for r in rows}),
        "info_pass_rate": round(sum(int(r["pass"]) for r in rows) / len(rows), 3) if rows else None,
        "info_is_error_rate": round(sum(int(r["is_error"]) for r in rows) / len(rows), 3) if rows else None,
    }
    json.dump(summ, open(summary_path, "w"), indent=1)
    return summ


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs-from", type=int, required=True)
    ap.add_argument("--runs-to", type=int, required=True)
    ap.add_argument("--outdir", default=os.path.join(ROOT, "docs/sprint/fl/a5d"))
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--inject", action="append", help="control: crash@RUN.IDX or hang@RUN.IDX (IDX 1-based)")
    ap.add_argument("--tasks-limit", type=int, default=40, help="controls only: the first K tasks of the 40 (the gate uses 40)")
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("refusing: MANUK_CHROME_PIN unset")
    os.makedirs(os.path.join(a.outdir, "repro"), exist_ok=True)
    inj = injections(a.inject)
    tasks = verify.load(False)  # the 40-task suite-v1 (run_arm --suite own)
    assert len(tasks) == 40, len(tasks)
    tasks = tasks[: a.tasks_limit]
    ver = (verify.suite_hash(), pin)
    rows_path = os.path.join(a.outdir, "rows.tsv")
    repro_path = os.path.join(a.outdir, "repro.tsv")
    for path, cols in ((rows_path, ROWCOLS), (repro_path, REPRO_COLS)):
        if not os.path.exists(path):
            open(path, "w").write("\t".join(cols) + "\n")
    zyg = Zygote(a.outdir)
    state_dir = zyg.state
    for d in ("shim", "cfg"):
        os.makedirs(os.path.join(state_dir, d), exist_ok=True)
    srv, base = fixtures.serve(0)

    # run_arm.one() discards the claude stream-json; keep it (and stderr) from the one call it makes.
    captured = {}
    orig_run_claude = run_arm.run_claude

    def capturing_run_claude(*args, **kw):
        res = orig_run_claude(*args, **kw)
        captured["out"], captured["err"] = res[0], res[1]
        return res
    run_arm.run_claude = capturing_run_claude
    try:
        with open(rows_path, "a") as rf, open(repro_path, "a") as pf:
            for run in range(a.runs_from, a.runs_to + 1):
                for idx, task in enumerate(tasks, 1):
                    touch()
                    restarted = zyg.ensure()
                    shim_log = os.path.join(state_dir, "shim", f"r{run}_{idx:02d}_{task['id']}.log")
                    if os.path.exists(shim_log):
                        os.unlink(shim_log)
                    env = {"MANUK_A5D_SHIM_LOG": shim_log, "MANUK_A5D_ROOT": str(zyg.pid)}
                    if (run, idx) in inj:
                        env["MANUK_A5D_INJECT"] = inj[(run, idx)]
                    cfg = os.path.join(state_dir, "cfg", f"r{run}_{idx:02d}.json")
                    json.dump({"mcpServers": {"browser": {"command": "python3", "args": ["-I", SHIM, zyg.sock], "env": env}}},
                              open(cfg, "w"))
                    captured.clear()
                    row = run_arm.one(task, ARM, run, base, cfg, "mcp__browser", ver, a.timeout)
                    out, err = captured.get("out", ""), captured.get("err", "")
                    mcp = parse_init(out)
                    state, session = parse_shim(shim_log)
                    timed_out = "TIMEOUT" in err
                    rss = run_arm.tree_rss_mb(zyg.pid) if alive(zyg.pid) else 0.0
                    time.sleep(2)  # a clean session child exits on stdin EOF; give it the grace period first
                    leftover = len(descendants(zyg.pid))
                    if timed_out:
                        event = "hang"
                    elif restarted or state == "EARLY_EOF" or (out and mcp != "connected"):
                        event = "crash"
                    else:
                        event = "ok"
                    if timed_out and session:
                        zyg.kill_session(session)  # a SIGSTOPped session child is not reaped by itself
                    for c in descendants(zyg.pid):  # reap what the session left behind (counted above)
                        try:
                            c.kill()
                        except psutil.Error:
                            pass
                    vals = [str(row.get(c, "")) for c in run_arm.COLS]
                    vals += [str(idx), event, mcp, state, str(int(timed_out)), str(zyg.pid), f"{rss:.1f}", str(leftover)]
                    rf.write("\t".join(vals) + "\n"); rf.flush()
                    if event != "ok":
                        fn = os.path.join(a.outdir, "repro", f"{event}_r{run}_{idx:02d}_{task['id']}.json")
                        json.dump({"row": row, "event": event, "restarted_pool": restarted, "shim_state": state, "session_pid": session,
                                   "mcp_status": mcp, "stderr_tail": err[-2000:], "stream_json": out, "shim_log": shim_log,
                                   "cfg": cfg}, open(fn, "w"), indent=1)
                        pf.write("\t".join([str(run), str(idx), task["id"], event, state, mcp, fn]) + "\n"); pf.flush()
                    print(f"run{run} {idx:02d} {task['id']} {'PASS' if row.get('pass') else 'FAIL'} event={event} "
                          f"shim={state} mcp={mcp} rss={rss:.0f}MB left={leftover}", flush=True)
    finally:
        run_arm.run_claude = orig_run_claude
        srv.shutdown()
    print(json.dumps(summarize(rows_path, os.path.join(a.outdir, "summary.json"))), flush=True)


if __name__ == "__main__":
    main()
