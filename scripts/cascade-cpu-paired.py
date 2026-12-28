#!/usr/bin/env python3
"""PEAK.1.1.a: paired same-minute A/B of the cascade on a LOADED host, judged on CPU time not wall.

Usage: cascade-cpu-paired.py --a BASE_BIN --b NEW_BIN --url URL [--url URL] [--runs 5] [--out f.json]
Per run: process user+sys CPU (RUSAGE_CHILDREN delta, immune to preemption wait), the sum of the
`RENDER PHASE cpu_ms` of the stages that contain cascade work, and the cascade wall total_ms for
reference. A and B alternate within the same minute (order flipped each pair). The verdict is on user-CPU:
B is a movement only if median(B) < min(A) band; otherwise the null result stands.
"""
import argparse, json, os, re, resource, statistics, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
ANSI = re.compile(r"\x1b\[[0-9;]*m")


def psi():
    try:
        return float(open("/proc/pressure/cpu").readline().split("avg60=")[1].split()[0])
    except Exception:
        return -1.0


def one(binp, url, timeout=120):
    env = dict(os.environ, MANUK_RENDER_PHASES="1", MANUK_CASCADE_PROFILE="1")
    r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
    t0 = time.time()
    try:
        p = subprocess.run([binp, "render", url, "--gui-path"], env=env, capture_output=True, text=True,
                           errors="replace", timeout=timeout)
    except subprocess.TimeoutExpired:
        return None
    wall = time.time() - t0
    r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
    out = ANSI.sub("", p.stdout + p.stderr)
    casc_wall = 0.0; stage_cpu = 0.0; pend = 0.0; ok = False
    for l in out.splitlines():
        if "CASCADE PHASES" in l:
            m = re.search(r"total_ms=([\d.]+)", l); pend += float(m.group(1)) if m else 0
        elif "RENDER PHASE name=" in l:
            m = re.search(r"name=(\S+) ms=([\d.]+) cpu_ms=([\d.]+)", l)
            if m:
                if m.group(1) == "paint_raster": ok = True
                if pend > 0: stage_cpu += float(m.group(3)); casc_wall += pend
                pend = 0.0
    return dict(ok=ok and p.returncode == 0, wall=wall, user_ms=(r1.ru_utime - r0.ru_utime) * 1000,
                sys_ms=(r1.ru_stime - r0.ru_stime) * 1000, cascade_wall_ms=casc_wall,
                cascade_stage_cpu_ms=stage_cpu, psi60=psi())


def band(v):
    return (min(v), statistics.median(v), max(v)) if v else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--a", required=True); ap.add_argument("--b", required=True)
    ap.add_argument("--url", action="append", required=True)
    ap.add_argument("--runs", type=int, default=5); ap.add_argument("--out")
    a = ap.parse_args()
    res = []
    for url in a.url:
        runs = {"A": [], "B": []}
        for i in range(a.runs):
            order = [("A", a.a), ("B", a.b)] if i % 2 == 0 else [("B", a.b), ("A", a.a)]
            for k, b in order:
                r = one(b, url)
                if r and r["ok"]: runs[k].append(r)
                print(url, i, k, r and {x: round(y) for x, y in r.items() if x != "ok"}, file=sys.stderr, flush=True)
        row = dict(url=url, chrome_ver=os.environ.get("MANUK_CHROME_PIN", ""), runs=runs)
        for m in ("user_ms", "cascade_stage_cpu_ms", "cascade_wall_ms"):
            A = band([r[m] for r in runs["A"]]); B = band([r[m] for r in runs["B"]])
            row[m] = dict(A=A, B=B, movement=bool(A and B and B[1] < A[0]))
        res.append(row)
        print(json.dumps({k: v for k, v in row.items() if k != "runs"}), flush=True)
    if a.out: json.dump(res, open(a.out, "w"), indent=1)


if __name__ == "__main__":
    main()
