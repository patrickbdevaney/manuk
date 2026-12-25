# FL.P1.4.a.a.b.a.a.a.a.a — CPU-pinned control arm for the pooled wake->first-poll delay (chrome_ver = 145.0.7632.116)

Change: `w7_p1ba_attrib.py --keepalive --pin=<cpulist> [--pin=..] R N` runs the keep-alive server under `taskset -c <list>` next to the unpinned arm
(interleaved) and prints a control verdict: the arm whose ttfb_wake_sched p50 is >= 50% below the unpinned arm. `--mutate-pin` runs the "pinned" arms unpinned.
Command: `python3 -I bench/conc/w7_p1ba_attrib.py --keepalive --pin=4 --pin=4,5 3 200` -> `_pin.tsv` (exit 1: verdict FAIL).

| ttfb_wake_sched p50 us | run 1 | run 2 | run 3 | median |
|---|---|---|---|---|
| unpinned (ka) | 149 | 148.5 | 148 | 148.5 |
| pinned cpu 4 | 148 | 148 | 116.5 | 148 |
| pinned cpus 4,5 | 149 | 151 | 151.5 | 151 |

Result (negative): pinning removes 0% (one outlier run at 116.5 us on cpu 4, not repeated). The ~148 us is NOT cross-CPU wake-up cost; it is the same with all threads on one CPU.
No arm removes >= 50%, so the gate's "arm named" is not met. Remaining candidates need an engine change (current-thread runtime / worker spin): see the follow-up row.
No speed claim, no SCOREBOARD row.
