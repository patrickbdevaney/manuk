# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a — the pooled wake()->unpark span is the session thread still running, not parked (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only; default off): tokio `on_thread_park` stamp (`phase_park_hook`) on the manuk-session runtime. `ttfb_sched_park` = `ttfb_sched_busy`
(wake() -> first park entry after it: thread still running) + `ttfb_sched_idle` (park entry -> unpark). Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, row `ttfbp_p50_us:sum_gap` <= 50 us.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_sched_busy | 148 | 148 | 148 |
| ttfb_sched_idle | 0 | 0 | 0 |
| ttfb_sched_park | 148 | 148 | 148 |
| sum_gap | 0 | 0 | 0 |

Result: 100% of the ~148 us is the session thread executing between the pooled wake() and its next park; it never parks before the task runs (idle 0). So it is CPU work on
the session thread after the submit (or the task being queued behind it), not epoll/thread wake latency. Which code runs there is the next question (follow-up row).
Red: `--mutate=ttfb_sched_busy` -> `_mutant_drop_busy.tsv`, sum_gap ~148 us FAIL. Data: `_park.tsv`. Note: run with `python3 -I` (bench/conc/bisect.py shadows stdlib). No speed claim.
