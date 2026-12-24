# FL.P1.4.a.a.b.a.a — what the pooled request-write rise is made of (chrome_ver = 145.0.7632.116)

Change: `ttfb_write` splits into `ttfb_handoff` (request handed to hyper -> ENTRY of the first >0-byte `poll_write*` on the connection, connect
excluded) and `ttfb_sock` (that entry -> exit of the last write, i.e. the write call itself). `TimedIo` stamps the entry (`IO_WRITE_FIRST`); phase
lines `ttfb_handoff` / `ttfb_sock` are inert unless MANUK_PHASE_TIMING. (A first version stamped the first write's exit; hyper sends the request in one
write, so sock read 0.0 on every run, which made the sub-stage vacuous. Fixed by stamping the entry.)

Commands (3x200, MANUK_CHROME_PIN=145.0.7632.116, release manuk-mcp): `python3 -I w7_p1ba_attrib.py --keepalive 3 200` -> `fl_p1_4_a_a_b_a_a_keepalive.tsv` (exit 0);
`... 3 200` -> `..._close_arm.tsv` (exit 0); red: `--keepalive --mutate=ttfb_handoff 1 200` -> `..._mutant_drop_handoff.tsv`, ttfbw sum_gap 152 us FAIL, exit 1.
(Run with `python3 -I`: bench/conc/bisect.py shadows the stdlib module otherwise.)

| p50 us | close arm (1/2/3) | keep-alive (ka-1/2/3) | rise (mean) |
|---|---|---|---|
| ttfb_write | 45 / 44 / 47 | 170 / 170 / 170 | +124.7 |
| ttfb_handoff | 25 / 23 / 25.5 | 154 / 153 / 154 | +129.2 |
| ttfb_sock | 21 / 21 / 21 | 16 / 16 / 16 | -5 |
| write sum_gap | 1.0 / 0 / 0.5 PASS | 0 / 1.0 / 0 PASS | |

**Named sub-stage: hyper-handoff-to-connection-task, +129 us against a +125 us write rise (>100%, bar >= 50%); p50 ~154 us pooled vs ~24.5 us fresh.**
The socket write itself is no slower pooled (16 us vs 21 us). So the slow part is the time between the caller submitting the request and the connection
task reaching its first write: on a pooled connection that task is parked idle and must be woken (and, on a multi-thread runtime, scheduled onto a worker);
a fresh connection's task is spawned already running. Not established: whether the cost is the wake-up latency, the runtime's worker hand-off, or hyper's
dispatch channel; this run does not separate those. No speed claim, no SCOREBOARD row.
