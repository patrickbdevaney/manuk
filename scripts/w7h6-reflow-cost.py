#!/usr/bin/env python3
"""W7.H6.1.a.a: per-reflow cascade/layout cost on a MANUK_NET_TRACE file, incremental on vs off.

Usage:
  MANUK_CHROME_PIN=145.0.7632.116 python3 scripts/w7h6-reflow-cost.py \
      --on /tmp/on1.tsv /tmp/on2.tsv /tmp/on3.tsv --off /tmp/off1.tsv /tmp/off2.tsv /tmp/off3.tsv \
      [--incr-log /tmp/on1.log] [--expect-incr-helps]

A forced reflow is a `cascade_pass` + `layout_pass` pair immediately followed by a `reflow\tforced`
line (page/src/lib.rs forced_reflow). Every other pair is a restyle or the initial layout.
Exits 1 when --expect-incr-helps is given and the median forced-cascade total with incremental ON
is not below the median with it OFF (the claim this node checks).
"""
import argparse
import os
import re
import statistics
import sys


def parse(path):
    pending = None
    passes = []  # (cascade_us, layout_us, caller_line, forced)
    cur = None
    for line in open(path, encoding="utf-8", errors="replace"):
        f = line.rstrip("\n").split("\t")
        if len(f) < 3:
            continue
        kind = f[1]
        if kind == "cascade_pass":
            cur = {"c": int(f[2]), "caller": f[3] if len(f) > 3 else "?"}
        elif kind == "layout_pass" and cur is not None:
            passes.append((cur["c"], int(f[2]), cur["caller"], False))
            cur = None
        elif kind == "reflow" and len(f) > 2 and f[2] == "forced" and passes:
            c, l, caller, _ = passes[-1]
            passes[-1] = (c, l, caller, True)
    return passes


def summarize(paths):
    rows = []
    for p in paths:
        ps = parse(p)
        forced = [x for x in ps if x[3]]
        rows.append({
            "file": os.path.basename(p),
            "passes": len(ps),
            "forced": len(forced),
            "forced_cascade_us": sum(x[0] for x in forced),
            "forced_layout_us": sum(x[1] for x in forced),
            "forced_median_us": statistics.median([x[0] + x[1] for x in forced]) if forced else 0,
            "all_cascade_us": sum(x[0] for x in ps),
        })
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--on", nargs="+", required=True)
    ap.add_argument("--off", nargs="+", required=True)
    ap.add_argument("--incr-log")
    ap.add_argument("--expect-incr-helps", action="store_true")
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN")
    if not pin:
        print("MANUK_CHROME_PIN unset: refusing to publish unpinned numbers", file=sys.stderr)
        return 2
    on, off = summarize(a.on), summarize(a.off)
    print(f"chrome_ver={pin}")
    print("arm\tfile\tpasses\tforced\tforced_cascade_us\tforced_layout_us\tforced_median_us\tall_cascade_us")
    for arm, rows in (("incr_on", on), ("incr_off", off)):
        for r in rows:
            print(f"{arm}\t{r['file']}\t{r['passes']}\t{r['forced']}\t{r['forced_cascade_us']}\t"
                  f"{r['forced_layout_us']}\t{r['forced_median_us']}\t{r['all_cascade_us']}")
    med_on = statistics.median([r["forced_cascade_us"] for r in on])
    med_off = statistics.median([r["forced_cascade_us"] for r in off])
    print(f"median forced_cascade_us: incr_on={med_on:.0f} incr_off={med_off:.0f} "
          f"ratio_off/on={med_off / med_on if med_on else float('nan'):.2f}")
    if a.incr_log:
        reasons = {}
        planned = 0
        for line in open(a.incr_log, encoding="utf-8", errors="replace"):
            m = re.match(r"INCR plan: full, (.*)", line)
            if m:
                key = re.sub(r"\d+", "N", m.group(1))[:60]
                reasons[key] = reasons.get(key, 0) + 1
            if "planned_roots=Some" in line:
                planned += 1
        print(f"incr fallback reasons (one incr_on run): {reasons}; incremental plans: {planned}")
    if a.expect_incr_helps and not med_on < med_off:
        print("GATE RED: incremental ON is not cheaper on forced reflows", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
