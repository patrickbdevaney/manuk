# FL.P1.4.a.a.b.a.a.a.a.a.a.a — pooled ttfb_wake_sched split into park / runq / task (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only; default off): three stamps on the manuk-session current-thread runtime — worker unpark (tokio `on_thread_unpark`),
spawned-task poll entry (`WakeProbe::poll`), first IO poll. `ttfb_wake_sched` = `ttfb_sched_park` (wake() -> first unpark after it) + `ttfb_sched_runq`
(unpark -> task poll entry) + `ttfb_sched_task` (poll entry -> first IO poll). Gate: `w7_p1ba_attrib.py --keepalive 3 200` row `ttfbs_p50_us:sum_gap` <= 50 us (script tol 0.05 ms).

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_sched_park | 146 | 146 | 147 |
| ttfb_sched_runq | 0 | 0 | 0 |
| ttfb_sched_task | 0 | 0 | 0 |
| ttfb_wake_sched | 147 | 147 | 147 |
| sum_gap | 1 | 1 | 0 |

Result: ~all of the ~147 us is wake() -> the worker's next unpark; once the worker is back, the task polls at once (runq 0, task 0). Caveat: the interval also
contains whatever the session thread does between wake() and its next park, so it is "time until the worker next returns from park", not necessarily epoll latency.
Red: `--mutate=ttfb_sched_park` -> `_mutant_drop_park.tsv`, sum_gap ~146 us FAIL, exit 1. Data: `_sched.tsv`. No speed claim.
