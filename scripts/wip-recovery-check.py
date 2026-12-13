#!/usr/bin/env python3
"""Gate for W7.WIP.*: every file of a parked stash branch has one disposition in WIP-RECOVERY.md, and the
rows/blobs recorded as LANDED are really in the tree.

A PARKED-OWNER row is a file that is not landed here and whose fix is owned by a named graph node (the
disposition names it); the file stays on the branch until that node lands it. It is checked like SUPERSEDED.

usage: python3 -I scripts/wip-recovery-check.py <branch> [doc]      (exit 1 = red)
"""
import collections
import re
import subprocess
import sys


def git(*args):
    return subprocess.run(("git",) + args, check=True, capture_output=True).stdout


def lines(*args):
    return git(*args).decode("utf-8", "replace").splitlines()


branch = sys.argv[1]
doc = sys.argv[2] if len(sys.argv) > 2 else "docs/sprint/w7/WIP-RECOVERY.md"
tracked = lines("diff", "--name-only", f"{branch}^1", branch)
# A stash taken without -u has no third parent: nothing untracked to account for.
has_third = len(lines("rev-list", "--parents", "-n1", branch)[0].split()) == 4
untracked = lines("ls-tree", "-r", "--name-only", f"{branch}^3") if has_third else []

section, inside = [], False
for line in open(doc, encoding="utf-8"):
    if line.startswith("## "):
        inside = line.startswith(f"## {branch} ")
    elif inside:
        section.append(line)

rows = collections.defaultdict(list)
for line in section:
    m = re.match(r"\| `([^`]+)` \| (LANDED-EARLIER|SUPERSEDED|LANDED-NOW|PARKED-OWNER) \| (.+) \|", line)
    if m:
        rows[m[1]].append(m[2])

red = [f"{f}: {len(rows[f])} disposition rows, want 1" for f in tracked + untracked if len(rows[f]) != 1]
red += [f"{f}: listed but not in the stash" for f in rows if rows[f] and f not in tracked + untracked]

for f in tracked + untracked:
    if len(rows[f]) != 1 or rows[f][0] in ("SUPERSEDED", "PARKED-OWNER"):
        continue
    try:
        have = open(f, "rb").read()
    except FileNotFoundError:
        red.append(f"{f}: recorded {rows[f][0]} but absent from the tree")
        continue
    if f in untracked:
        if have != git("show", f"{branch}^3:{f}"):
            red.append(f"{f}: recorded {rows[f][0]} but differs from the stash copy")
    else:
        added = [l[1:] for l in lines("diff", "-U0", f"{branch}^1", branch, "--", f)
                 if l.startswith("+") and not l.startswith("+++")]
        missing = collections.Counter(added) - collections.Counter(have.decode("utf-8", "replace").splitlines())
        if missing:
            red.append(f"{f}: {sum(missing.values())} of {len(added)} stash lines missing from the tree")

for r in red:
    print("RED", r)
print(f"{branch}: {len(tracked)} tracked + {len(untracked)} untracked files, {len(red)} problems")
sys.exit(1 if red else 0)
