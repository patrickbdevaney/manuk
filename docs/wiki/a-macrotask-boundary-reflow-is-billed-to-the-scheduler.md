# A macrotask boundary forces a reflow, and the React scheduler is billed for it — bestbuy h52, 5 s

**USABLE.1.d.a.a.a.a.** The 5 s preemption of the bestbuy (h52) deferred drain was assigned to the React
scheduler's MessageChannel chain (USABLE.1.d.a.a.a). Timing each macrotask shows where the time goes:

```text
MANUK_TASK_MS=1 manuk render https://www.bestbuy.com/ --gui-path     (one TASKMS line per macrotask)
run   scheduler ms (n)     of which forced reflow   non-scheduler ms   top-3 share of 5 s
t4    3884 (66)            3506                     312                83.9%
t5    3896 (67)            3518                     313                84.2%
t6    3867 (62)            3486                     311                83.6%
```

- The scheduler callback itself is ~378 ms per run (ms minus reflow), which matches the callback-only
  wrapper's 370 ms. The other ~3.5 s is `reflow_n=1` per task at ~51 ms: the macrotask boundary
  (`__manukTransitionTick` → `force_reflow_if_stale`, run inside the task's eval before the callback).
- The non-scheduler tasks are ~6% of the drain. The drain is cut at 5.0 s because each of its ~65
  boundaries lays out the page, not because any page task is slow.
- Which condition forces the reflow every task (`any_running_realtime()` or `is_live()`) is not yet known:
  follow-up USABLE.1.d.a.a.a.a.a.

**Why it matters:** a per-task average hides this. The callback-only wrapper said "the scheduler is cheap"
and was right about the callback, but the drain still hit the wall, because the cost sat in the boundary.

**How to apply:** `MANUK_TASK_MS=1` prints `TASKMS ms= reflow_ms= reflow_n= at= ran|cut name=` per task.
Analyse with `docs/sprint/evidence/USABLE.1.d.a.a.a.a/taskms.py` (its `--self-test` must exit 0). Read
`reflow_ms` before blaming a callback. Evidence: docs/sprint/evidence/USABLE.1.d.a.a.a.a/SUMMARY.txt (chrome_ver=145.0.7632.116).
