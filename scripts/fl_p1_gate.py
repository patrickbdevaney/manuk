#!/usr/bin/env python3 -I
"""FL.P1 gate: LIGHTPANDA-GAP.md exists, its raw rows are pinned and pass the stage sum check, every lever row it names is in
GRAPH.tsv, and the doc states either that projections reach the bar or the shortfall. --mutate=pin|row|shortfall go red."""
import csv, os, sys, re
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
if mut == "shortfall": doc = doc.replace("shortfall", "")
rows = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1/attrib-now.tsv")][1:]
if mut == "pin": rows[0][0] = "0"
ids = {l.split("\t")[0] for l in open(f"{R}/docs/sprint/GRAPH.tsv")}
need = [f"FL.P1.{k}" for k in range(1, 8)]
if mut == "row": need.append("FL.P1.99")
bad = []
if any(r[0] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
if sum(1 for r in rows if len(r) > 4 and r[4] == "PASS") != 3: bad.append("sum check not PASS x3")
bad += [f"missing graph row {i}" for i in need if i not in ids]
if "shortfall" not in doc and "reach the bar" not in doc: bad.append("doc states neither shortfall nor bar reached")
if pin not in doc: bad.append("doc lacks chrome_ver")
print("FAIL: " + "; ".join(bad) if bad else "PASS"); sys.exit(1 if bad else 0)
