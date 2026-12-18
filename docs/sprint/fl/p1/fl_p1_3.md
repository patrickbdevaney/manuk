# FL.P1.3 — cheaper pre_load: null result (chrome_ver=145.0.7632.116)

Release manuk-mcp at HEAD 3a355e617, `MANUK_PHASE_TIMING`, 60 navigates, p50 of the stage:

| page | arm | pre_load ms | build_loaded_total | b_navigate_total |
|---|---|---|---|---|
| script-less tiny | default (drop-first) | 0.197 | 0.364 | 1.002 |
| script-less tiny | MANUK_DROP_BEFORE_LOAD=0 | 0.001 | 0.136 | 0.725 |
| script-less tiny | MANUK_NO_NAV_GC=1 | 0.017 | 0.179 | 0.964 |
| tiny + `<script>` | default | 1.175 | 11.789 | 12.368 |
| tiny + `<script>` | MANUK_DROP_BEFORE_LOAD=0 | 0.022 | 11.479 | 12.089 |
| tiny + `<script>` | MANUK_NO_NAV_GC=1 | 0.045 | 11.654 | 12.266 |

After FL.P1.2 the script-less `pre_load` is 0.2 ms, not 1.1-1.2 (the 1.1 ms was the GC of a realm that no longer exists on that page). On a script page it is 1.18 ms, nearly all `JS_GC`.
Skipping the GC costs memory: w7_p2_check.py steady PSS 55.7 MB (GC) vs 63.6 MB (MANUK_NO_NAV_GC=1), old order 125 MB; still PASS but +8 MB, which fights A3.

Probe: skip `JS_GC` when no DOM realm was built since the last one (patch reverted, not landed). `bench/conc/fl_p1_3_ab.py 3 200` (client wall, script-less page, interleaved):
skip 1.134 [1.130-1.142] ms vs always 1.123 [1.123-1.131] ms; gap -0.019 ms, bar >= 0.5 ms: FAIL. The GC on a realm-less runtime is not a measurable wall cost; the phase_log 0.18 ms is not on the client wall.
Remaining lever is the 1.1 ms GC on script pages, which needs the GC moved off the critical path (idle time after the reply) without a live page: FL.P1.3.a.
