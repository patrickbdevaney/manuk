#!/usr/bin/env python3
"""fuzz-gate — W7.S5.e gate: nightly fuzz evidence for every fuzz target, and the generated nightly section of
docs/sprint/w7/SECURITY-SCORECARD.md.

A target is GREEN when its last three NIGHTLY rows (seconds == 3600, written by scripts/fuzz.sh from the cron entry)
(1) fall on three consecutive dates, (2) have window-CUMULATIVE execs rising (every night ran > 0 execs, so the running
total rises night over night; per-night execs are seconds x speed = host load, not progress: OWNER DECISION 2026-12-13
dropped the old per-night strictly-rising rule), (3) show corpus growth across the window (docs/sprint/w7/fuzz-corpus.tsv
corpus_files on the last night > on the first night, never shrinking in between), and (4) have no untriaged crash: a
night with crashes > 0 needs a DONE graph row W7.S5.t.<target>.<YYYYMMDD> dated on or after that night, and no such
triage row for the target may be open (TODO/IN_PROGRESS/BLOCKED).
Exit 0 only if every target is GREEN; otherwise exit 1 and print the failing targets.

  scripts/fuzz-gate.py                       check the real files
  scripts/fuzz-gate.py --write               also regenerate the nightly block in SECURITY-SCORECARD.md
  scripts/fuzz-gate.py --self-test           synthetic green case + one mutant per rule; each mutant must go RED
  FUZZ_RESULTS=... FUZZ_CORPUS=... FUZZ_GRAPH=... scripts/fuzz-gate.py   point at other files
"""
import datetime as dt
import glob
import os
import re
import sys
from collections import defaultdict

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
RESULTS = os.environ.get("FUZZ_RESULTS", os.path.join(ROOT, "docs/sprint/w7/fuzz-results.tsv"))
CORPUS = os.environ.get("FUZZ_CORPUS", os.path.join(ROOT, "docs/sprint/w7/fuzz-corpus.tsv"))
CARD = os.environ.get("FUZZ_CARD", os.path.join(ROOT, "docs/sprint/w7/SECURITY-SCORECARD.md"))
TARGETS_DIR = os.environ.get("FUZZ_TARGETS", os.path.join(ROOT, "fuzz/fuzz_targets"))
GRAPH = os.environ.get("FUZZ_GRAPH", os.path.join(ROOT, "docs/sprint/GRAPH.tsv"))
NIGHTLY_SECS = "3600"
BEGIN, END = "<!-- nightly:begin -->", "<!-- nightly:end -->"


