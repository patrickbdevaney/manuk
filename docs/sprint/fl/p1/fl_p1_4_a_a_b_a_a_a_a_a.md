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

## Resolution (re-run 2026-12-25): code-level control arm — `--control-global`
The descendant nodes (.a.a.a.a.a.a … .a×18) showed the premise was wrong: the pooled fetch runs on the session current-thread runtime
(no worker park/unpark), and the ~146 us between wake() and the connection task's first poll was the session thread running
`prewarm_js`'s per-navigate throwaway JS global (JS_NewGlobalObject + eval "0"). That global is now skipped after the first per thread;
`MANUK_PREWARM_ALWAYS_GLOBAL=1` restores it. The control is therefore that code path, not a runtime flavour.

`python3 -I bench/conc/w7_p1ba_attrib.py --keepalive --control-global 3 200` runs, interleaved on the same binary:
reference arm `ka` = global per navigate (the behaviour the 146 us was measured under) and control arm `skipglobal` = today's default.
`--mutate-control` runs the control with the global restored (red case).

| ttfb_wake_sched p50 us | run 1 | run 2 | run 3 | median |
|---|---|---|---|---|
| ka (global per navigate) | 150 | 154 | 150 | 150 |
| skipglobal (default) | 33 | 32 | 33 | 33 |
| mutant: skipglobal with global restored | — | — | — | 152 (ref 151) |

Verdict: `arm_removing_ge50pct skipglobal PASS` (removes 78%), exit 0 (`fl_p1_4_a_a_b_a_a_a_a_a_ctrl.tsv`);
mutant `none FAIL`, -1%, exit 1 (`fl_p1_4_a_a_b_a_a_a_a_a_ctrl_mutant.tsv`). The pin arms are unchanged (`--pin=4` still runs).
The residual ~33 us is the remaining prewarm (~31 us, see the .a×18 node) and is not worker wake-up. chrome_ver=145.0.7632.116. No SCOREBOARD row, no speed claim.
