"""FL.A5.a attribution: RSS slope of ONE manuk-mcp process repeating one operation mix, to find which MCP call retains memory.
  python3 -I bench/agent-tasks/full-browser/soak_ops.py --mix navigate --n 300      (mix: navigate | navigate+observe | navigate+extract | observe | extract)
Prints one JSON line: slope in MB per 100 repeats (least squares over the second half, so warm-up is excluded)."""
import argparse, json, pathlib, sys, tempfile, time
HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "python")]
import server, soak, flows                       # noqa: E402
import run as R                           # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("--mix", default="navigate"); ap.add_argument("--n", type=int, default=300)
ap.add_argument("--strings", default="", help="write the commonest strings in the largest anon mapping here")
ap.add_argument("--mstats", action="store_true", help="at the end print glibc malloc_stats() (per-arena system vs in-use bytes) via gdb")
ap.add_argument("--hist", default="", help="write the in-use chunk-size histogram of the largest arena heap here")
ap.add_argument("--gdb-script", default="", help="after n reps attach gdb -x this script, drive 20 more reps, print its output")
ap.add_argument("--ctx", default="")
ap.add_argument("--flow", default="J06")
a = ap.parse_args()
if a.mstats or a.gdb_script:      # let gdb (not an ancestor, yama ptrace_scope=1) attach to the manuk-mcp child
    import subprocess, ctypes
    _P = subprocess.Popen
    subprocess.Popen = lambda *x, **k: _P(*x, preexec_fn=lambda: ctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0), **k)
port, _ = server.start()
tmp = pathlib.Path(tempfile.mkdtemp(prefix="a5-ops-")); (tmp / "p").mkdir(); (tmp / "d").mkdir()
arm = R.ManukArm(f"http://127.0.0.1:{port}/f/{a.flow}/", tmp / "p", tmp / "d", None)
server.reset(a.flow)
url = f"http://127.0.0.1:{port}/f/{a.flow}/"
ops = a.mix.split("+")
if a.mix.startswith("steps:"):     # run the first K steps of flow --flow (e.g. steps:2 = goto + click)
    steps = [f for f in flows.FLOWS if f["id"] == a.flow][0]["steps"][: int(a.mix[6:])]
    ops = ["steps"]; T = {}
xs, ys = [], []
for i in range(a.n):
    for op in ops:
        if op == "navigate": arm.m.call("navigate", url=url)
        elif op == "steps":
            server.reset(a.flow); arm.dialog = None
            for st in steps: arm.run_step(st, T)
        elif op == "observe": arm.m.call("observe")
        elif op == "extract": arm.m.call("extract")
    if ops == ["observe"] or ops == ["extract"] or i == 0: pass
    if i % 5 == 4: xs.append(i); ys.append(soak.rss_kb(soak.tree(arm.m.p.pid)))
    if i == 0: arm.m.call("navigate", url=url)
h = len(xs) // 2
print(json.dumps({"mix": a.mix, "flow": a.flow, "n": a.n, "chrome_ver": R.PIN, "rss_first_mb": round(ys[0] / 1024, 1), "rss_last_mb": round(ys[-1] / 1024, 1),
                  "slope_mb_per_100": round(soak.slope_mb_per_100(xs[h:], ys[h:]), 3)}))
if a.strings:
    sm = soak.smaps_by_mapping(soak.tree(arm.m.p.pid))
    ent = {"by_mapping": {k: {**v, "maps": sorted(v["maps"], key=lambda m: -m[2])[:12]} for k, v in sm.items() if k.startswith("[anon>")}}
    soak.heap_strings(arm.m.p.pid, ent, a.strings)
if a.ctx:
    import re
    sm = soak.smaps_by_mapping(soak.tree(arm.m.p.pid))
    big = max(sm["[anon>=1M]"]["maps"], key=lambda m: m[2]); lo, hi = (int(x, 16) for x in big[0].split("-"))
    data = open(f"/proc/{arm.m.p.pid}/mem", "rb").open if False else None
    with open(f"/proc/{arm.m.p.pid}/mem", "rb") as f: f.seek(lo); data = f.read(hi - lo)
    hits = [m.start() for m in re.finditer(a.ctx.encode(), data)]
    print("ctx hits", len(hits))
    for h in hits[len(hits)//2: len(hits)//2 + 3]: print(repr(data[max(0, h - 400): h + 400]))
if a.gdb_script:
    import subprocess
    g = subprocess.Popen(["gdb", "-p", str(arm.m.p.pid), "-batch", "-x", a.gdb_script], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    time.sleep(3)
    for i in range(20):
        for op in ops:
            if op == "steps": server.reset(a.flow); arm.dialog = None; [arm.run_step(st, T) for st in steps]
    print(g.communicate(timeout=300)[0])
if a.hist:
    import heapwalk
    sm = soak.smaps_by_mapping(soak.tree(arm.m.p.pid))
    big = max(sm["[anon>=1M]"]["maps"], key=lambda m: m[2]); lo, hi = (int(x, 16) for x in big[0].split("-"))
    r = heapwalk.walk(arm.m.p.pid, lo, hi)
    r["samples"] = {k: [x.hex() for x in v] for k, v in r["samples"].items()} if r else None
    pathlib.Path(a.hist).write_text(json.dumps(r))
if a.mstats:
    import subprocess
    subprocess.run(["gdb", "-p", str(arm.m.p.pid), "-batch", "-ex", "call (void)malloc_stats()"], capture_output=True, timeout=120); time.sleep(0.5)
arm.stop()
