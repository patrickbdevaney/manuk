#!/usr/bin/env python3 -I
"""FL.A1 report: per-arm pass per run (the band), per-flow verdict (pass iff >=2 of 3 runs), engine-attributed failures
(manuk fails, Chrome passes), control checks. usage: report.py RESULTS.tsv [--mutant-click MUT.tsv] [--mutant-restart MUT.tsv]"""
import csv, collections, pathlib, sys
HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE)]
import flows
CLASS = {  # engine-attributed failure class per flow (assigned from the traces; each opens a follow-up row)
}
def load(p): return list(csv.DictReader(open(p), delimiter="\t"))
def main():
    rows = load(sys.argv[1]); fam = {f["id"]: f["family"] for f in flows.FLOWS}; title = {f["id"]: f["title"] for f in flows.FLOWS}
    arms = sorted({r["arm"] for r in rows}); runs = sorted({int(r["run"]) for r in rows}); out = []
    ver = {r["chrome_ver"] for r in rows}
    out.append(f"chrome_ver={','.join(sorted(ver))}; flows={len({r['flow'] for r in rows})}; runs={len(runs)}")
    for a in arms:
        per = [sum(int(r["pass"]) for r in rows if r["arm"] == a and int(r["run"]) == k) for k in runs]
        out.append(f"{a}: passes per run {per} of {len({r['flow'] for r in rows})}  band [{min(per)}-{max(per)}]")
    ok = {}
    for r in rows: ok.setdefault((r["arm"], r["flow"]), []).append(int(r["pass"]))
    verdict = {k: sum(v) >= 2 for k, v in ok.items()}
    unstable = sorted(f for (a, f), v in ok.items() if 0 < sum(v) < len(v))
    out.append(f"flow verdict (>=2 of 3 runs): " + ", ".join(f"{a} {sum(1 for (x, f), v in verdict.items() if x == a and v)}" for a in arms))
    out.append(f"unstable flows (mixed across runs): {unstable}")
    if "manuk" in arms and "playwright" in arms:
        eng = sorted(f for f in fam if not verdict[("manuk", f)] and verdict[("playwright", f)])
        both = sorted(f for f in fam if not verdict[("manuk", f)] and not verdict[("playwright", f)])
        chonly = sorted(f for f in fam if verdict[("manuk", f)] and not verdict[("playwright", f)])
        out.append(f"ENGINE-ATTRIBUTED (manuk fails, Chrome passes): {len(eng)}")
        by = collections.defaultdict(list)
        for f in eng: by[fam[f]].append(f)
        for k, v in sorted(by.items()): out.append(f"  {k}: " + ", ".join(f"{f} ({title[f]})" for f in v))
        out.append(f"both fail ({len(both)}): {both}"); out.append(f"manuk passes, Chrome fails ({len(chonly)}): {chonly}")
        for a in ("manuk", "playwright"):
            fams = collections.defaultdict(lambda: [0, 0])
            for f in fam:
                fams[fam[f]][1] += 1; fams[fam[f]][0] += int(verdict[(a, f)])
            out.append(f"{a} by family: " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in sorted(fams.items())))
    # controls
    args = sys.argv[2:]
    if "--mutant-click" in args:
        m = load(args[args.index("--mutant-click") + 1]); clk = {f["id"] for f in flows.FLOWS if any(s[0] == "click" for s in f["steps"])}
        bad = sorted(r["flow"] for r in m if r["flow"] in clk and int(r["pass"]))
        out.append(f"CONTROL skip_click: flows with a click step that still pass = {bad} (must be empty); passes {sum(int(r['pass']) for r in m)}/{len(m)} (all without a click step)")
    if "--mutant-restart" in args:
        m = {r["flow"]: int(r["pass"]) for r in load(args[args.index("--mutant-restart") + 1])}
        out.append(f"CONTROL no_restart: A02 pass={m.get('A02')} (must be 0)")
    print("\n".join(out))
main()
