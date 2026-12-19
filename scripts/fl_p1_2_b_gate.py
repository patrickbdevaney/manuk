#!/usr/bin/env python3 -I
"""FL.P1.2.b gate: docs/sprint/fl/p1-2b/mix-ab.tsv is a pinned, interleaved, 3-rep A/B of the 81-call trace mix (27 calls per run,
3 runs per arm), and LIGHTPANDA-GAP.md section 7 cites it. A fabricated or unpinned row, a missing arm, a wrong call count, an
arm order that is not interleaved, or a missing doc section turns it red.
--mutate=pin|arms|count|order|doc go red on purpose (the red proof)."""
import os, sys, collections
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
tsv = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-2b/mix-ab.tsv")]
head, body = tsv[0], tsv[1:]
if mut == "pin": body[0][0] = "145.0.7632.999"
if mut == "arms": body = [r for r in body if not (r[1] == "3" and r[2] == "eager")]
if mut == "count": body[0][3] = "26"
if mut == "order": body[2][2], body[3][2] = "lazy", "eager"  # rep 2 runs lazy first: not interleaved
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
if mut == "doc": doc = doc.replace("## 7.", "## 7x.")
bad = []
rows = [r for r in body if r[1].isdigit()]
if any(r[0] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
arms = collections.defaultdict(list)
for r in rows: arms[r[2]].append((int(r[1]), r))
if set(arms) != {"lazy", "eager"} or any(len(v) != 3 or sorted(k for k, _ in v) != [1, 2, 3] for v in arms.values()):
    bad.append("need 3 reps of each arm (lazy, eager)")
if any(r[3] != "27" for r in rows): bad.append("a run is not the 27-call mix")
for rep in (1, 2, 3):
    pair = [r[2] for r in rows if int(r[1]) == rep]
    want = ["lazy", "eager"] if rep % 2 == 1 else ["eager", "lazy"]
    if pair != want: bad.append(f"rep {rep} not interleaved as {want}: got {pair}")
if not any(l.startswith("## 7.") for l in doc.splitlines()): bad.append("LIGHTPANDA-GAP.md has no section 7")
if pin not in doc: bad.append("doc lacks chrome_ver")
print("FAIL: " + "; ".join(bad) if bad else f"PASS ({len(rows)} rows, 3 interleaved reps per arm, chrome_ver {pin})")
sys.exit(1 if bad else 0)
