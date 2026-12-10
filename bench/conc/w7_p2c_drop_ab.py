#!/usr/bin/env python3 -I
"""W7.P2.c: does the per-navigation malloc_trim (MANUK_DROP_BEFORE_LOAD=1, the drop-first order in
agent/src/lib.rs build_loaded) cost p50 ms/call?

Arms: MANUK_DROP_BEFORE_LOAD=1 (drop-first, shipped default) vs =0 (old order), arm 'engine-proc-full'.
N in {1,5}; RUNS repeats; within each (run, N) the two arms run back-to-back in a seeded random order
(interleaved, so host load drifts hit both arms alike). Every cell goes through the same caged harness
(bench/conc/harness.py caged_cell, an 8 GB systemd scope), one TSV row per cell, plus the host load.

Usage: MANUK_CHROME_PIN=<pin> python3 -I bench/conc/w7_p2c_drop_ab.py --out docs/sprint/w7/p2c/drop-ab.tsv
       add --selfcheck to print the env seen by a caged child (proves the env var reaches the cell).
"""
import argparse, json, os, random, statistics, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE); sys.path.append(os.path.join(ROOT, "scripts"))
import harness  # noqa: E402  (caged_cell, pin, COLS, CAGE)

ARMS = {"drop1": "1", "drop0": "0"}  # label -> MANUK_DROP_BEFORE_LOAD value
NS = [1, 5]
OUT_COLS = ["chrome_ver", "commit", "variant", "drop_before_load", "n", "run", "order_slot",
            "host_load1_before", "host_load1_after", "p50_ms", "p95_ms", "actions", "success", "peak_pss_mb", "wall_s", "infra"]


def selfcheck():
    """Prove the env var set in this process reaches a child inside the cage (else the A/B is void)."""
    res = {}
    for v in ("1", "0"):
        env = dict(os.environ, MANUK_DROP_BEFORE_LOAD=v)
        p = subprocess.run(harness.CAGE + ["sh", "-c", "echo $MANUK_DROP_BEFORE_LOAD"], capture_output=True, text=True, env=env, timeout=120)
        res[v] = p.stdout.strip()
    ok = res == {"1": "1", "0": "0"}
    print(f"selfcheck env through cage: {res} -> {'OK' if ok else 'BROKEN'}")
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--seed", default="p2c")
    ap.add_argument("--selfcheck", action="store_true")
    a = ap.parse_args()
    pin = harness.pin()
    if a.selfcheck and not selfcheck():
        sys.exit("refusing: env does not reach the cage")
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    new = not os.path.exists(a.out)
    with open(a.out, "a") as f:
        if new: f.write("\t".join(OUT_COLS) + "\n")
        for run in range(1, a.runs + 1):
            for n in NS:
                labels = list(ARMS); random.Random(f"{a.seed}-{run}-{n}").shuffle(labels)  # interleave arm order per block
                for slot, label in enumerate(labels):
                    os.environ["MANUK_DROP_BEFORE_LOAD"] = ARMS[label]
                    load0 = os.getloadavg()[0]
                    r = harness.caged_cell("engine-proc-full", n, run)
                    load1 = os.getloadavg()[0]
                    row = dict(chrome_ver=pin, commit=harness.commit(), variant=label, drop_before_load=ARMS[label], n=n, run=run,
                               order_slot=slot, host_load1_before=round(load0, 2), host_load1_after=round(load1, 2))
                    if "infra" in r:
                        row.update(infra=r["infra"][:200]); f.write("\t".join(str(row.get(c, "")) for c in OUT_COLS) + "\n"); f.flush()
                        print("INFRA", row, file=sys.stderr, flush=True); continue
                    row.update(p50_ms=r["p50_ms"], p95_ms=r["p95_ms"], actions=r["actions"], success=r["success"], peak_pss_mb=r["peak_pss_mb"], wall_s=r["wall_s"], infra="")
                    f.write("\t".join(str(row[c]) for c in OUT_COLS) + "\n"); f.flush()
                    print(f"{label} N={n} run={run} p50={r['p50_ms']}ms p95={r['p95_ms']}ms load={load0:.2f}->{load1:.2f} success={r['success']}", flush=True)


if __name__ == "__main__":
    main()
