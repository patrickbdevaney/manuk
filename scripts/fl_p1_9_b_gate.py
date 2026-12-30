#!/usr/bin/env python3 -I
"""FL.P1.9.b gate: docs/sprint/fl/p1-9/ask-attrib.tsv is a pinned 3-run per-call split of the `type` call's two costs outside the session's own
stages. Recomputed from the rows: EVERY call closes, |ask_overhead - sum(ask_*)| <= 0.5 ms and |webmcp_poll - sum(poll_*)| <= 0.5 ms; every
named column is present; and LIGHTPANDA-GAP.md section 7.7 names the stage with the largest median-of-run-medians, in bold, with that figure.
--mutate=<stage> leaves that stage out of the sum (red for the stages larger than 0.5 ms); --mutate=col:<stage> removes its column (red for any
stage); --mutate=pin|runs|doc break those."""
import os, sys, collections, statistics
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), "")
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN unset")
GROUPS = {"ask_overhead": ["ask_queue_busy", "ask_queue_wake", "ask_hub_pre", "ask_phase_flush", "ask_call_rest", "ask_hub_post", "ask_reply_wake"],
          "webmcp_poll": ["poll_queue_busy", "poll_queue_wake", "poll_hub_pre", "poll_settle", "poll_list_read", "poll_call_rest",
                          "poll_hub_post", "poll_reply_wake"]}
SUB = [s for v in GROUPS.values() for s in v]
lines = [l.rstrip("\n").split("\t") for l in open(f"{R}/docs/sprint/fl/p1-9/ask-attrib.tsv")]
head = lines[0]; rows = [dict(zip(head, l)) for l in lines[1:]]
if mut.startswith("col:"):
    head = [h for h in head if h != mut[4:]]
    for r in rows: r.pop(mut[4:], None)
if mut == "pin": rows[0]["chrome_ver"] = "145.0.7632.999"
if mut == "runs": rows = [r for r in rows if r["run"] != "3"]
doc = open(f"{R}/docs/sprint/fl/LIGHTPANDA-GAP.md").read()
sec = doc.partition("\n## 7.7.")[2].partition("\n## ")[0]
if mut == "doc": sec = sec.replace("**", "")
bad = []
if any(r["chrome_ver"] != pin for r in rows): bad.append("unpinned or different chrome_ver rows")
runs = collections.defaultdict(list)
for r in rows: runs[r["run"]].append(r)
if sorted(runs) != ["1", "2", "3"] or any(len(v) < 10 for v in runs.values()): bad.append("need runs 1,2,3 of >= 10 calls")
missing = [s for s in list(GROUPS) + SUB if s not in head]
if missing: bad.append(f"missing columns {missing}")
worst = 0.0
if not missing:
    for parent, subs in GROUPS.items():
        res = [abs(float(r[parent]) - sum(float(r[s]) for s in subs if s != mut)) for r in rows]
        worst = max(worst, max(res))
        if max(res) > 0.5: bad.append(f"{parent}: {sum(x > 0.5 for x in res)} of {len(res)} calls do not close (worst {max(res):.2f} ms)")
    med = {s: statistics.median(statistics.median(float(r[s]) for r in v) for v in runs.values()) for s in SUB}
    top = max(med, key=med.get)
    if f"**{top}** at **{med[top]:.2f} ms**" not in sec: bad.append(f"section 7.7 does not name the top stage {top} at {med[top]:.2f} ms")
if pin not in sec: bad.append("section 7.7 lacks chrome_ver")
print("FAIL: " + "; ".join(bad) if bad else f"PASS ({len(rows)} calls close within {worst:.3f} ms, top {top} {med[top]:.2f} ms, chrome_ver {pin})")
sys.exit(1 if bad else 0)
