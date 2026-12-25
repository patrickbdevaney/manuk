# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a — the ~150 us after the pooled wake() is NOT the request future's own poll; it is after that poll returns (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only): `CallerProbe` wraps the pooled `Client::request` future and stamps the first poll RETURN after the first task wake. `ttfb_sched_busy` =
`ttfb_busy_caller` (wake() -> that poll returns: hyper send_request / pool code) + `ttfb_busy_rest` (poll return -> connection task's first poll).
Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, rows `ttfbz_p50_us:sum_gap` <= 50 us and `ttfbz_major_segment` >= 50%.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_busy_caller | 0 | 0 | 0 |
| ttfb_busy_rest | 153.5 | 152 | 155 |
| ttfb_sched_busy | 154 | 153 | 155 |

Result: the caller's poll returns at the wake() (caller 0 us); 99-100% of the ~150 us is the session thread running AFTER the request future yields and BEFORE the
connection task's first poll (enclosing task unwinding / other tasks / scheduler on that thread). Red: `--mutate=ttfb_busy_rest` -> sum_gap 156-159 us FAIL
(`_mutant_drop_rest.tsv`). Data: `_busy.tsv`. No speed claim.
