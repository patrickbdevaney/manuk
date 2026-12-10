#!/usr/bin/env python3
"""W7.H5.4.d: markdown table + summary for the paired reference-viewport control.
Usage: scripts/human-scorecard-paired-table.py <paired-rows.json> [--tsv]
Reads the output of scripts/human-scorecard-paired.py. For each engine PNG set (the frozen pass and the 720 pass)
it tallies classes under the frozen 1280x720 reference and under the 720 px reference, with the engine PNGs fixed.
Also counts reference captures that failed (no screenshot written) so noref flips caused by capture are visible."""
import json, sys
from collections import Counter

def main():
    rows = json.load(open(sys.argv[1]))
    idx = {(r["id"], r["run"], r["ref"], r["engine_from"]): r for r in rows}
    sites = sorted({r["id"] for r in rows})
    cat = {r["id"]: r["cat"] for r in rows}
    pin = rows[0]["chrome_ver"]
    print(f"chrome_ver={pin}; 52-site corpus, 3 runs; both reference variants captured back-to-back; engine PNGs fixed per column\n")
    flips_all = set()
    for eng in ("frozen", "720"):
        tf, t7 = Counter(), Counter(); changed = []
        for s in sites:
            cf = [idx[(s, r, "frozen", eng)]["cls"] for r in (1, 2, 3)]
            c7 = [idx[(s, r, "720", eng)]["cls"] for r in (1, 2, 3)]
            tf.update(cf); t7.update(c7)
            if cf != c7: changed.append(s)
        flips_all.update(changed)
        n = sum(tf.values())
        print(f"engine PNGs from the {eng} pass ({n} site-runs per reference):")
        print("  frozen 1280x720 ref: " + ", ".join(f"{c} {tf[c]} ({100*tf[c]/n:.1f}%)" for c in ("usable", "degraded", "broken", "noref")))
        print("  720 px ref:          " + ", ".join(f"{c} {t7[c]} ({100*t7[c]/n:.1f}%)" for c in ("usable", "degraded", "broken", "noref")))
        print(f"  sites whose class sequence differs between the two references: {len(changed)} of {len(sites)}: {' '.join(changed)}\n")
    noref = sorted({(r["id"], r["ref"]) for r in rows if r["cls"] == "noref"})
    print(f"(site, reference variant) pairs with no usable reference (Chrome wrote no PNG, or blank), over both engine sets: {len(noref)}: " + " ".join(f"{s}/{v}" for s, v in noref))
    print()
    print("| site | cat | frozen ref: engine A (frozen pass) r1/r2/r3 | 720 ref: engine A | frozen ref: engine B (720 pass) | 720 ref: engine B |")
    print("|---|---|---|---|---|---|")
    def cell(s, ref, eng):
        out = []
        for r in (1, 2, 3):
            x = idx[(s, r, ref, eng)]
            d = x["why"].split("D=")[1].split()[0] if "D=" in x["why"] else ""
            out.append(x["cls"][:4] + (" " + d if d else ""))
        return " / ".join(out)
    for s in sites:
        print(f"| {s} | {cat[s]} | {cell(s, 'frozen', 'frozen')} | {cell(s, '720', 'frozen')} | {cell(s, 'frozen', '720')} | {cell(s, '720', '720')} |")

if __name__ == "__main__":
    main()
