#!/usr/bin/env python3
"""DRIVE.0: manuk vs Chrome+Playwright on the frozen 40-task suite, per-task table and success-ratio 3-run band.

  drive0_report.py MANUK.tsv PLAYWRIGHT.tsv            print the report (markdown)
  drive0_report.py MANUK.tsv PLAYWRIGHT.tsv --check DOC
                                                       gate: both files are complete (40 frozen tasks x 3 runs, one
                                                       suite hash, the pinned chrome_ver, one model, no harness errors)
                                                       and DOC carries the ratio line recomputed from them

  drive0_report.py --slice heldout|external MANUK.tsv PLAYWRIGHT.tsv [--check DOC]
                                                       DRIVE.0.a: the same report for the pre-registered held-out slice
                                                       (suite-v1-heldout.json, 30 tasks) or the external slice
                                                       (suite-v1-external.json, 14 tasks); the suite hash is that file's
                                                       sha256. The default (no --slice) is the own 40-task suite, unchanged.

Exit 1 on any violation. Run with `python3 -I`. Requires MANUK_CHROME_PIN.
"""
import collections, csv, hashlib, json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import verify  # noqa: E402

ARMS = ("manuk", "playwright")
SLICES = {"heldout": "suite-v1-heldout.json", "external": "suite-v1-external.json"}
SLICE_SIZE = {"heldout": 30, "external": 14}  # frozen task counts; a edited file fails the check


def slice_tasks(name):
    """(task ids, suite hash) of a DRIVE.0.a slice, read from its frozen file."""
    path = os.path.join(HERE, SLICES[name])
    return [t["id"] for t in json.load(open(path))["tasks"]], hashlib.sha256(open(path, "rb").read()).hexdigest()


def load(path, arm, tasks, suite, pin):
    with open(path) as f:
        rows = list(csv.DictReader(f, delimiter="\t", quoting=csv.QUOTE_NONE))
    bad = []
    for r in rows:
        if (r["arm"], r["suite_hash"], r["chrome_ver"]) != (arm, suite, pin):
            bad.append(f"{arm} {r['task']} run{r['run']}: arm/suite/chrome_ver is not {arm}/{suite[:8]}/{pin}")
        if not r["input_tokens"]:  # no result event: the harness broke, this is not a measured task failure
            bad.append(f"{arm} {r['task']} run{r['run']}: no measurement ({(r['reasons'] or '')[:80]})")
    runs = sorted({int(r["run"]) for r in rows})
    seen = collections.Counter((r["task"], int(r["run"])) for r in rows)
    want = {(t, n) for t in tasks for n in runs}
    if len(runs) != 3 or set(seen) != want or any(v != 1 for v in seen.values()):
        bad.append(f"{arm}: want {len(tasks)} tasks x 3 runs exactly once, got {len(rows)} rows, runs {runs}, "
                   f"{len(want - set(seen))} missing, {sum(v - 1 for v in seen.values())} duplicated")
    return rows, runs, bad


def main():
    args = sys.argv[1:]
    doc = None
    if "--check" in args:
        i = args.index("--check")
        doc = args[i + 1]
        del args[i:i + 2]
    slice_name = None
    if "--slice" in args:
        i = args.index("--slice")
        slice_name = args[i + 1]
        del args[i:i + 2]
        if slice_name not in SLICES:
            sys.exit(f"refusing: --slice must be one of {sorted(SLICES)}")
    pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("refusing: MANUK_CHROME_PIN unset")
    if slice_name:
        tasks, suite = slice_tasks(slice_name)
        want_n = SLICE_SIZE[slice_name]
    else:
        tasks = [t["id"] for t in verify.load(False)]
        suite = verify.suite_hash()
        want_n = 40
    data, bad = {}, [] if len(tasks) == want_n else [f"frozen suite has {len(tasks)} tasks, not {want_n}"]
    for arm, path in zip(ARMS, args):
        rows, runs, b = load(path, arm, tasks, suite, pin)
        data[arm] = (rows, runs)
        bad += b
    if bad:
        print("\n".join(bad[:12]), file=sys.stderr)
        sys.exit(1)

    per_run, per_task, cost = {}, {}, {}
    for arm, (rows, runs) in data.items():
        per_run[arm] = [sum(int(r["pass"]) for r in rows if int(r["run"]) == n) for n in runs]
        per_task[arm] = {t: "".join("P" if r["pass"] == "1" else "F" for r in sorted(
            (r for r in rows if r["task"] == t), key=lambda r: int(r["run"]))) for t in tasks}
        tok = sum(sum(int(r[c]) for c in ("input_tokens", "output_tokens", "cache_read_tokens", "cache_create_tokens"))
                  for r in rows)
        cost[arm] = (tok / len(rows), sum(float(r["cost_usd"]) for r in rows), sum(float(r["seconds"]) for r in rows) / len(rows))
    ratios = [m / c for m, c in zip(per_run["manuk"], per_run["playwright"])]
    passed = {a: [t for t in tasks if per_task[a][t].count("P") >= 2] for a in ARMS}
    pooled = sum(per_run["manuk"]) / sum(per_run["playwright"])
    label = f"; slice={slice_name}" if slice_name else ""
    ratio_line = (f"**manuk/Chrome success ratio: {min(ratios):.3f}–{max(ratios):.3f}** (3-run band; pooled {pooled:.3f}; "
                  f"chrome_ver={pin}{label})")
    if doc:
        with open(doc) as f:
            if ratio_line not in f.read():
                print(f"{doc} does not carry the recomputed line: {ratio_line}", file=sys.stderr)
                sys.exit(1)
        print(f"DRIVE0 OK: {ratio_line}")
        return

    print(ratio_line)
    print(f"\n| arm | passes per run (of {len(tasks)}) | tasks passing >=2/3 | mean tokens/run | total cost USD | mean seconds/run |")
    print("|---|---|---|---|---|---|")
    for a in ARMS:
        print(f"| {a} | {', '.join(map(str, per_run[a]))} | {len(passed[a])} | {cost[a][0]:.0f} | {cost[a][1]:.3f} | {cost[a][2]:.1f} |")
    print("\n## Per task (one letter per run, in run order)\n\n| task | manuk | chrome+playwright |\n|---|---|---|")
    for t in tasks:
        print(f"| {t} | {per_task['manuk'][t]} | {per_task['playwright'][t]} |")
    print("\n## Failed rows\n")
    for a, (rows, _) in data.items():
        for r in rows:
            if r["pass"] != "1":
                print(f"- {a} {r['task']} run{r['run']}: {r['reasons'][:200]} | turns {r['turns']} | answer: {r['answer'][:300]}")


if __name__ == "__main__":
    main()