def rows(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        lines = [l.rstrip("\n").split("\t") for l in f if l.strip()]
    if not lines:
        return []
    head, body = lines[0], lines[1:]
    return [dict(zip(head, r + [""] * (len(head) - len(r)))) for r in body]


def targets():
    return sorted(os.path.splitext(os.path.basename(p))[0] for p in glob.glob(os.path.join(TARGETS_DIR, "*.rs")))


def triage_rows(graph, target):
    """[(date, status)] for graph rows W7.S5.t.<target>.<YYYYMMDD> (sub-rows like .a are follow-ups, not triage)."""
    out = []
    for r in graph:
        m = re.fullmatch(r"W7\.S5\.t\." + re.escape(target) + r"\.(\d{8})", r.get("id", ""))
        if m:
            out.append((dt.datetime.strptime(m.group(1), "%Y%m%d").date(), r.get("status", "")))
    return out


def judge(target, nightly, corpus, graph=()):
    """Return (ok, reason, last3) for one target. nightly/corpus are that target's rows, file order."""
    if len(nightly) < 3:
        return False, f"{len(nightly)} nightly row(s), need 3", nightly[-3:]
    last = nightly[-3:]
    dates = [dt.date.fromisoformat(r["date"]) for r in last]
    if not (dates[1] - dates[0] == dt.timedelta(days=1) and dates[2] - dates[1] == dt.timedelta(days=1)):
        return False, "last 3 nightly rows not on 3 consecutive dates " + ",".join(d.isoformat() for d in dates), last
    execs = [int(r["execs"]) for r in last]
    cum = [sum(execs[:i + 1]) for i in range(3)]
    if not all(e > 0 for e in execs):
        return False, f"cumulative execs not rising (a night ran 0 execs) {execs}", last
    cf = {}
    for r in corpus:
        cf[r["date"]] = int(r["corpus_files"])   # last row of a date wins
    if any(r["date"] not in cf for r in last):
        return False, "corpus sidecar missing a night " + ",".join(r["date"] for r in last if r["date"] not in cf), last
    growth = [cf[r["date"]] for r in last]
    if not (growth[0] <= growth[1] <= growth[2] and growth[0] < growth[2]):
        return False, f"corpus did not grow across the window {growth}", last
    tri = triage_rows(graph, target)
    open_ = [d.isoformat() for d, st in tri if st in ("TODO", "IN_PROGRESS", "BLOCKED")]
    if open_:
        return False, "open triage row(s) for " + ",".join(open_), last
    for r, d in zip(last, dates):
        if int(r["crashes"] or 0) > 0 and not any(st == "DONE" and td >= d for td, st in tri):
            return False, f"untriaged crash: {r['crashes']} artifact(s) on {d.isoformat()}", last
    return True, f"cumulative execs {cum[0]}<{cum[1]}<{cum[2]}, corpus {growth[0]}->{growth[2]}", last


def evaluate():
    res, cor, graph = rows(RESULTS), rows(CORPUS), rows(GRAPH)
    report = {}
    for t in targets():
        nightly = [r for r in res if r["target"] == t and r["seconds"] == NIGHTLY_SECS]
        corpus = [r for r in cor if r["target"] == t]
        report[t] = judge(t, nightly, corpus, graph) + (len(nightly),)
    return report


def table(report):
    out = [BEGIN, "", "Generated by `scripts/fuzz-gate.py --write` from `fuzz-results.tsv` and `fuzz-corpus.tsv`.", "",
           "| target | gate | nightly rows | last 3 nights (date: execs / corpus files) | reason |",
           "|---|---|---|---|---|"]
    for t, (ok, reason, last, n) in sorted(report.items()):
        cells = ", ".join(f"{r['date']}: {r['execs']} / {corpus_at(r['date'], t)}" for r in last) or "-"
        out.append(f"| {t} | {'GREEN' if ok else 'RED'} | {n} | {cells} | {reason} |")
    out += ["", END]
    return "\n".join(out)


def corpus_at(date, t):
    for r in rows(CORPUS):
        if r["target"] == t and r["date"] == date:
            return r["corpus_files"]
    return "?"


def write_card(block):
    with open(CARD) as f:
        text = f.read()
    if BEGIN in text and END in text:
        text = re.sub(re.escape(BEGIN) + r".*?" + re.escape(END), lambda _m: block, text, flags=re.S)
    else:
        text = text.rstrip("\n") + "\n\n## Nightly gate (W7.S5.e)\n\n" + block + "\n"
    with open(CARD, "w") as f:
        f.write(text)


def self_test():
    """Synthetic green case, then one mutant per rule; every mutant must be RED. Returns 0 if all behave."""
    def night(d, execs=1000, crashes=0):
        return {"date": d, "target": "t", "seconds": NIGHTLY_SECS, "execs": str(execs), "crashes": str(crashes)}
    days = ["2026-12-10", "2026-12-11", "2026-12-12"]
    base_n = [night(d) for d in days]
    base_c = [{"date": d, "corpus_files": str(c)} for d, c in zip(days, (100, 120, 130))]
    cases = [
        ("green", base_n, base_c, [], True),
        ("green: falling per-night execs (load), cumulative rises", [night(d, e) for d, e in zip(days, (900, 500, 300))],
         base_c, [], True),
        ("green: crash night with DONE triage", [base_n[0], night(days[1], crashes=5), base_n[2]], base_c,
         [{"id": "W7.S5.t.t.20261211", "status": "DONE"}], True),
        ("mutant: 2 nightly rows", base_n[1:], base_c, [], False),
        ("mutant: gap in dates", [base_n[0], base_n[1], night("2026-12-14")], base_c + [{"date": "2026-12-14", "corpus_files": "140"}], [], False),
        ("mutant: a night ran 0 execs", [base_n[0], night(days[1], 0), base_n[2]], base_c, [], False),
        ("mutant: corpus flat", base_n, [dict(c, corpus_files="100") for c in base_c], [], False),
        ("mutant: corpus shrank mid-window", base_n, [base_c[0], dict(base_c[1], corpus_files="90"), base_c[2]], [], False),
        ("mutant: corpus row missing", base_n, base_c[:2], [], False),
        ("mutant: untriaged crash", [base_n[0], night(days[1], crashes=5), base_n[2]], base_c, [], False),
        ("mutant: crash triaged only before it", [base_n[0], base_n[1], night(days[2], crashes=5)], base_c,
         [{"id": "W7.S5.t.t.20261211", "status": "DONE"}], False),
        ("mutant: open triage row", base_n, base_c, [{"id": "W7.S5.t.t.20261212", "status": "TODO"}], False),
    ]
    bad = 0
    for name, n, c, g, want in cases:
        ok, reason, _ = judge("t", n, c, g)
        good = ok == want
        bad += not good
        print(f"{'ok  ' if good else 'FAIL'} {name}: {'GREEN' if ok else 'RED'} ({reason})")
    print(f"self-test: {'PASS' if not bad else 'FAIL'} ({len(cases) - bad}/{len(cases)})")
    return 0 if not bad else 1


def main(argv):
    if "--self-test" in argv:
        return self_test()
    report = evaluate()
    if "--write" in argv:
        write_card(table(report))
    red = [t for t, v in report.items() if not v[0]]
    for t, (ok, reason, _last, n) in sorted(report.items()):
        print(f"{'GREEN' if ok else 'RED  '} {t:<14} nightly={n} {reason}")
    if not report:
        print("RED: no fuzz targets found")
        return 1
    print(f"gate: {'GREEN' if not red else 'RED (' + str(len(red)) + ' target(s))'}")
    return 0 if not red else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
