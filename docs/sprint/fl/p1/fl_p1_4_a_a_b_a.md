# FL.P1.4.a.a.b.a — where the pooled-arm fetch_ttfb rise comes from (chrome_ver = 145.0.7632.116)

Change: `fetch_ttfb` is split into `ttfb_write` (request handed to hyper -> last request byte written to the socket, connect excluded),
`ttfb_server` (that moment -> first response byte read) and `ttfb_read` (first response byte -> head delivered to the caller). The split
comes from a pure-delegation IO wrapper (`TimedIo`, engine/net/src/lib.rs) stamping the last `poll_write*` and the first `poll_read` after it;
the three parts sum to `fetch_ttfb` by construction, so the bench check (<= 0.05 ms, p50) catches a dropped stage, not a clock drift.
Phase lines `ttfb_write/server/read` are inert unless MANUK_PHASE_TIMING is set. (A first version stamped `poll_flush`; hyper flushes an empty
buffer after the response arrives, which moved "write end" past the read and showed server = 0. Fixed: only writes of >0 bytes count.)

Commands (3x200, MANUK_CHROME_PIN=145.0.7632.116, release manuk-mcp, load average 4-8):
`w7_p1ba_attrib.py --keepalive 3 200` -> `fl_p1_4_a_a_b_a_keepalive.tsv` (exit 0); `... 3 200` -> `..._close_arm.tsv` (exit 0);
red: `--keepalive --mutate=ttfb_server 1 200` -> `..._mutant_drop_server.tsv`, ttfb sum_gap 110.0 us FAIL, exit 1.

| p50 us | close arm (1/2/3) | keep-alive (ka-1/2/3) | rise (ka mean - close mean) |
|---|---|---|---|
| ttfb_write | 45 / 45 / 45 | 176 / 170 / 171 | +127 |
| ttfb_server | 109 / 110 / 107 | 111 / 111 / 102.5 | -1 |
| ttfb_read | 10 / 10 / 10 | 16 / 16 / 12 | +5 |
| fetch_ttfb | 166.5 / 168.5 / 166 | 305 / 304 / 288 | +132 |
| sum_gap | 2.5 / 3.5 / 4.0 PASS | 2.0 / 7.0 / 2.5 PASS | |

**Named stage: request-write, +127 us of the +132 us rise (~96%, bar >= 50%); p50 171-176 us pooled vs 45 us fresh.**
The server-response stage (the Python server's keep-alive thread path, the suspect in the follow-up note) is unchanged: ~110 us on both arms.
Not established: why the write is slower on a pooled connection. It spans hyper handing the request to the idle connection task and that task
writing it, so an idle-task wake-up is the obvious candidate, but this run did not separate those. No speed claim, no SCOREBOARD row.
Note ttfb_server (~110 us) is the loopback Python server answering and is not engine time. sum_gap up to 7 us is p50-of-stages vs stage p50.
