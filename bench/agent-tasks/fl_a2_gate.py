#!/usr/bin/env python3 -I
"""FL.A2 gate: fl_a2_gate.py MANUK.tsv PLAYWRIGHT.tsv  -> per-metric % below Playwright (3-run means), exit 1 unless
>=30% below on `total` (in+out+cache_create+cache_read, the context the model is billed to read every turn) AND manuk's
per-run pass counts are not >10 points under Playwright's. billed (in+out+cache_create) and USD are printed as well; they
are dominated by prompt-cache state (run 1 pays the system prompt), so they are reported but not what the bar reads."""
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
    if k == "total" and d < 0.30: ok = False
print(f"pass: manuk {a['pass']:.1%} vs playwright {b['pass']:.1%}")
if a["pass"] < b["pass"] - 0.10: ok = False
print("GATE", "GREEN" if ok else "RED"); sys.exit(0 if ok else 1)
