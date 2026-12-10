#!/usr/bin/env python3 -I
"""W7.P2.c gate: per N, the p50 ms/call band (min..max over runs) of the drop-first arm (MANUK_DROP_BEFORE_LOAD=1)
vs the old-order arm (=0). Exit 0 = every N's two bands overlap (no measurable p50 cost of the trim at this noise).
Exit 1 = some N's bands are disjoint: the cost is outside run-to-run noise and must be reported with numbers
(and the follow-up W7.P2.c.a, trim only above a heap threshold, opened).

--mutate  rewrites the drop-first arm's p50 values 1.6x (a deliberately slower arm) before judging; the gate must then
          exit 1. A gate that cannot go red is not a gate.
--tsv F   input (default docs/sprint/w7/p2c/drop-ab.tsv). Rows with a non-empty infra column are ignored and counted.
"""
import csv, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))


def bands(rows, mutate=False):
    out = {}
    for r in rows:
        if r["infra"]:
            continue
        v = float(r["p50_ms"])
        if mutate and r["drop_before_load"] == "1":
            v *= 1.6
        out.setdefault((int(r["n"]), r["drop_before_load"]), []).append((v, r["chrome_ver"], float(r["host_load1_before"])))
    return out


def main():
    mutate = "--mutate" in sys.argv
    path = sys.argv[sys.argv.index("--tsv") + 1] if "--tsv" in sys.argv else os.path.join(ROOT, "docs/sprint/w7/p2c/drop-ab.tsv")
    rows = list(csv.DictReader(open(path), delimiter="\t"))
    infra = sum(1 for r in rows if r["infra"])
    chrome = {r["chrome_ver"] for r in rows if not r["infra"]}
    if len(chrome) != 1:
        print(f"refusing: chrome_ver not single-valued: {chrome}"); sys.exit(2)
    b = bands(rows, mutate)
    disjoint = []
    for n in sorted({k[0] for k in b}):
        d1 = [x[0] for x in b.get((n, "1"), [])]; d0 = [x[0] for x in b.get((n, "0"), [])]
        if not d1 or not d0:
            print(f"N={n}: missing arm rows (drop1={len(d1)} drop0={len(d0)})"); disjoint.append(n); continue
        lo1, hi1 = min(d1), max(d1); lo0, hi0 = min(d0), max(d0)
        med1, med0 = sorted(d1)[len(d1) // 2], sorted(d0)[len(d0) // 2]
        overlap = max(lo1, lo0) <= min(hi1, hi0)
        load1 = sum(x[2] for x in b[(n, "1")]) / len(b[(n, "1")]); load0 = sum(x[2] for x in b[(n, "0")]) / len(b[(n, "0")])
        print(f"N={n}: drop-first p50 band [{lo1:.1f}-{hi1:.1f}] med {med1:.1f} (k={len(d1)}, load~{load1:.1f}) | "
              f"old-order p50 band [{lo0:.1f}-{hi0:.1f}] med {med0:.1f} (k={len(d0)}, load~{load0:.1f}) | "
              f"delta med {med1 - med0:+.1f} ms | {'OVERLAP' if overlap else 'DISJOINT'}")
        if not overlap: disjoint.append(n)
    print(f"chrome_ver={next(iter(chrome))} infra_rows_ignored={infra}" + (" [MUTANT drop-first x1.6]" if mutate else ""))
    verdict = "PASS (bands overlap at every N)" if not disjoint else f"FAIL (disjoint at N={disjoint}: cost outside noise, report + follow-up)"
    print(verdict); sys.exit(0 if not disjoint else 1)


if __name__ == "__main__":
    main()
