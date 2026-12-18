#!/usr/bin/env python3 -I
"""FL.A5 reliability soak: N consecutive model-free A1 flows on ONE manuk-mcp process tree.

  python3 -I bench/agent-tasks/full-browser/soak.py [--flows 1000] [--out FILE] [--call-timeout 60]
                                                    [--inject crash@N | hang@N] [--summary FILE]

One manuk-mcp process (one profile, one download dir) serves every flow in turn, the way a long-lived agent
session does. The 54 flows without a `restart` step are cycled (flow i = flows[i % 54]); the 6 flows that
restart the browser (A01-A06) need a second process and are not part of this soak (A1 run.py covers them).
The 40-task suite is NOT in this soak: it is driven by a model against live sites, so its outcomes are not
reproducible enough to count crashes and leaks against (see docs/sprint/fl/A5-SOAK.md).

Counted, per the FL.A5 gate:
  crashes  = manuk-mcp exited (EOF on stdout or non-zero exit mid-flow); the process is restarted and the run goes on
  hangs    = one step (any MCP round trip(s) of one flow step) exceeded --call-timeout; the process is killed and restarted
  RSS      = VmRSS summed over the process tree, sampled after every flow; slope = least-squares MB per 100 flows
             (fitted from the last restart on), plus fd and thread counts
  replay   = for each flow, the pass bit in cycle k must equal its pass bit in cycle 1 (100% identical is the bar)
Functional verdicts are recorded per flow; they are not the gate's crash/hang count.

--inject crash@N : SIGKILL the manuk-mcp before flow N   (control: must count exactly 1 crash)
--inject hang@N  : SIGSTOP the manuk-mcp before flow N   (control: must count exactly 1 hang)
Writes one TSV row per flow and a JSON summary (--summary). Touches .git/sprint-working every flow.
"""
import argparse, json, os, pathlib, signal, sys, threading, time, tempfile, hashlib, csv

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(ROOT / "python")]
import server, flows, verify      # noqa: E402
import run as R                   # noqa: E402  (ManukArm, PIN, UPDIR)

PIN = R.PIN
COLS = ["idx", "cycle", "flow", "pass", "status", "seconds", "rss_kb", "fds", "threads", "chrome_ver", "why"]


def touch():
    try: os.utime(ROOT / ".git/sprint-working")
    except OSError: pass


class Hang(Exception): pass


def guarded(fn, timeout):
    """Run fn in a thread; a call that outlives `timeout` seconds is a hang (the thread is abandoned, the process killed)."""
    box = {}
    def w():
        try: box["v"] = fn()
        except BaseException as e: box["e"] = e
    t = threading.Thread(target=w, daemon=True); t.start(); t.join(timeout)
    if t.is_alive(): raise Hang(f"step exceeded {timeout}s")
    if "e" in box: raise box["e"]
    return box.get("v")


def tree(pid):
    """pid plus all descendants, via /proc/<pid>/task/*/children (needs CONFIG_PROC_CHILDREN; falls back to the root pid)."""
    out, i = [pid], 0
    while i < len(out):
        p = out[i]; i += 1
        try:
            for t in os.listdir(f"/proc/{p}/task"):
                try:
                    with open(f"/proc/{p}/task/{t}/children") as f: out += [int(x) for x in f.read().split()]
                except OSError: pass
        except OSError: pass
    return out


def rss_kb(pids):
    tot = 0
    for p in pids:
        try:
            with open(f"/proc/{p}/status") as f:
                for ln in f:
                    if ln.startswith("VmRSS:"): tot += int(ln.split()[1])
        except OSError: pass
    return tot


def threads_fds(pid):
    th = fd = 0
    try:
        with open(f"/proc/{pid}/status") as f:
            for ln in f:
                if ln.startswith("Threads:"): th = int(ln.split()[1])
        fd = len(os.listdir(f"/proc/{pid}/fd"))
    except OSError: pass
    return th, fd


