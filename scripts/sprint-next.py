#!/usr/bin/env python3
"""Pick the next node of the product-sprint graph (docs/sprint/GRAPH.tsv).

Prints `<id>\t<model>` for the node the loop should work next, or `NONE` when nothing is ready.
Order: an IN_PROGRESS node first (a crashed invocation resumes its node), then READY TODO nodes
(every dep DONE) by effective ring, then priority, then file order. BLOCKED nodes are skipped until
a human or a later node flips them back to TODO.

Two rules keep follow-ups from starving the plan (observer, 2026-10-25: one night produced a
13-deep ring-0 chain about a usa.gov coin flip while every ring-1 product node waited):
- a FOLLOW-UP of a BLOCKED node (`X.a` under `X`) may run: it is how its parent gets unblocked,
  so a dep on its own blocked ancestor counts as met;
- a follow-up two or more levels deep (`X.a.b`) is demoted two rings, unless some unfinished node
  depends on it or the observer placed it (a DIAGONAL note), so it never outranks the next ring's
  planned work.

A third rule keeps a BLOCKED node from being a dead end once its follow-ups have answered it (observer,
2026-10-29): a BLOCKED node with at least one follow-up, and no follow-up still TODO or IN_PROGRESS, is
offered for a REVISIT at its own ring and priority. It is offered while the loop log shows fewer than two
`⛔ node <id>` lines for it, so a node is revisited at most twice and can never cycle.

A fourth rule stops dated waits from burning attempts (owner OK 2026-12-25: four calendar-gated A7 nodes were
re-dispatched, some on opus, only to re-record "still before the window"). A node whose notes carry
`not_before=YYYY-MM-DDTHH:MM` (local time) is never offered before that time, and no BLOCKED ancestor of it is
revisited before then either. Once the time passes, a BLOCKED node carrying it is offered ONCE (if it was last
blocked before that time), whatever its block count; to wait again, the agent writes a later not_before.

A fifth rule stops load from burning attempts (owner 2026-12-28: of 41 node runs in three days, 30 ended BLOCKED,
most of them a measurement node discovering the box was busy and the next attempt escalating to opus to discover it
again). A node that needs a quiet machine is offered only while the 5-minute load average is under its threshold:
`needs_quiet` in the notes (threshold MANUK_QUIET_LOAD, default 4), `needs_quiet=N`, or the words "quiet host /
box / machine" in its title or gate (threshold 4). While the box IS quiet, ready quiet nodes of ring <= 1 go
first, so the scarce quiet windows are spent on the measurements that need them.

A sixth rule caps follow-up chains (owner 2026-12-28: a 24-deep USABLE chain spent ~30 attempts, many on opus): a
node six or more follow-up levels deep is never offered, unless it carries a DIAGONAL note. A chain that deep is
re-planned by a fresh census node, not extended.
"""
import csv
import os
import re
import sys
from datetime import datetime
from pathlib import Path

GRAPH = Path(__file__).resolve().parent.parent / "docs/sprint/GRAPH.tsv"
LOG = GRAPH.parent / "loop.log"


def block_count(node_id: str) -> int:
    """How many times the loop has logged this node as BLOCKED (agent- or auto-blocked)."""
    try:
        text = LOG.read_text(errors="replace")
    except OSError:
        return 0
    return sum(1 for line in text.splitlines() if f"\u26d4 node {node_id} " in line)


NOT_BEFORE = re.compile(r"not_before=(\d{4}-\d{2}-\d{2}T\d{2}:\d{2})")


def not_before(r: dict):
    m = NOT_BEFORE.search(r["notes"])
    return datetime.fromisoformat(m.group(1)) if m else None


def last_block(node_id: str):
    """Local time of the last `⛔ node <id>` line in the loop log, or None."""
    try:
        text = LOG.read_text(errors="replace")
    except OSError:
        return None
    last = None
    for line in text.splitlines():
        if f"\u26d4 node {node_id} " in line:
            try:
                last = datetime.strptime(line[:19], "%Y-%m-%d %H:%M:%S")
            except ValueError:
                pass
    return last


def depth(node_id: str) -> int:
    """Number of trailing single-letter follow-up segments: R0.4.a.b → 2, W3.1 → 0."""
    n = 0
    for seg in reversed(node_id.split(".")):
        if len(seg) == 1 and seg.isalpha() and seg.islower():
            n += 1
        else:
            break
    return n


