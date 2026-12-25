#!/usr/bin/env python3
"""Sum MANUK_TASK_MS per-task rows from a render log: top-3 named tasks in the first (deferred) drain.

usage: taskms.py LOG [--window-ms 5000] [--min-share 0.5]
Reads `TASKMS ms=.. at=.. ran|cut name=".."` lines up to the first `PREEMPTED` warning (the deferred
drain's cut). Exit 0 if the top-3 sum >= min-share * window, else 1. `--self-test` runs built-in
mutants (a log whose tasks sum to 10% must go red) and must exit 0 only if every mutant is judged red.
"""
import re
import sys

LINE = re.compile(r'TASKMS ms=([0-9.]+) (?:reflow_ms=([0-9.]+) reflow_n=[0-9]+ )?at=([0-9.]+) (ran|cut) name="(.*)"$')


def analyse(lines, window_ms, min_share):
    """Rows of the FIRST drain only: from the first TASKMS row up to the first PREEMPTED warning, or to
    the first row whose `at` goes backwards (a new drain restarts its clock at 0)."""
    rows = []
    for ln in lines:
        if 'PREEMPTED' in ln and rows:
            break
        m = LINE.search(ln.rstrip('\n'))
        if not m:
            continue
        at = float(m.group(3))
        if rows and at < rows[-1][1]:
            break
        rows.append((float(m.group(1)), at, m.group(4), m.group(5), float(m.group(2) or 0.0)))
    if not rows:
        return None, rows, []
    by = {}
    for ms, _at, _st, name, _rf in rows:
        by.setdefault(name, [0.0, 0])
        by[name][0] += ms
        by[name][1] += 1
    top = sorted(by.items(), key=lambda kv: -kv[1][0])[:3]
    top_sum = sum(v[0] for _, v in top)
    return top_sum / window_ms, rows, top


def main(argv):
    if argv and argv[0] == '--self-test':
        ok = True
        base = ['TASKMS ms=%.3f at=%.3f ran name="%s"' % (ms, i * 10.0, n) for i, (ms, n) in enumerate([
            (2000.0, 'A'), (1500.0, 'B'), (900.0, 'C'), (100.0, 'D')])]
        cases = {
            'real-shape (top3 = 4400/5000 = 88%)': (base, 0),
            'mutant: ten 50 ms tasks (top3 = 150/5000 = 3%)': (['TASKMS ms=%.3f at=0.0 ran name="%s"' % (50.0, 'T%d' % i) for i in range(10)], 1),
            'mutant: no TASKMS rows at all': (['x'], 1),
        }
        for label, (lines, want) in cases.items():
            share, rows, top = analyse(lines, 5000.0, 0.5)
            got = 1 if (share is None or share < 0.5) else 0
            print('%-45s share=%s rows=%d rc=%d want=%d' % (label, 'None' if share is None else '%.3f' % share, len(rows), got, want))
            ok = ok and got == want
        print('SELF-TEST', 'PASS' if ok else 'FAIL')
        return 0 if ok else 2
    log = argv[0]
    window = 5000.0
    min_share = 0.5
    if '--window-ms' in argv:
        window = float(argv[argv.index('--window-ms') + 1])
    with open(log, errors='replace') as f:
        lines = f.readlines()
    share, rows, top = analyse(lines, window, min_share)
    print('tasks_before_cut=%d ran=%d cut=%d total_task_ms=%.1f reflow_ms=%.1f' % (
        len(rows), sum(1 for r in rows if r[2] == 'ran'), sum(1 for r in rows if r[2] == 'cut'),
        sum(r[0] for r in rows), sum(r[4] for r in rows)))
    for name, (ms, n) in top:
        print('top ms=%.1f n=%d name=%s' % (ms, n, name[:120]))
    # The node's title asks about NON-scheduler tasks: the React scheduler is the MessageChannel
    # callback (`p1.onmessage`). Report the non-scheduler share and its own top-3 beside the gate's.
    sched = lambda nm: 'p1.onmessage' in nm
    ns = {}
    for ms, _at, _st, name, _rf in rows:
        if not sched(name):
            ns.setdefault(name, [0.0, 0])
            ns[name][0] += ms
            ns[name][1] += 1
    ns_total = sum(v[0] for v in ns.values())
    print('scheduler_ms=%.1f (n=%d) reflow_in_scheduler_ms=%.1f' % (
        sum(r[0] for r in rows if sched(r[3])), sum(1 for r in rows if sched(r[3])),
        sum(r[4] for r in rows if sched(r[3]))))
    print('non_scheduler_ms=%.1f share_of_window=%.3f' % (ns_total, ns_total / window))
    for name, (ms, n) in sorted(ns.items(), key=lambda kv: -kv[1][0])[:3]:
        print('non_scheduler_top ms=%.1f n=%d name=%s' % (ms, n, name[:120]))
    if share is None:
        print('SHARE none (no TASKMS rows) -> RED')
        return 1
    print('top3_share_of_window=%.3f window_ms=%.0f -> %s' % (share, window, 'GREEN' if share >= min_share else 'RED'))
    return 0 if share >= min_share else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
