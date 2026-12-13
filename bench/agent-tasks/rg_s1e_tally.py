#!/usr/bin/env python3
"""RG.S1.e: is the RG.S1 AHEAD failure a regression? Pass tally per task per binary, interleaved x6.

  python3 -I bench/agent-tasks/rg_s1e_tally.py --pin 145.0.7632.116 --judge openai/gpt-oss-120b \
      --head HEAD.tsv --pre PRE.tsv [--tasks a,b,c,d] [--mutate-flip TASK]

HEAD.tsv = real_run.py --judge rows under the HEAD manuk-mcp; PRE.tsv = the same rows under the pre-RG.S1 binary
(9bf333bf2, the parent of dd79e2f9c). Exit 1 (no tally printed as a verdict) when any row carries a chrome_ver other than
--pin, a judge_model other than --judge, a judge_unavailable pass, a missing or duplicated run, or a row count other
than --runs per task per file. A task is REGRESSED only when HEAD has at least 2 fewer passes out of the 6 runs than
the pre-RG.S1 binary (the pre-registered rule in RG.S1.e's gate; the threshold is not tunable here).
--mutate-flip TASK flips one HEAD row in memory; the verdict for that task must change (the gate's red control).
"""
import argparse, collections, csv, sys

REGRESS_MARGIN = 2  # pre-registered: HEAD >= 2 passes of 6 below the old binary


def load(path, runs):
    rows = list(csv.DictReader(open(path), delimiter="\t"))
    return rows


def fail(msg):
    print("GATE-FAIL\t" + msg)
    sys.exit(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pin", required=True)
    ap.add_argument("--judge", required=True)
    ap.add_argument("--head", required=True)
    ap.add_argument("--pre", required=True)
    ap.add_argument("--tasks", default="gomail-8,networkin-3,networkin-4,opendining-8")
    ap.add_argument("--runs", type=int, default=6)
    ap.add_argument("--mutate-flip", default=None)
    a = ap.parse_args()
    tasks = a.tasks.split(",")
    binaries = {}
    for label, path in (("head", a.head), ("pre", a.pre)):
        rows = load(path, a.runs)
        per = collections.defaultdict(dict)
        for r in rows:
            if r["chrome_ver"] != a.pin:
                fail(f"{label} row {r['task']} run {r['run']} chrome_ver={r['chrome_ver']!r} != pin {a.pin!r}")
            if r["judge_model"] != a.judge:
                fail(f"{label} row {r['task']} run {r['run']} judge_model={r['judge_model']!r} != {a.judge!r}")
            if r["pass"] not in ("0", "1"):
                fail(f"{label} row {r['task']} run {r['run']} pass={r['pass']!r} (judge_unavailable or malformed)")
            if r["task"] not in tasks:
                continue
            if r["run"] in per[r["task"]]:
                fail(f"{label} duplicate {r['task']} run {r['run']}")
            per[r["task"]][r["run"]] = r["pass"] == "1"
        for t in tasks:
            if len(per[t]) != a.runs:
                fail(f"{label} {t} has {len(per[t])} rows, need {a.runs}")
        binaries[label] = per
    if a.mutate_flip:
        runs = binaries["head"][a.mutate_flip]
        k = sorted(runs)[0]
        runs[k] = not runs[k]
    print("task\tpre_pass\thead_pass\tdelta\tverdict")
    regressed = []
    for t in tasks:
        pre = sum(binaries["pre"][t].values())
        head = sum(binaries["head"][t].values())
        bad = pre - head >= REGRESS_MARGIN
        if bad:
            regressed.append(t)
        print(f"{t}\t{pre}/{a.runs}\t{head}/{a.runs}\t{head - pre:+d}\t{'REGRESSED' if bad else 'no-regression'}")
    print(f"chrome_ver\t{a.pin}")
    print(f"judge_model\t{a.judge}")
    print(f"regressed_tasks\t{','.join(regressed) or 'none'}")
    sys.exit(0)


if __name__ == "__main__":
    main()
