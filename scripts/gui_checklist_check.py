#!/usr/bin/env python3
"""GUI.0 gate: docs/loop/GUI-CHECKLIST.md has a status and a note for every item, covers every
feature the node names, orders every unfinished item, and GUI.1 is on the sprint graph.

usage: scripts/gui_checklist_check.py [checklist.md [GRAPH.tsv]]
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REQUIRED = {
    "Open tab", "Close tab", "Switch tabs", "Reorder tabs", "Restore session", "URL or search",
    "Back / forward", "Reload", "Stop loading", "Find in page", "Download a file", "History",
    "Add a bookmark", "Browse bookmarks", "Zoom", "Context menu",
}


def check(checklist, graph):
    errors, rows = [], {}
    text = checklist.read_text()
    for line in text.splitlines():
        if not re.match(r"\| [A-Z]\d+ \|", line):
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        if len(cells) != 6:
            errors.append(f"{cells[0]}: want 6 columns, got {len(cells)}")
            continue
        ident, item, status, note, done, evidence = cells
        if ident in rows:
            errors.append(f"{ident}: duplicate id")
        rows[ident] = (item, status)
        if status not in ("have", "rough", "missing"):
            errors.append(f"{ident}: status {status!r}")
        if not note or not evidence:
            errors.append(f"{ident}: empty note or evidence")
        if status != "have" and done in ("", "-"):
            errors.append(f"{ident}: unfinished item with no 'done when'")
    absent = REQUIRED - {item for item, _ in rows.values()}
    if absent:
        errors.append(f"required items absent: {sorted(absent)}")
    order = text.split("## Order for GUI.1", 1)
    ordered = set(re.findall(r"\b[A-Z]\d+\b", order[1])) if len(order) == 2 else set()
    open_ids = {i for i, (_, s) in rows.items() if s != "have"}
    if open_ids != ordered:
        errors.append(f"GUI.1 order differs from unfinished items: {sorted(open_ids ^ ordered)}")
    if not any(l.split("\t")[0] == "GUI.1" for l in graph.read_text().splitlines()):
        errors.append("GUI.1 is not on the sprint graph")
    return errors, rows


if __name__ == "__main__":
    a = sys.argv[1:]
    errs, rows = check(
        pathlib.Path(a[0]) if a else ROOT / "docs/loop/GUI-CHECKLIST.md",
        pathlib.Path(a[1]) if len(a) > 1 else ROOT / "docs/sprint/GRAPH.tsv",
    )
    for e in errs:
        print(f"FAIL {e}")
    count = {s: sum(1 for _, st in rows.values() if st == s) for s in ("have", "rough", "missing")}
    print(f"{'RED' if errs else 'GREEN'}: {len(rows)} items {count}")
    sys.exit(1 if errs else 0)
