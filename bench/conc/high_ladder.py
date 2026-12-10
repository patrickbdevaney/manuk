#!/usr/bin/env python3 -I
"""CONC.5.a: capacity ladder ABOVE N=100 for the engine arms (docs/sprint/CONCURRENCY.md, CONC.5 section).

Plan (pre-registered in GRAPH CONC.5.a): re-check engine-proc-full at N=100 (3 caged runs), then for each of
engine-fork, engine-proc-lean, engine-proc-full climb N = 125, 150, 200, 300. Every (arm, N) gets 3 caged runs
in the 8 GB cage. N is 'ok' when the mean real-page success over its runs is >= 1.00 - 0.05; a cell the cage
killed (INFRA) counts as success 0, as in bisect.py. An arm stops at its first 'bad' N, so its bracket is
[lo, hi): lo = last ok N, hi = first bad N (or open-ended '>=300' when 300 holds).

Output (OUT.tsv, default docs/sprint/conc5/capacity-high.tsv): one row per surviving cell, the harness COLS plus
bin_sha256. The harness's commit() reads the MAIN tree's HEAD, which is NOT the binary's commit, so the commit column
is overwritten with BIN_COMMIT. Infra cells go to OUT.tsv.infra, brackets to OUT.tsv.brackets (JSON lines).

usage (from outside bench/conc, because bisect.py shadows stdlib bisect):
  MANUK_CHROME_PIN=145.0.7632.116 MANUK_MCP_BIN=/tmp/manuk-mcp-conc5 python3 -I /abs/path/bench/conc/high_ladder.py [OUT.tsv]
"""
import hashlib, json, os, statistics as st, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import harness as H

REAL = ("rfc", "w3c", "mdn")
BIN_COMMIT = "32299c4e"          # the commit the binary was built from (CONC.5)
TOL = 0.05
RECHECK = [("engine-proc-full", 100)]
LADDER = {  # arm -> N values to climb, in order
    "engine-fork": [125, 150, 200, 300],
    "engine-proc-lean": [125, 150, 200, 300],
    "engine-proc-full": [125, 150, 200, 300],
}
RUNS = 3
HEADER = H.COLS + ["bin_sha256", "real_success"]


def real(r):
    pt = r["per_trace"]
    return sum(int(pt[t].split("/")[0]) for t in REAL) / sum(int(pt[t].split("/")[1]) for t in REAL)


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def touch():
    # the watchdog watches .git/sprint-working; a long ladder must keep it alive
    try: os.utime(os.path.normpath(os.path.join(ROOT, ".git", "sprint-working")))
    except OSError: pass


ROOT = os.path.dirname(os.path.dirname(HERE))


def cell(arm, n, run, out, sha, log):  # sha: the sha256 of the single binary this invocation measures
    touch()
    try:
        r = H.caged_cell(arm, n, run)
    except subprocess.TimeoutExpired as e:  # a cell that ran past the harness timeout is an infra cell too
        r = dict(chrome_ver=H.pin(), commit=BIN_COMMIT, arm=arm, n=n, run=run, infra=f"timeout: {e}")
    r["commit"] = BIN_COMMIT
    if "infra" in r:
        r["bin_sha256"] = sha
        with open(out + ".infra", "a") as f: f.write(json.dumps(r) + "\n")
        val = 0.0
        print(f"INFRA {arm} N={n} run={run}: {r['infra'][:120]!r}", flush=True)
    else:
        val = real(r)
        with open(out, "a") as f: f.write(H.tsv(r) + "\t" + sha + "\t" + f"{val:.4f}" + "\n")
        print(f"{arm} N={n} run={run} real_success={val:.3f} peak_pss_mb={r.get('peak_pss_mb')} oom_kill={r.get('oom_kill')}", flush=True)
    log.append(val)


def bracket(arm, n, vals, lo, out, sha):
    mean = st.mean(vals)
    ok = mean >= 1.0 - TOL
    rec = {"arm": arm, "n": n, "runs": len(vals), "mean_real_success": round(mean, 4), "ok": ok,
           "lo": n if ok else lo, "hi": None if ok else n, "chrome_ver": H.pin(), "commit": BIN_COMMIT, "bin_sha256": sha}
    with open(out + ".brackets", "a") as f: f.write(json.dumps(rec) + "\n")
    print(f"== {arm} N={n} mean {mean:.3f} -> {'ok' if ok else 'bad'}", flush=True)
    return ok


def recorded(out):
    """brackets already written by an earlier (interrupted) invocation: (arm, n) -> record"""
    if not os.path.exists(out + ".brackets"): return {}
    return {(b["arm"], int(b["n"])): b for b in map(json.loads, open(out + ".brackets")) if b.get("chrome_ver") == H.pin()}


def main(out):
    bin_path = H.mcp_bin()
    sha = sha256(bin_path)
    # the CONC.5 build recorded sha256 3005846f33b39ebf...; a rebuild from the same commit may differ in bytes, so record it either way
    print(f"binary {bin_path} sha256 {sha} (CONC.5 recorded 3005846f33b39ebf: {'MATCH' if sha.startswith('3005846f33b39ebf') else 'DIFFERS'}) chrome_ver {H.pin()}", flush=True)
    if not os.path.exists(out): open(out, "w").write("\t".join(HEADER) + "\n")
    done = recorded(out)  # resume: a bracket already written is not re-run (its rows are already in OUT.tsv)
    # 1) re-check the N=100 full cells (1 of 3 was cage-killed in the CONC.5 ladder)
    recheck_ok = {}
    for arm, n in RECHECK:
        if (arm, n) in done:
            recheck_ok[arm] = done[(arm, n)]["ok"]; print(f"resume: {arm} N={n} already bracketed ok={recheck_ok[arm]}", flush=True); continue
        vals = []
        for run in range(1, RUNS + 1):
            cell(arm, n, run, out, sha, vals)
        recheck_ok[arm] = bracket(arm, n, vals, 100, out, sha)
    # 2) climb above 100; an arm stops at its first bad N. An arm whose N=100 re-check is bad has no capacity above 100 to find.
    for arm, ns in LADDER.items():
        if arm in recheck_ok and not recheck_ok[arm]:
            print(f"SKIP ladder {arm}: N=100 re-check is bad, so its capacity is below 100 (bracket hi=100)", flush=True)
            continue
        lo, hi = 100, None  # 100 is known ok (CONC.5 grid, 1.00 / 0.99 / 1.00 real success)
        for n in ns:
            if (arm, n) in done:
                ok = done[(arm, n)]["ok"]; print(f"resume: {arm} N={n} already bracketed ok={ok}", flush=True)
            else:
                vals = []
                for run in range(1, RUNS + 1):
                    cell(arm, n, run, out, sha, vals)
                ok = bracket(arm, n, vals, lo, out, sha)
            if not ok:
                hi = n
                break
            lo = n
        print(f"BRACKET {arm}: [{lo},{hi if hi is not None else 'open'}) (open = every N in {ns} held)", flush=True)
    print("DONE", flush=True)


if __name__ == "__main__":
    main(os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "docs/sprint/conc5/capacity-high.tsv")))
