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
--fresh-profile-per-cycle : FL.A5.b. A new manuk-mcp process and a new empty profile/download dir at every cycle
                    boundary (every 54 flows). Replay then measures engine nondeterminism, not state carried
                    across cycles. Every replay mismatch must name a served page that reads a clock or random
                    value (see replay_gate in the summary); otherwise the gate is RED and the script exits 1.
--drop-precondition : FL.A5.e control: B04 no longer logs out first, so cycles 2+ find the session and mismatch.
--mutate-random FID : control for the replay gate: the verdict of flow FID is drawn from random.random() in
                    cycles 2+ (a verdict that reads Math.random). The gate must go RED.
Writes one TSV row per flow and a JSON summary (--summary). Touches .git/sprint-working every flow.
"""
import argparse, json, os, pathlib, random, re, signal, sys, threading, time, tempfile, hashlib, csv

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


def smaps_by_mapping(pids):
    """Pss/Rss (KB) per mapping class summed over the tree: file path, [heap], [stack], or anon split by size class."""
    agg = {}
    for p in pids:
        try: f = open(f"/proc/{p}/smaps")
        except OSError: continue
        with f:
            name = None; size = 0
            for ln in f:
                h = ln.split()
                if h and "-" in h[0] and len(h) >= 5 and ":" not in h[0]:
                    lo, hi = (int(x, 16) for x in h[0].split("-"))
                    size = (hi - lo) // 1024
                    nm = h[5] if len(h) > 5 else "[anon]"
                    if nm == "[anon]": nm = "[anon>=64M]" if size >= 65536 else "[anon>=1M]" if size >= 1024 else "[anon<1M]"
                    name = f"{pathlib.Path(nm).name if nm.startswith('/') else nm}"
                    name = name.split(" (deleted)")[0]
                    agg.setdefault(name, {"pss_kb": 0, "rss_kb": 0, "n": 0, "maps": []}); agg[name]["n"] += 1
                    cur = [h[0], size, 0]; agg[name]["maps"].append(cur)
                elif name and (ln.startswith("Pss:") or ln.startswith("Rss:")):
                    agg[name]["pss_kb" if ln[0] == "P" else "rss_kb"] += int(h[1])
                    if ln[0] == "R": cur[2] = int(h[1])
    return agg


def heap_strings(pid, entry, outpath):
    """Read the largest anon mapping of pid and write the 60 most common printable runs (>=12 bytes) with counts: names the holder by content."""
    import re, collections
    best = max((m for m in entry["by_mapping"].get("[anon>=1M]", {}).get("maps", [])), key=lambda m: m[2], default=None)
    if not best: return False
    lo, hi = (int(x, 16) for x in best[0].split("-"))
    try:
        with open(f"/proc/{pid}/mem", "rb") as f:
            f.seek(lo); data = f.read(hi - lo)
    except OSError: return False
    c = collections.Counter(m.group(0)[:120] for m in re.finditer(rb"[\x20-\x7e\n]{12,}", data))
    pathlib.Path(outpath).write_text("\n".join(f"{n}\t{s.decode()!r}" for s, n in c.most_common(80)) + "\n")
    return True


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


def attribute(spec, fid, L_ref, L_bad, T, X, ref_pass, clean, observed=None):
    """True iff swapping cycle 1's server log back in restores cycle 1's verdict (so the verdict-read log differs)."""
    diff = [f"{e['path']}?{sorted(e['q'].items())}" for e in L_bad if e not in L_ref][:6]
    if not clean or L_ref == L_bad: return False, diff
    if observed is not None and int(bool(verify.check(spec, fid, L_bad, T, X)[0])) != observed: return False, diff  # verdict is not a function of the log/page
    return int(bool(verify.check(spec, fid, L_ref, T, X)[0])) == ref_pass, diff

def selftest():
    """Controls: a verdict that reads a cache-busted value in the log is attributed; one that ignores it is not."""
    ev = lambda path, q: {"id": "X01", "path": path, "q": q, "cookie": {}, "fields": {}, "host": "localhost", "method": "GET"}
    ref = [ev("b/ls", {"v": "kept-4471", "r": "0.11"})]
    reads = [ev("b/ls", {"v": "0.93", "r": "0.93"})]          # verdict value itself came from Math.random
    ignores = [ev("b/ls", {"v": "kept-4471", "r": "0.93"})]   # only the cache-buster differs; verdict identical
    a1 = attribute("ls_after_restart", "X01", ref, reads, {}, {}, 1, True, 0)[0]
    a2 = attribute("ls_after_restart", "X01", ref, ignores, {}, {}, 0, True, 0)[0]   # mismatch came from elsewhere
    print(json.dumps({"reads_log_attributed": a1, "ignores_log_attributed": a2}))
    sys.exit(0 if (a1 and not a2) else 1)

def main():
    if "--selftest" in sys.argv: selftest()
    ap = argparse.ArgumentParser()
    ap.add_argument("--flows", type=int, default=1000)
    ap.add_argument("--call-timeout", type=float, default=60.0)
    ap.add_argument("--out", default=str(ROOT / "docs/sprint/fl/a5-flows.tsv"))
    ap.add_argument("--summary", default=str(ROOT / "docs/sprint/fl/a5-summary.json"))
    ap.add_argument("--inject", default="")
    ap.add_argument("--smaps-at", default="", help="comma list of flow numbers (1-based) at which to dump smaps_by_mapping")
    ap.add_argument("--smaps-out", default="")
    ap.add_argument("--only", default="", help="comma list of flow ids: soak only these (attribution runs)")
    ap.add_argument("--fresh-profile-per-cycle", action="store_true", help="FL.A5.b: new manuk-mcp + empty profile per cycle")
    ap.add_argument("--drop-precondition", action="store_true", help="FL.A5.e control: strip flows.PRECONDITION (B04 logout)")
    ap.add_argument("--mutate-random", default="", help="FL.A5.b control: flow id whose verdict draws from random in cycles 2+")
    ap.add_argument("--trim-probe", action="store_true", help="at each smaps point call malloc_trim(0) via gdb and record the RSS drop (free-but-held vs live)")
    a = ap.parse_args()

    soak_flows = [f for f in flows.FLOWS if not any(s[0] == "restart" for s in f["steps"])]
    if a.drop_precondition:
        soak_flows = [{**f, "steps": [s for s in f["steps"] if s != flows.PRECONDITION]} for f in soak_flows]
    if a.only: soak_flows = [f for f in soak_flows if f["id"] in a.only.split(",")]
    inj_kind, inj_at = (a.inject.split("@") + [None])[:2] if a.inject else (None, None)
    inj_at = int(inj_at) if inj_at is not None else -1

    if a.trim_probe:      # yama ptrace_scope=1: let gdb (not an ancestor) attach to the manuk-mcp child
        import subprocess, ctypes
        _P = subprocess.Popen
        def _ptr(): ctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0)
        subprocess.Popen = lambda *x, **k: _P(*x, preexec_fn=_ptr, **k)
    smaps_at = {int(x) for x in a.smaps_at.split(",") if x}; smaps_dump = {}
    port, _ = server.start()
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="a5-soak-"))
    prof, dl = tmp / "profile", tmp / "dl"; prof.mkdir(); dl.mkdir()
    R.UPDIR.mkdir(parents=True, exist_ok=True)
    for n, b in verify.FILES.items(): (R.UPDIR / n).write_bytes(b)

    def new_arm():
        return R.ManukArm(f"http://127.0.0.1:{port}/f/x/", prof, dl, None)

    arm = new_arm()
    counts = {"crash": 0, "hang": 0, "restarts": 0, "step_error_flows": 0, "cycle_restarts": 0}
    first_pass = {}          # flow id -> pass bit in cycle 1
    replay_mismatch = []
    ref_log, mm_ctx = {}, {}   # cycle-1 server log per flow; context of each mismatching run
    seg_start = 0            # index of the first flow since the last restart (RSS fit segment)
    rows = []
    out = open(a.out, "w", newline="")
    w = csv.DictWriter(out, COLS, delimiter="\t", extrasaction="ignore"); w.writeheader()
    t_begin = time.time()

    for i in range(a.flows):
        touch()
        fl = soak_flows[i % len(soak_flows)]; cycle = i // len(soak_flows) + 1; fid = fl["id"]
        if a.fresh_profile_per_cycle and i > 0 and i % len(soak_flows) == 0:
            try: arm.stop()
            except Exception: pass
            prof, dl = tmp / f"profile-c{cycle}", tmp / f"dl-c{cycle}"; prof.mkdir(); dl.mkdir()
            arm = new_arm(); counts["cycle_restarts"] += 1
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
        if a.mutate_random and fid == a.mutate_random and cycle > 1: ok = random.random() < 0.5
        secs = round(time.time() - t0, 2)
        pids = tree(arm.m.p.pid)
        th, fd = threads_fds(arm.m.p.pid)
        rss = rss_kb(pids)
        if (i + 1) in smaps_at:
            sm = smaps_by_mapping(pids)
            smaps_dump[str(i + 1)] = {"procs": len(pids), "total_pss_kb": sum(v["pss_kb"] for v in sm.values()), "by_mapping": {k: {**v, "maps": sorted(v["maps"], key=lambda m: -m[2])[:12] if k.startswith("[anon>") else []} for k, v in sm.items()}}
            if a.smaps_out and heap_strings(arm.m.p.pid, smaps_dump[str(i + 1)], a.smaps_out + f".{i+1}.strings"): pass
            if a.trim_probe:
                import subprocess
                r0 = rss_kb(pids)
                g = subprocess.run(["gdb", "-p", str(arm.m.p.pid), "-batch", "-ex", "call (int)malloc_trim(0)"], capture_output=True, text=True, timeout=120)
                smaps_dump[str(i + 1)]["trim_probe"] = {"rss_before_kb": r0, "rss_after_kb": rss_kb(pids), "gdb_tail": (g.stdout + g.stderr)[-300:]}
            if a.smaps_out: pathlib.Path(a.smaps_out).write_text(json.dumps(smaps_dump, indent=1))
        if cycle == 1: first_pass[fid] = int(ok); ref_log[fid] = json.loads(json.dumps(server.events(fid)))
        elif first_pass.get(fid) != int(ok):
            replay_mismatch.append((i, fid, cycle))
            mm_ctx[i] = {"spec": fl["verify"], "L": json.loads(json.dumps(server.events(fid))), "T": dict(T), "X": X,
                         "clean": (not err and status == "ok"), "obs": int(ok)}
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
    # FL.A5.a.b replay gate (counterfactual): a mismatch is attributed only if the server log the verdict reads is what
    # changed: re-evaluate the verdict on the mismatching run's page text/downloads with cycle 1's log swapped in; it must
    # then equal cycle 1's verdict. A clock/random read that never reaches the log (or a verdict that ignores it) fails this.
    attrib = []
    for (i, fid, cyc) in replay_mismatch:
        c = mm_ctx[i]
        reads_log, pages = attribute(c["spec"], fid, ref_log[fid], c["L"], c["T"], c["X"], first_pass[fid], c["clean"], c["obs"])
        attrib.append({"idx": i, "flow": fid, "cycle": cyc, "verdict_reads_log_change": reads_log, "log_diff": pages})
    replay_gate = "PASS" if all(x["verdict_reads_log_change"] for x in attrib) else "RED"
    seg = [r for r in rows if r["idx"] >= seg_start]
    xs = [r["idx"] for r in seg]; ys = [r["rss_kb"] for r in seg]
    n = len(rows)
    summary = {
        "chrome_ver": PIN, "flows": n, "cycles": n // len(soak_flows) + (1 if n % len(soak_flows) else 0),
        "flow_set": len(soak_flows), "excluded_restart_flows": [f["id"] for f in flows.FLOWS if any(s[0] == "restart" for s in f["steps"])],
        "crashes": counts["crash"], "hangs": counts["hang"], "restarts": counts["restarts"], "cycle_restarts": counts["cycle_restarts"],
        "rss_slope_mb_per_100_flows": round(slope_mb_per_100(xs, ys), 3),
        "rss_first_mb": round(ys[0] / 1024, 1) if ys else None, "rss_last_mb": round(ys[-1] / 1024, 1) if ys else None,
        "rss_segment_flows": len(seg),
        "fds_first": rows[0]["fds"] if rows else None, "fds_last": rows[-1]["fds"] if rows else None,
        "threads_first": rows[0]["threads"] if rows else None, "threads_last": rows[-1]["threads"] if rows else None,
        "functional_pass_rate": round(sum(r["pass"] for r in rows) / max(1, n), 4),
        "flows_with_step_error": counts["step_error_flows"],
        "replay_mismatches_vs_cycle1": len(replay_mismatch), "replay_mismatch_examples": replay_mismatch[:10],
        "replay_mismatch_attribution": attrib, "replay_gate": replay_gate,
        "fresh_profile_per_cycle": a.fresh_profile_per_cycle, "mutate_random": a.mutate_random or None,
        "drop_precondition": a.drop_precondition,
        "inject": a.inject or None, "call_timeout_s": a.call_timeout, "wall_s": round(time.time() - t_begin, 1),
    }
    pathlib.Path(a.summary).write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    if replay_gate == "RED": sys.exit(1)


if __name__ == "__main__":
    main()
