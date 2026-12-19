# FL.P1.3.a — per-navigation JS GC + malloc_trim moved to idle time (chrome_ver=145.0.7632.116)

Change: a navigation drops the old page and records `manuk_js::defer_gc()`; the mcp session loop runs `manuk_agent::run_idle_gc()` (JS_GC + malloc_trim) after 20 ms of quiet, and a still-pending collection runs at the start of the next navigate. `MANUK_IDLE_GC=0` = old eager order, `MANUK_IDLE_GC=never` = red mutant.

Latency: `bench/conc/fl_p1_3_a_ab.py 3 200` (script page, 60 ms think gap, interleaved, release manuk-mcp):
idle 4.648 [4.637-4.681] ms vs eager 7.706 [7.689-7.831] ms; gap 3.009 ms, bar >= 0.8: PASS. `--mutate=always` (both arms eager): gap -1.138 ms, FAIL.
Memory: `w7_p2_check.py` steady PSS after rfc>w3c>mdn>form: idle 109.9 MB vs eager (MANUK_IDLE_GC=0) 109.7 MB (+0.2 MB, bar +1); old order 232-269 MB. `MANUK_IDLE_GC=never`: 203.4 MB (+94 MB, red).
Caveat: absolute PSS is higher than FL.P1.3's 55.7 MB (different page set state on this run); the comparison is same-binary, same-run.
