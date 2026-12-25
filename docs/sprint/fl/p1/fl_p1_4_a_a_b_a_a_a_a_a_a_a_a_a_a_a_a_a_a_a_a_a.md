# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: phase timing OFF keep-alive client wall

chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN). Binary: target/release/manuk-mcp (built 01:23 from the shared tree, unchanged by this node).
Command: `MANUK_P1BA_PHASE_TIMING={off,on} python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive` (N=200 per run, 5 warm-up navigates dropped).

## Result
| arm | per-run client_wall p50 (ms) | median of run p50s (ms) | per-run p95 (ms) |
|---|---|---|---|
| timing OFF (no MANUK_PHASE_TIMING) | 0.817, 0.797, 0.785 | **0.797** | 1.060, 0.883, 0.987 (median 0.987) |
| timing ON (stamped, the diagnostic) | 1.834, 1.825, 1.855 | **1.834** | not reported by the stamped arm |

The stamped arm matches the earlier 1.79-1.83 ms within run-to-run noise (this session: 1.825-1.855 ms).
Stamped run, for reference: nav_phase_flush (the stamps' own stderr writes) = 766-771 us, 42% of the wall; all existing gates PASS.
With timing off, the stamps write nothing and the pooled client wall is about 0.80 ms p50 (about 2.3x lower than the stamped arm).
This is a diagnostic-run comparison of the same binary. It is not a SCOREBOARD claim and does not claim a production speedup on any task.

## Gate
`python3 -I bench/conc/w7_p1ba_timing_gate.py docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a.timing-off.tsv docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a.timing-on.tsv` -> stamped median 1.834 > timing-off median 0.797: PASS (rc=0).
Mutant (red case): the timing-off median forced to 2.500 -> FAIL (rc=1). Swapping the two files fails on a missing row (rc=1).
The timing-on arm is the mutant the node names: it reads higher than the timing-off arm.

## Script change
`bench/conc/w7_p1ba_attrib.py` gains `MANUK_P1BA_PHASE_TIMING=on|off` (default on = previous behavior). `off` removes the variable from the child
env (the engine gates on presence, not value), skips the stderr stage parse, and reports only the client-wall p50/p95 per run plus the median.