def slope_mb_per_100(xs, ys_kb):
    """least-squares slope of RSS (MB) against flow index, scaled to MB per 100 flows."""
    n = len(xs)
    if n < 2: return 0.0
    mx, my = sum(xs) / n, sum(ys_kb) / n
    den = sum((x - mx) ** 2 for x in xs)
    if den == 0: return 0.0
    b = sum((x - mx) * (y - my) for x, y in zip(xs, ys_kb)) / den   # KB per flow
    return b * 100 / 1024


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--flows", type=int, default=1000)
    ap.add_argument("--call-timeout", type=float, default=60.0)
    ap.add_argument("--out", default=str(ROOT / "docs/sprint/fl/a5-flows.tsv"))
    ap.add_argument("--summary", default=str(ROOT / "docs/sprint/fl/a5-summary.json"))
    ap.add_argument("--inject", default="")
    a = ap.parse_args()

    soak_flows = [f for f in flows.FLOWS if not any(s[0] == "restart" for s in f["steps"])]
    inj_kind, inj_at = (a.inject.split("@") + [None])[:2] if a.inject else (None, None)
    inj_at = int(inj_at) if inj_at is not None else -1

    port, _ = server.start()
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="a5-soak-"))
    prof, dl = tmp / "profile", tmp / "dl"; prof.mkdir(); dl.mkdir()
    R.UPDIR.mkdir(parents=True, exist_ok=True)
    for n, b in verify.FILES.items(): (R.UPDIR / n).write_bytes(b)

    def new_arm():
        return R.ManukArm(f"http://127.0.0.1:{port}/f/x/", prof, dl, None)

    arm = new_arm()
    counts = {"crash": 0, "hang": 0, "restarts": 0, "step_error_flows": 0}
    first_pass = {}          # flow id -> pass bit in cycle 1
    replay_mismatch = []
    seg_start = 0            # index of the first flow since the last restart (RSS fit segment)
    rows = []
    out = open(a.out, "w", newline="")
    w = csv.DictWriter(out, COLS, delimiter="\t", extrasaction="ignore"); w.writeheader()
    t_begin = time.time()

    for i in range(a.flows):
        touch()
        fl = soak_flows[i % len(soak_flows)]; cycle = i // len(soak_flows) + 1; fid = fl["id"]
        if i == inj_at:
            pid = arm.m.p.pid
            os.kill(pid, signal.SIGKILL if inj_kind == "crash" else signal.SIGSTOP)
            time.sleep(0.2)
        pid = arm.m.p.pid
        restarted = False
        T, err, status = {}, "", "ok"
        if arm.m.p.poll() is not None:                 # died between flows (or was killed by the injection)
            counts["crash"] += 1; restarted = True; status = "crash"; err = "process exited between flows"
        before = set(os.listdir(dl))
        server.reset(fid)
        arm.base = f"http://127.0.0.1:{port}/f/{fid}/"; arm.dialog = None
        t0 = time.time()
        if not restarted:
            for st in fl["steps"]:
                try:
                    guarded(lambda st=st: arm.run_step(st, T), a.call_timeout)
                except Hang as e:
                    status, err = "hang", str(e); counts["hang"] += 1; restarted = True; break
                except Exception as e:
                    if arm.m.p.poll() is not None or "closed stdout" in str(e):
                        status, err = "crash", f"process exited: {str(e)[:120]}"; counts["crash"] += 1; restarted = True; break
                    err = f"step {st[0]}: {str(e)[:160]}"; break
        if err and status == "ok": counts["step_error_flows"] += 1
        if restarted:
            # the process tree is gone or wedged: kill and start a fresh one on the same profile, then go on
            try: arm.m.p.kill()
            except Exception: pass
            counts["restarts"] += 1
            seg_start = i + 1
            arm = new_arm()
        time.sleep(0.5)                                  # let page beacons land, as run.py does
        new = sorted(f for f in set(os.listdir(dl)) - before if (dl / f).is_file())
        X = {"dl": {f: hashlib.sha256((dl / f).read_bytes()).hexdigest() for f in new}}
        ok, why = verify.check(fl["verify"], fid, server.events(fid), T, X)
        ok = bool(ok) and not err and status == "ok"
        secs = round(time.time() - t0, 2)
        pids = tree(arm.m.p.pid)
        th, fd = threads_fds(arm.m.p.pid)
        rss = rss_kb(pids)
        if cycle == 1: first_pass[fid] = int(ok)
        elif first_pass.get(fid) != int(ok): replay_mismatch.append((i, fid, cycle))
        row = {"idx": i, "cycle": cycle, "flow": fid, "pass": int(ok), "status": status, "seconds": secs,
               "rss_kb": rss, "fds": fd, "threads": th, "chrome_ver": PIN,
               "why": (err + " | " if err else "") + why[:200]}
        rows.append(row); w.writerow(row); out.flush()
        for f in new:                                    # keep the shared download dir from growing across flows
            try: (dl / f).unlink()
            except OSError: pass
        if i % 50 == 0 or status != "ok":
            print(f"[{i:4d}] c{cycle} {fid} {status} pass={int(ok)} rss={rss//1024}MB fds={fd} thr={th} "
                  f"elapsed={int(time.time()-t_begin)}s", flush=True)

    out.close()
    try: arm.stop()
    except Exception: pass
    seg = [r for r in rows if r["idx"] >= seg_start]
    xs = [r["idx"] for r in seg]; ys = [r["rss_kb"] for r in seg]
    n = len(rows)
    summary = {
        "chrome_ver": PIN, "flows": n, "cycles": n // len(soak_flows) + (1 if n % len(soak_flows) else 0),
        "flow_set": len(soak_flows), "excluded_restart_flows": [f["id"] for f in flows.FLOWS if f not in soak_flows],
        "crashes": counts["crash"], "hangs": counts["hang"], "restarts": counts["restarts"],
        "rss_slope_mb_per_100_flows": round(slope_mb_per_100(xs, ys), 3),
        "rss_first_mb": round(ys[0] / 1024, 1) if ys else None, "rss_last_mb": round(ys[-1] / 1024, 1) if ys else None,
        "rss_segment_flows": len(seg),
        "fds_first": rows[0]["fds"] if rows else None, "fds_last": rows[-1]["fds"] if rows else None,
        "threads_first": rows[0]["threads"] if rows else None, "threads_last": rows[-1]["threads"] if rows else None,
        "functional_pass_rate": round(sum(r["pass"] for r in rows) / max(1, n), 4),
        "flows_with_step_error": counts["step_error_flows"],
        "replay_mismatches_vs_cycle1": len(replay_mismatch), "replay_mismatch_examples": replay_mismatch[:10],
        "inject": a.inject or None, "call_timeout_s": a.call_timeout, "wall_s": round(time.time() - t_begin, 1),
    }
    pathlib.Path(a.summary).write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
