# FL.P1.4.a.a.b.a.a.a.a — wake() call vs scheduling inside the pooled idle-task wake-up (chrome_ver = 145.0.7632.116)

Change: `ttfb_wake` splits into `ttfb_wake_call` (request submitted -> first `Waker::wake` on a hyper-spawned task) and `ttfb_wake_sched`
(that call -> the task's first IO poll = runtime scheduling + OS thread wake-up). Mechanism: `ProbeExec` (executor for the pooled clients) wraps each spawned
hyper task, only under MANUK_PHASE_TIMING, in a `WakeProbe` whose waker stamps `TASK_WAKE_FIRST` on first wake. No stamp (busy task) puts the whole wake in sched.

Commands (3x200, release manuk-mcp, `python3 -I`): `w7_p1ba_attrib.py --keepalive 3 200` -> `_keepalive.tsv`; `... 3 200` -> `_close_arm.tsv` (both exit 0);
red: `--keepalive --mutate=ttfb_wake_sched 1 200` -> `_mutant_drop_wake_sched.tsv`, ttfbk sum_gap 147 us FAIL, exit 1.
(Dropping wake_call, 5 us, stays under the 50 us tolerance: PASS — the check can only go red on the half that owns the rise.)

| p50 us | close arm (1/2/3) | keep-alive (ka-1/2/3) |
|---|---|---|
| ttfb_wake | 18 / 16.5 / 18 | 150 / 150.5 / 152 |
| ttfb_wake_call | 18 / 16.5 / 18 | 4 / 4 / 4 |
| ttfb_wake_sched | 0 / 0 / 0 | 146 / 146 / 147 |
| wake sum_gap | 0 / 0 / 0 PASS | 0 / 0.5 / 1 PASS |

**Named half: wake() -> first poll (scheduling + thread wake-up), ~146 us pooled vs 0 us fresh (~97% of the ~+135 us rise).** The wake() call itself is 4 us.
Fresh arm: the stamp lands at the first poll (the spawn path), so its ~17 us sits in "call" (submit -> spawn); not comparable half-for-half.
Not separated: tokio worker park/unpark (futex) vs cross-worker steal vs CPU idle-state exit. No speed claim, no SCOREBOARD row.
