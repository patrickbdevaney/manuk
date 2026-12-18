#!/usr/bin/env python3
"""Resolve a merge conflict in one of the loop's append-only bookkeeping files (observer 2026-12-18).

usage: sync-merge.py <worktree> <path>
  GRAPH.tsv  : row-wise by id. A row present on both sides keeps the side with the more final status
               (DONE/BLOCKED/PARKED > IN_PROGRESS > TODO); on a tie, the side that changed it from the merge base;
               if both changed it, the shared tree's ("ours"). Rows only on one side are kept. Never drops a row.
  LEDGER.tsv / JOURNAL.md : line union, ours first, then theirs' lines ours lacks, in their order.
Writes the resolved file into the worktree and exits 0, or exits 1 and leaves it untouched.
"""
import subprocess
import sys

wt, path = sys.argv[1], sys.argv[2]


def stage(n):
    r = subprocess.run(["git", "-C", wt, "show", f":{n}:{path}"], capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else ""


base, ours, theirs = stage(1), stage(2), stage(3)
if not ours or not theirs:
    sys.exit(1)

if path.endswith("GRAPH.tsv"):
    rank = {"DONE": 3, "BLOCKED": 3, "PARKED": 3, "IN_PROGRESS": 2, "TODO": 1}

    def rows(text):
        lines = text.splitlines()
        hdr, out, order = lines[0], {}, []
        for ln in lines[1:]:
            if not ln.strip():
                continue
            k = ln.split("\t", 1)[0]
            if k not in out:
                order.append(k)
            out[k] = ln
        return hdr, out, order

    def status(ln):
        p = ln.split("\t")
        return rank.get(p[5], 0) if len(p) > 5 else 0

    _, b, _ = rows(base) if base else ("", {}, [])
    hdr, o, oorder = rows(ours)
    _, t, torder = rows(theirs)
    res = []
    for k in oorder:
        a = o[k]
        if k in t and t[k] != a:
            c = t[k]
            if status(c) > status(a) or (status(c) == status(a) and b.get(k) == a and b.get(k) != c):
                a = c
        res.append(a)
    res += [t[k] for k in torder if k not in o]
    if any(len(r.split("\t")) != 9 for r in res) or len(hdr.split("\t")) != 9:
        sys.exit(1)
    out = hdr + "\n" + "\n".join(res) + "\n"
else:
    seen = set(ours.splitlines())
    extra = [ln for ln in theirs.splitlines() if ln not in seen]
    out = ours if ours.endswith("\n") else ours + "\n"
    out += "".join(ln + "\n" for ln in extra)

with open(f"{wt}/{path}", "w") as f:
    f.write(out)
