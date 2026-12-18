#!/usr/bin/env python3
"""FL.0: scripts/finish-line.sh prints the 11 FINISH-LINE rows, traces every number to file:line, and goes red when
a row is missing or a source does not resolve.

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
IDS = ["H1", "H2", "H3", "A1", "A2", "A3", "A4", "A5", "J1", "S1", "D1"]
CITE = re.compile(r"\((docs/[^():]+):(\d+)\)")


def run(*extra):
    env = dict(os.environ, MANUK_CHROME_PIN="145.0.7632.116")
    p = subprocess.run([SCRIPT, *extra], capture_output=True, text=True, env=env, timeout=60)
    return p.returncode, p.stdout, p.stderr


def row_lines(out):
    return [ln for ln in out.splitlines() if ln.split(" | ")[0] in IDS]


def test_eleven_rows_traced():
    rc, out, err = run()
    assert rc == 0, f"rc={rc} err={err}"
    rows = row_lines(out)
    assert [r.split(" | ")[0] for r in rows] == IDS, [r.split(" | ")[0] for r in rows]
    assert "chrome_ver=145.0.7632.116" in out.splitlines()[0], out.splitlines()[0]
    for r in rows:
        rid, value = r.split(" | ")[0], r.split(" | ")[1]
        if rid == "H2" or rid == "D1":
            assert value == "UNMEASURED", r
            continue
        cites = CITE.findall(value)
        assert cites, f"{rid}: no file:line citation in {value!r}"
        for rel, n in cites:
            path = os.path.join(REPO, rel)
            with open(path, encoding="utf-8", errors="replace") as fh:
                lines = fh.read().splitlines()
            assert 1 <= int(n) <= len(lines) and lines[int(n) - 1].strip(), f"{rid}: {rel}:{n} is empty or missing"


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
    tests = [test_eleven_rows_traced, test_missing_row_goes_red, test_unresolved_source_goes_red]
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
