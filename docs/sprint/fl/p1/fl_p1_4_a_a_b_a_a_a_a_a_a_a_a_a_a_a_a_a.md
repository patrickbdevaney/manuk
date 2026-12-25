# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a — the pooled prewarm's throwaway global: JS_NewGlobalObject is 63% of it (chrome_ver = 145.0.7632.116)

Change (MANUK_PHASE_TIMING only): a 4th prewarm sub-clock stamps the end of `JS_NewGlobalObject` inside `prewarm_global_eval`; `ttfb_pw_global` is split into `ttfb_pw_gnew` (new global) + `ttfb_pw_geval` (`evaluate_script("0")`).
Gate: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`, rows `ttfbg_p50_us:sum_gap` <= 50 us and `ttfbg_major_segment` >= 50% of ttfb_pw_global.

| p50 us (3x200 ka) | run 1 | run 2 | run 3 |
|---|---|---|---|
| ttfb_pw_gnew | 80 | 80 | 80 |
| ttfb_pw_geval | 48 | 46 | 46 |
| ttfb_pw_global | 126.5 | 126 | 126 |

Result: JS_NewGlobalObject (realm creation) holds 63% (80 us); the trivial eval 37% (~46 us). The throwaway global exists so mozjs registers its lazily-created thread-locals and warms the first compile; once the runtime is built on a pooled navigate it is repeated for nothing the page keeps (the page makes its own global). Whether it can be dropped/deferred is the follow-up node. No speed claim.
Red: `--mutate=ttfb_pw_gnew` -> sum_gap 80 us FAIL x3 (`_mutant_drop_gnew.tsv`). Data: `_gz.tsv`.
