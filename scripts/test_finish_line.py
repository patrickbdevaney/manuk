#!/usr/bin/env python3
"""FL.0: scripts/finish-line.sh prints the 13 FINISH-LINE rows, traces every number to file:line, and goes red when
a row is missing or a source does not resolve. FL.0.a: every 'today' cell in docs/research/FINISH-LINE.md must quote
each value and file:line that the script prints for its row, so the cell is reproducible, not hand-typed.

Run:  python3 -I scripts/test_finish_line.py   (exit 1 on any failure)
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
SCRIPT = os.path.join(REPO, "scripts", "finish-line.sh")
DOC = os.path.join(REPO, "docs", "research", "FINISH-LINE.md")
IDS = ["H1", "H2", "H3", "A1", "A2", "A3", "A4", "A5", "A6", "J1", "J2", "S1", "D1"]
UNMEASURED_IDS = {"H2", "A6", "D1"}
CITE = re.compile(r"\(((?:docs|scripts)/[^():]+):(\d+)\)")
PAIR = re.compile(r"^(.*?): (.+) \(((?:docs|scripts)/[^()]+:\d+)\)$")


def run(*extra):
    env = dict(os.environ, MANUK_CHROME_PIN="145.0.7632.116")
    p = subprocess.run([SCRIPT, *extra], capture_output=True, text=True, env=env, timeout=60)
    return p.returncode, p.stdout, p.stderr


def row_lines(out):
    return [ln for ln in out.splitlines() if ln.split(" | ")[0] in IDS]


def test_thirteen_rows_traced():
    rc, out, err = run()
    assert rc == 0, f"rc={rc} err={err}"
    rows = row_lines(out)
    assert [r.split(" | ")[0] for r in rows] == IDS, [r.split(" | ")[0] for r in rows]
    assert "chrome_ver=145.0.7632.116" in out.splitlines()[0], out.splitlines()[0]
    for r in rows:
        rid, value = r.split(" | ")[0], r.split(" | ")[1]
        if rid in UNMEASURED_IDS:
            assert value == "UNMEASURED", r
            continue
        cites = CITE.findall(value)
        assert cites, f"{rid}: no file:line citation in {value!r}"
        for rel, n in cites:
            path = os.path.join(REPO, rel)
            with open(path, encoding="utf-8", errors="replace") as fh:
                lines = fh.read().splitlines()
            assert 1 <= int(n) <= len(lines) and lines[int(n) - 1].strip(), f"{rid}: {rel}:{n} is empty or missing"


def script_pairs(out):
    """{row id: [(value, 'docs/x:N')]} for every measured field the script prints."""
    pairs = {}
    for r in row_lines(out):
        parts = r.split(" | ")
        if parts[1] == "UNMEASURED":
            continue
        found = []
        for seg in parts[1].split("; "):
            m = PAIR.match(seg)
            assert m, f"{parts[0]}: unparsable field {seg!r}"
            found.append((m.group(2), m.group(3)))
        pairs[parts[0]] = found
    return pairs


def today_cells(doc):
    """{row id: today cell} from the FINISH-LINE.md table (last column)."""
    cells = {}
    with open(doc, encoding="utf-8") as fh:
        for line in fh:
            m = re.match(r"^\| \*\*([A-Z][0-9]+)\*\* \|", line)
            if m:
                cells[m.group(1)] = line.strip().strip("|").split("|")[-1].strip()
    return cells


def check_today_cells(doc):
    """Return a list of problems: a today cell that does not quote the script's value and citation."""
    rc, out, err = run("--finish-line", doc)
    problems = []
    if rc != 0:
        return [f"script rc={rc}: {err.strip()}"]
    pairs = script_pairs(out)
    for rid, cell in today_cells(doc).items():
        if rid in UNMEASURED_IDS:
            if "UNMEASURED" not in cell or not CITE.search(cell):
                problems.append(f"{rid}: UNMEASURED cell needs the word and a file:line")
            continue
        if not CITE.search(cell):
            problems.append(f"{rid}: no file:line citation in today cell")
        for value, cite in pairs.get(rid, []):
            if value not in cell:
                problems.append(f"{rid}: value {value!r} not in today cell")
            if f"({cite})" not in cell:
                problems.append(f"{rid}: citation ({cite}) not in today cell")
    return problems


def test_today_cells_reproduced():
    problems = check_today_cells(DOC)
    assert not problems, problems


def test_today_cell_mutation_goes_red():
    # a changed number in the H1 today cell must be caught (the cell no longer quotes what the script prints)
    tmp = tempfile.mkdtemp(prefix="fl0a-doc-")
    try:
        with open(DOC, encoding="utf-8") as fh:
            text = fh.read()
        assert text.count("19.6-22.9 (docs/sprint/USABLE1.md:42)") == 1, "H1 cell anchor not found"
        mutant = os.path.join(tmp, "FINISH-LINE.md")
        with open(mutant, "w", encoding="utf-8") as fh:
            fh.write(text.replace("19.6-22.9 (docs/sprint/USABLE1.md:42)", "22.9-26.1 (docs/sprint/USABLE1.md:42)"))
        problems = check_today_cells(mutant)
        assert problems, "a mutated today cell must fail the check"
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def test_missing_row_goes_red():
    tmp = tempfile.mkdtemp(prefix="fl0-doc-")
    try:
        with open(DOC, encoding="utf-8") as fh:
            kept = [ln for ln in fh if not ln.startswith("| **A4** |")]
        assert len(kept) < sum(1 for _ in open(DOC, encoding="utf-8")), "mutation did not remove the A4 row"
        mutant = os.path.join(tmp, "FINISH-LINE.md")
        with open(mutant, "w", encoding="utf-8") as fh:
            fh.writelines(kept)
        rc, out, err = run("--finish-line", mutant)
        assert rc != 0, "a doc with a missing row must exit nonzero"
        assert "A4" in err, err
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def test_unresolved_source_goes_red():
    tmp = tempfile.mkdtemp(prefix="fl0-root-")
    try:
        # same doc, but no scorecards under this root: every measured field must report UNTRACED, exit 1
        rc, out, err = run("--root", tmp, "--finish-line", DOC)
        assert rc != 0, "unresolved sources must exit nonzero"
        assert "UNTRACED" in out, out
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main():
    tests = [test_thirteen_rows_traced, test_missing_row_goes_red, test_unresolved_source_goes_red,
             test_today_cells_reproduced, test_today_cell_mutation_goes_red]
    failed = 0
    for t in tests:
        try:
            t()
            print(f"ok   {t.__name__}")
        except AssertionError as e:
            failed += 1
            print(f"FAIL {t.__name__}: {e}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
