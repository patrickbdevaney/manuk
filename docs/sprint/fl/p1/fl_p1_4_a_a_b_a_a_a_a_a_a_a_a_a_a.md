# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a — the ~150 us is the session ROOT future's own code after the request future yields (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only): `RootProbe` wraps the session runtime's `block_on` root future (mcp `session_loop`) and stamps the first poll RETURN after the caller's poll returned.
`ttfb_busy_rest` = `ttfb_rest_root` (caller poll returns -> root future poll returns) + `ttfb_rest_post` (root returns -> park entry: scheduler + any spawned task polled first).
Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, rows `ttfbr_p50_us:sum_gap` <= 50 us and `ttfbr_major_segment` >= 50%.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_rest_root | 149.5 | 149.5 | 150 |
| ttfb_rest_post | 0 | 0 | 0 |
| ttfb_busy_rest | 150 | 150 | 150.5 |

Result: 100% of the ~150 us is code inside the root (Hub job) future's poll, after the request future returns Pending; no spawned task or scheduler work precedes the connection task.
Red: `--mutate=ttfb_rest_root` -> sum_gap 145-152 us FAIL (`_mutant_drop_root.tsv`). Data: `_rest.tsv`. No speed claim.
