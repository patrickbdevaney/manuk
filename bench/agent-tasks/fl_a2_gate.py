#!/usr/bin/env python3 -I
"""FL.A2 gate (FL.A2.a, node gate: billed AND total): fl_a2_gate.py MANUK.tsv PLAYWRIGHT.tsv -> per-metric % below
Playwright (3-run means). Exit 0 only if BOTH `billed` (in+out+cache_create) AND `total` (in+out+cache_create+cache_read)
are >=30% below Playwright, AND manuk's per-run pass mean is not >10 points under Playwright's. USD is printed, not gated.
The row must name the failing metric(s); the printout does. Measure both arms warm: the Claude prompt cache is cold on the
first run of every run_arm.py PROCESS (measured 2026-12-22: run 1 cache_create ~11k/task, runs 2-4 ~2.5-3k), so run the arm in
one process with --runs 4, keep run 1 as the discarded warmup, and gate on runs 2-4."""
import csv, sys, collections, statistics as st
def load(p):
    R = list(csv.DictReader(open(p), delimiter="\t")); runs = collections.defaultdict(list)
    for r in R: runs[r["run"]].append(r)
    g = lambda r, ks: sum(int(r[k] or 0) for k in ks)
    m = {"billed": ("input_tokens", "output_tokens", "cache_create_tokens"), "total": ("input_tokens", "output_tokens", "cache_create_tokens", "cache_read_tokens")}
    out = {k: st.mean(st.mean(g(r, ks) for r in v) for v in runs.values()) for k, ks in m.items()}
    out["usd"] = st.mean(st.mean(float(r["cost_usd"]) for r in v) for v in runs.values())
    out["pass"] = st.mean(sum(r["pass"] == "1" for r in v) / len(v) for v in runs.values())
    return out
a, b = load(sys.argv[1]), load(sys.argv[2]); ok = True
for k in ("billed", "total", "usd"):
    d = 1 - a[k] / b[k]; print(f"{k}: manuk {a[k]:,.4g} vs playwright {b[k]:,.4g} -> {d:+.1%} below")
    if k in ("billed", "total") and d < 0.30: ok = False; print(f"  FAILS 30% bar: {k}")
print(f"pass: manuk {a['pass']:.1%} vs playwright {b['pass']:.1%}")
if a["pass"] < b["pass"] - 0.10: ok = False
print("GATE", "GREEN" if ok else "RED"); sys.exit(0 if ok else 1)
