#!/usr/bin/env python3
"""W7.T1.c: test262 % and snapshot_ms for SpiderMonkey and V8 (pinned d8), 3 runs each, appended to JS-SCORECARD.tsv.
SM test262 = shipped `target/release/manuk-wpt test262`; V8 test262 = bench/js-scorecard/t262-d8 (same test262.rs
frontmatter/skip/assemble/verdict code by path include, one fresh d8 process per subtest, 10 s cap).
snapshot_ms: SM = fork-probe quiesced child fork ms (a loaded page process forked); V8 = new isolate from the builtin
startup snapshot (d8 Worker create+first message+terminate, mean of 50). NOT the same operation: see JS-SCORECARD.md.
usage: python3 -I t262.py --root TEST262_DIR [--runs 3] [--limit N] [--out TSV] [--selfcheck]
"""
import sys, os, re, subprocess, argparse, statistics
HERE = os.path.dirname(os.path.abspath(__file__)); REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
ap = argparse.ArgumentParser()
ap.add_argument("--root", required=True); ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--limit", type=int, default=0)
ap.add_argument("--d8", default=os.path.expanduser("~/.cache/manuk-d8/14.5.201/d8"))
ap.add_argument("--out", default=os.path.join(REPO, "docs/sprint/w7/JS-SCORECARD.tsv"))
ap.add_argument("--selfcheck", action="store_true", help="red arm: V8 arm with --mutate-verdict must NOT equal the real number")
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN must be set")
WPT = os.path.join(REPO, "target/release/manuk-wpt"); T = os.path.join(HERE, "t262-d8/target/release/t262-d8")
FP = os.path.join(REPO, "target/release/fork-probe")
lim = ["--limit", str(a.limit)] if a.limit else []

def pcts(out):
    ex = re.search(r"PASS \(of executed\):\s+([\d.]+)%", out); de = re.search(r"PASS \(of defined\):\s+([\d.]+)%", out)
    n = re.search(r"EXECUTED (\d+)", out)
    assert ex and de and n, "no test262 result in output: " + out[:300]
    assert int(n.group(1)) > 100, "engine executed too few subtests"
    return float(de.group(1)), float(ex.group(1)), int(n.group(1))

def sm():
    return pcts(subprocess.run([WPT, "test262", "--root", a.root] + lim, capture_output=True, text=True, check=True).stdout)
def v8(extra=()):
    return pcts(subprocess.run([T, "--d8", a.d8, "--root", a.root] + lim + list(extra), capture_output=True, text=True, check=True).stdout)
def sm_snap():
    o = subprocess.run([FP, os.path.join(REPO, "agent/tests/fixtures/fork_probe.html"), "8", "quiesced"],
                       capture_output=True, text=True, check=True).stdout.splitlines()[1:]
    us = [int(l.split("\t")[4]) for l in o if l.endswith("EXIT(0)")]
    assert len(us) == 8, f"fork-probe: {len(us)}/8 children exited 0"
    return statistics.mean(us) / 1000
def v8_snap():
    o = subprocess.run([a.d8, os.path.join(HERE, "v8-snapshot.js")], capture_output=True, text=True, check=True).stdout
    return float(re.search(r'"ms":([\d.eE+-]+)', o).group(1))

rows = []
for r in range(1, a.runs + 1):
    d, e, n = sm(); rows += [("spidermonkey", "test262_pct", r, d, "pct"), ("spidermonkey", "test262_pct_executed", r, e, "pct"),
                              ("spidermonkey", "test262_subtests_executed", r, n, "count"), ("spidermonkey", "snapshot_ms", r, round(sm_snap(), 4), "ms")]
    d, e, n = v8(); rows += [("v8-d8-14.5.201", "test262_pct", r, d, "pct"), ("v8-d8-14.5.201", "test262_pct_executed", r, e, "pct"),
                              ("v8-d8-14.5.201", "test262_subtests_executed", r, n, "count"), ("v8-d8-14.5.201", "snapshot_ms", r, round(v8_snap(), 4), "ms")]
    print("run", r, rows[-8:], flush=True)
if a.selfcheck:
    bad = v8(["--mutate-verdict"])[0]; good = [x[3] for x in rows if x[0].startswith("v8") and x[1] == "test262_pct"][0]
    assert abs(bad - good) > 1.0, f"selfcheck: mutated verdict gave {bad}, real {good}: gate cannot go red"
    print(f"selfcheck OK: mutated {bad}% vs real {good}%"); sys.exit(0)
with open(a.out, "a") as f:
    for e, m, r, v, u in rows: f.write(f"{e}\t{m}\t{r}\t{v}\t{u}\t{pin}\n")
print("appended", len(rows), "rows to", a.out)
