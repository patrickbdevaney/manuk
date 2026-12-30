#!/usr/bin/env python3
"""FL.0: print every FINISH-LINE.md row (H1..D1) with its current value, band, bar and source file:line.

Wiring only: no measurement happens here. Each row's numbers are read from an existing scorecard file, located by
an anchor regex. When a file has several matching lines (a table that gained a newer round, a journal that gained a
newer entry), the LAST matching line is used, and its line number is printed so every number can be traced.
A row with no measurement prints UNMEASURED and no source.

Exit 0: every doc row has a source map, and every declared anchor matched a line.
Exit 1: a doc row has no source map (or a map has no doc row), or an anchor matched nothing (UNTRACED).

Usage: scripts/finish-line.sh [--root DIR] [--finish-line PATH]
  --root         repo root that the source paths are resolved against (default: this repo; tests use a temp dir)
  --finish-line  FINISH-LINE.md to read rows and bars from (default: <root>/docs/research/FINISH-LINE.md)
"""
import argparse
import os
import re
import sys

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
UNMEASURED = "UNMEASURED"

# Each field: (label, source file relative to root, anchor regex matched per line, pick)
#   pick = ("cell", k)            table row: k-th '|' cell (negative counts from the end)
#   pick = ("re", pattern, group) regex over the matched line, value = group
# A row with fields == None is unmeasured by design (the scorecard that would measure it does not exist yet).
SOURCES = {
    "H1": dict(note="52-site corpus, newest round", fields=[
        ("broken %", "docs/sprint/USABLE1.md", r"^\| broken % \|", ("cell", -1)),
        ("usable %", "docs/sprint/USABLE1.md", r"^\| usable % \|", ("cell", -1)),
    ]),
    "H2": None,  # no scorecard; the row needs the 100-task GUI suite (FL.H2, GRAPH.tsv)
    "H3": dict(note="W7.H6 matrix, 3 runs each at the pinned chrome_ver (scripts/h3-scorecard.py -> H3-SCORECARD.tsv); "
                    "scroll from the 100-site HUMAN-SCORECARD", fields=[
        ("cold start s, manuk (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^cold_start_s\tband\t", ("re", r"band\t([\d.]+-[\d.]+)\t", 1)),
        ("cold start s, Chrome (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^cold_start_s\tband\t", ("re", r"band\t[\d.]+-[\d.]+\t([\d.]+-[\d.]+)", 1)),
        ("MB/tab manuk (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^mb_per_tab\tband\t", ("re", r"band\t([\d.]+-[\d.]+)\t", 1)),
        ("MB/tab Chrome tree (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^mb_per_tab\tband\t", ("re", r"band\t[\d.]+-[\d.]+\t([\d.]+-[\d.]+)", 1)),
        ("scroll p95 ms median site (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^scroll_p95_median_site_ms\tband\t", ("re", r"band\t([\d.]+-[\d.]+)\t", 1)),
        ("scroll p95 ms worst site", "docs/sprint/w7/H3-SCORECARD.tsv", r"^scroll_p95_worst_site_ms\tmax\t", ("re", r"max\t([\d.]+)\t", 1)),
        ("input p95 ms manuk (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^input_p95_ms\tband\t", ("re", r"band\t([\d.]+-[\d.]+)\t", 1)),
        ("input p95 ms Chrome (band)", "docs/sprint/w7/H3-SCORECARD.tsv", r"^input_p95_ms\tband\t", ("re", r"band\t[\d.]+-[\d.]+\t([\d.]+-[\d.]+)", 1)),
    ]),
    "A1": dict(note="own 40-task suite, Haiku, 3 runs; full-browser 60-flow suite not built", fields=[
        ("manuk passing >=2/3", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| manuk \(engine\) \|", ("cell", 4)),
        ("cdp-layer passing >=2/3", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| cdp-layer \| [0-9]+/40 \|", ("cell", 4)),
    ]),
    "A2": dict(note="p50 ms per call, N=1, scripted traces", fields=[
        ("manuk engine p50 ms", "docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md", r"^\| engine-proc-full \| 1 \|", ("cell", 4)),
        ("Lightpanda p50 ms", "docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md", r"^\| lightpanda-mcp \| 1 \|", ("cell", 4)),
        ("Chrome p50 ms", "docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md", r"^\| chrome-mcp \| 1 \|", ("cell", 4)),
    ]),
    "A3": dict(note="PSS MB per agent, N=5", fields=[
        ("manuk engine MB/agent", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| engine-proc-full \| 5 \|", ("cell", 9)),
        ("Lightpanda MB/agent", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| lightpanda-mcp \| 5 \|", ("cell", 9)),
        ("Chrome MB/agent", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| chrome-mcp \| 5 \|", ("cell", 9)),
    ]),
    "A4": dict(note="tokens per task, own suite; equal-pass comparison", fields=[
        ("manuk tokens/task", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| manuk \(engine\) \|", ("cell", 5)),
        ("cdp-layer tokens/task", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| cdp-layer \| [0-9]+/40 \|", ("cell", 5)),
    ]),
    "A5": dict(note="determinism replay of one fixture a11y digest (AGENT-SCORECARD) + FL.A5 1,000-flow soak "
                    "(54 non-restart flows x 19 cycles, fl/a5-summary.json)", fields=[
        ("replay identical, one fixture", "docs/sprint/w7/AGENT-SCORECARD.md", r"identical on [0-9]+/[0-9]+ runs",
         ("re", r"identical on ([0-9]+/[0-9]+) runs", 1)),
        ("soak flows", "docs/sprint/fl/a5-summary.json", r'"flows":', ("re", r'"flows": (\d+)', 1)),
        ("soak crashes", "docs/sprint/fl/a5-summary.json", r'"crashes":', ("re", r'"crashes": (\d+)', 1)),
        ("soak hangs", "docs/sprint/fl/a5-summary.json", r'"hangs":', ("re", r'"hangs": (\d+)', 1)),
        ("soak replay mismatches vs cycle 1", "docs/sprint/fl/a5-summary.json", r'"replay_mismatches_vs_cycle1":',
         ("re", r'"replay_mismatches_vs_cycle1": (\d+)', 1)),
    ]),
    "A6": dict(note="FL.A6: Groq gpt-oss-120b driving, unthrottled s/task and browser share (N=1, live model), passed tasks/min "
                    "at N=20 (model latency replayed); Haiku-via-API arm not run (FL.A6.a)", fields=[
        ("manuk s/task", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 engine-proc-full \|", ("cell", 1)),
        ("Chrome MCP s/task", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 chrome-mcp \|", ("cell", 1)),
        ("manuk browser share", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 engine-proc-full \|", ("cell", 2)),
        ("manuk tasks/min N=20", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 engine-proc-full \|", ("cell", 3)),
        ("manuk N=20/N=1", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 engine-proc-full \|", ("cell", 4)),
        ("Chrome MCP tasks/min N=20", "docs/sprint/w7/AGENT-SCORECARD.md", r"^\| A6 chrome-mcp \|", ("cell", 3)),
    ]),
    "J1": dict(note="Boa 0.22 test262 and first-call kernels vs SpiderMonkey (JS-SCORECARD)", fields=[
        ("Boa test262", "docs/sprint/w7/JS-SCORECARD.md", r"^\| test262 \(built-ins", ("re", r"= ([0-9.]+%)", 1)),
        ("first-call fib27 slowdown vs SM", "docs/sprint/w7/JS-SCORECARD.md", r"^\| first-call fib27",
         ("re", r"\((\d+-\d+x) slower than SM\)", 1)),
    ]),
    "J2": dict(note="SpiderMonkey hot-loop cost per JIT tier (W7.S4) and the agent-mode default (JIT.BASE); "
                    "no policy table yet", fields=[
        ("SM hot loop per tier", "docs/sprint/JOURNAL.md", r"^W7\.S4: ",
         ("re", r"(hot loop full \d+ / baseline \d+ / jitless \d+ ms)", 1)),
        ("agent-mode default", "docs/sprint/JOURNAL.md", r"^JIT\.BASE: ", ("re", r"(baseline JIT tiers on)", 1)),
    ]),
    "S1": dict(note="fuzz campaign (SECURITY-SCORECARD); isolation default and release-path legs from the journal; "
                    "consent bypasses from scripts/consent-redteam.sh (manuk-mcp red-team, bypass/cases)", fields=[
        ("consent bypasses, operator grants on", "docs/sprint/fl/s1g/CONSENT-REDTEAM.tsv", r"^total\tgranted\t",
         ("re", r"granted\t(\d+/\d+)", 1)),
        ("consent bypasses, no grant flags", "docs/sprint/fl/s1g/CONSENT-REDTEAM.tsv", r"^total\tdefault\t",
         ("re", r"default\t(\d+/\d+)", 1)),
        ("fuzz targets", "docs/sprint/w7/SECURITY-SCORECARD.md", r"^Totals:", ("re", r"Totals: (\d+) targets", 1)),
        ("open findings", "docs/sprint/w7/SECURITY-SCORECARD.md", r"^Totals:", ("re", r", (\d+) findings", 1)),
        ("cross-site isolation default", "docs/sprint/JOURNAL.md", r"^FL\.S1: ", ("re", r"(default NOT flipped)", 1)),
        ("release-path legs", "docs/sprint/JOURNAL.md", r"^W7\.S2\.b\.a\.a\.a: BLOCKED",
         ("re", r"(windows-msvc and macos-arm64 legs fail)", 1)),
    ]),
    "D1": None,
}


def parse_finish_line(path):
    """Return ordered [(id, bar)] for every table row whose first cell is a bold row id."""
    rows = []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            m = re.match(r"^\| \*\*([A-Z][0-9]+)\*\* \|", line)
            if not m:
                continue
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            bar = cells[2].replace("**", "") if len(cells) > 2 else ""
            rows.append((m.group(1), bar))
    return rows


def pick_value(line, pick):
    if pick[0] == "cell":
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        return cells[pick[1]]
    m = re.search(pick[1], line)
    return m.group(pick[2]) if m else None


def resolve(root, rel, anchor, pick):
    """Last line of rel matching anchor that yields a value. Returns (value, lineno) or (None, None)."""
    path = os.path.join(root, rel)
    if not os.path.isfile(path):
        return None, None
    hit = (None, None)
    with open(path, encoding="utf-8", errors="replace") as fh:
        for n, line in enumerate(fh, 1):
            if re.search(anchor, line):
                v = pick_value(line, pick)
                if v:
                    hit = (v, n)
    return hit


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=REPO)
    ap.add_argument("--finish-line", default=None)
    args = ap.parse_args(argv)
    root = os.path.abspath(args.root)
    doc = args.finish_line or os.path.join(root, "docs", "research", "FINISH-LINE.md")

    rc = 0
    try:
        doc_rows = parse_finish_line(doc)
    except OSError as e:
        print(f"finish-line: cannot read {doc}: {e}", file=sys.stderr)
        return 1
    doc_ids = [r[0] for r in doc_rows]
    if sorted(doc_ids) != sorted(SOURCES):
        missing = sorted(set(SOURCES) - set(doc_ids))
        extra = sorted(set(doc_ids) - set(SOURCES))
        print(f"finish-line: row mismatch: missing from FINISH-LINE.md {missing or '-'}; "
              f"no source map {extra or '-'}", file=sys.stderr)
        return 1

    pin = os.environ.get("MANUK_CHROME_PIN")
    if not pin:
        pin_path = os.path.join(root, "docs", "sprint", "CHROME_PIN")
        pin = open(pin_path, encoding="utf-8").read().strip() if os.path.isfile(pin_path) else "UNSET"
    print(f"finish-line: FINISH-LINE.md rows H1..D1, chrome_ver={pin}")
    print("id | value (file:line) | bar | note")

    for rid, bar in doc_rows:
        spec = SOURCES[rid]
        if spec is None:
            print(f"{rid} | {UNMEASURED} | bar: {bar} | no scorecard yet")
            continue
        parts = []
        for label, rel, anchor, pick in spec["fields"]:
            if rel is None:
                parts.append(f"{label}: {UNMEASURED}")
                continue
            value, lineno = resolve(root, rel, anchor, pick)
            if value is None:
                parts.append(f"{label}: UNTRACED (no line matches in {rel})")
                rc = 1
            else:
                parts.append(f"{label}: {value} ({rel}:{lineno})")
        print(f"{rid} | {'; '.join(parts)} | bar: {bar} | {spec['note']}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
