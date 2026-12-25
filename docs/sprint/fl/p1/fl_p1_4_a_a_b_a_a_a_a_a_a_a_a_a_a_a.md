# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a — the root-future ~150 us is `prewarm_js()`, the second arm of `load_url`'s `join` (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only): `manuk_net::phase_stamp_prewarm` stamps entry/exit of the `futures_util::future::join` arm in agent `load_url` that runs `manuk_page::prewarm_js()`; the join polls it right after the fetch arm (request future) returns Pending.
`ttfb_rest_root` = `ttfb_root_prewarm` (arm exit - entry) + `ttfb_root_other`.
Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, rows `ttfbw_p50_us:sum_gap` <= 50 us (second block) and `ttfbw_major_segment` >= 50%.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_root_prewarm | 148 | 146 | 148 |
| ttfb_root_other | 1 | 1 | 1 |
| ttfb_rest_root | 149 | 147 | 149 |

Result: 99% of the pooled ~150 us between the request yielding and the connection task's first poll is the synchronous `prewarm_js()` call (it runs on the session thread before the connection task can be polled). No speed claim.
Red: `--mutate=ttfb_root_prewarm` -> sum_gap 146 us FAIL (`_mutant_drop_prewarm.tsv`). Data: `_root.tsv`.
