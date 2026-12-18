# FL.P1.6 tokio runtime sizing: null result (chrome_ver=145.0.7632.116)

Arm: net runtime `worker_threads(2)` vs tokio default (MANUK_NET_WORKERS=0), `bench/conc/fl_p1_6_ab.py 3`, /heavy N=5 engine-proc-full.
PSS/agent: capped 43.45 [43.37-43.49] vs default 43.44 [43.39-43.50] MB; gap -0.11 MB (bar >= 1.5): FAIL, bands overlap.
Threads after navigate /heavy (both arms): 15 = 8 JS Helper, manuk-js-watchd, manuk-mcp, manuk-session, 4 tokio-rt-worker.
The net runtime's workers are not even spawned on this path (4 tokio workers in both arms, 2 are mcp serve()'s); Pss 63.5 vs 63.1 MB, Pss_Anon 39.05 vs 39.02 MB on one agent.
The 3.6 MB livealloc figure is not worker stacks/queues (untouched stack pages are not resident); engine change reverted, nothing landed.
Remaining A3 candidates: the 8 SpiderMonkey JS Helper threads (cap helper-thread count; FL.P1.6.a).
