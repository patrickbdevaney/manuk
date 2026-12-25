# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a — the pooled `prewarm_js()` ~145 us is the throwaway-global eval (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only): `manuk_js::prewarm_sub_ns()` exposes the last prewarm's sub-stage clocks (engine_handle, global_eval = `JS_NewGlobalObject` + eval "0", precompile); agent `load_url` hands them to `manuk_net::phase_stamp_prewarm_subs`, which splits `ttfb_root_prewarm` into `ttfb_pw_engine` / `ttfb_pw_global` / `ttfb_pw_precompile` / `ttfb_pw_other`.
Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, rows `ttfbp_p50_us:sum_gap` <= 50 us (last block) and `ttfbp_major_segment` >= 50%.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_pw_engine | 11 | 11 | 11 |
| ttfb_pw_global | 123 | 123 | 124 |
| ttfb_pw_precompile | 10 | 10 | 10 |
| ttfb_pw_other | 1 | 1 | 1 |
| ttfb_root_prewarm | 145 | 145 | 146 |

Result: 85% of the pooled prewarm is the global_eval stage (new SpiderMonkey global + trivial eval) that the already-built runtime repeats on every navigate. No speed claim.
Red: `--mutate=ttfb_pw_global` -> sum_gap 128 us FAIL (`_mutant_drop_global.tsv`). Data: `_pw.tsv`.