QUIET_NOTE = re.compile(r"needs_quiet(?:=(\d+(?:\.\d+)?))?")
QUIET_WORDS = re.compile(r"quiet (?:host|box|machine)", re.I)
MAX_DEPTH = 6


def quiet_threshold(r: dict):
    """The 5-min load a node needs to be under, or None if it does not need a quiet machine."""
    m = QUIET_NOTE.search(r["notes"])
    if m:
        return float(m.group(1)) if m.group(1) else float(os.environ.get("MANUK_QUIET_LOAD", "4"))
    if QUIET_WORDS.search(r["title"] + " " + r["gate"]):
        return float(os.environ.get("MANUK_QUIET_LOAD", "4"))
    return None


def load5() -> float:
    forced = os.environ.get("SPRINT_NEXT_LOAD")  # tests only
    return float(forced) if forced else os.getloadavg()[1]


def malformed(rows: list[dict]) -> list[str]:
    """Rows a hand edit broke: a stray column, a missing one, or a non-integer ring/pri."""
    bad = []
    for n, r in enumerate(rows, start=2):
        if None in r or None in r.values() or not r["ring"].isdigit() or not r["pri"].isdigit():
            bad.append(f"row {n}: {r.get('id')!r}")
    return bad


def main() -> int:
    rows = list(csv.DictReader(GRAPH.open(), delimiter="\t"))
    bad = malformed(rows)
    if bad:
        print("BADGRAPH " + "; ".join(bad))
        return 0
    status = {r["id"]: r["status"] for r in rows}
    for r in rows:
        if r["status"] == "IN_PROGRESS":
            print(f"{r['id']}\t{r['model_floor']}")
            return 0
    deps_of = {r["id"]: [d for d in r["deps"].split(",") if d and d != "-"] for r in rows}
    needed = {d for r in rows if r["status"] != "DONE" for d in deps_of[r["id"]]}

    def met(node_id: str, dep: str) -> bool:
        if status.get(dep) == "DONE":
            return True
        return status.get(dep) == "BLOCKED" and node_id.startswith(dep + ".")

    now = datetime.now()

    def gated(r: dict) -> bool:
        nb = not_before(r)
        return nb is not None and now < nb

    def due(r: dict) -> bool:
        nb = not_before(r)
        if nb is None or now < nb:
            return False
        lb = last_block(r["id"])
        return lb is None or lb < nb

    def revisit(r: dict) -> bool:
        kids = [x for x in rows if x["id"].startswith(r["id"] + ".")]
        return (bool(kids) and not any(x["status"] in ("TODO", "IN_PROGRESS") for x in kids)
                and not gated(r) and not any(gated(x) for x in kids)
                and block_count(r["id"]) < 2)

    load = load5()

    def held(r: dict) -> bool:
        """Rules 5 and 6: too busy for this node, or too deep a chain."""
        q = quiet_threshold(r)
        if q is not None and load >= q:
            return True
        return depth(r["id"]) >= MAX_DEPTH and "DIAGONAL" not in r["notes"]

    def first(r: dict) -> int:
        """0 = a quiet node offered while the box is quiet (it goes first), 1 = everything else."""
        return 0 if quiet_threshold(r) is not None and int(r["ring"]) <= 1 else 1

    ready = []
    for i, r in enumerate(rows):
        if r["status"] in ("TODO", "BLOCKED") and held(r):
            continue
        if r["status"] == "BLOCKED" and (due(r) or revisit(r)):
            ready.append((first(r), int(r["ring"]), int(r["pri"]), i, r))
            continue
        if r["status"] != "TODO" or gated(r):
            continue
        if all(met(r["id"], d) for d in deps_of[r["id"]]):
            ring = int(r["ring"])
            planned = "DIAGONAL" in r["notes"]  # placed by the observer, so not drift
            if depth(r["id"]) >= 2 and r["id"] not in needed and not planned:
                ring += 2
            ready.append((first(r), ring, int(r["pri"]), i, r))
    if not ready:
        print("NONE")
        return 0
    r = min(ready)[4]
    print(f"{r['id']}\t{r['model_floor']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
