# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: name the largest remaining pooled stage

chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN). Binary: manuk-mcp release built from HEAD 88433a43f (the prewarm global skip is in).
Command: `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive` (3 runs x 200 navigates, keep-alive arm).

## What the gate checks
The client wall of a pooled navigate is partitioned exhaustively into the NAMED stages plus three derived buckets
(session_other, engine_other, transport = wall - call_total). The new line `pooled_largest_stage` names the largest bucket when
it holds >= 50% of the wall, else states `none`. The partition check (|wall - sum of buckets| <= 10% of wall) is what makes it
able to go red; it is new in this node and is not a pre-registered bar.

## Result (base, 3 runs, p50 us unless noted)
| bucket | run 1 | run 2 | run 3 |
|---|---|---|---|
| client_wall (ms) | 2.09 | 2.30 | 2.25 |
| engine_other (derived) | 843 | 962 | 935 (~40%) |
| load_async | 434 | 488 | 482 (~21%) |
| fetch_join_total | 245 | 260 | 247 |
| pre_load | 102 | 103 | 103 |
| nav_fit | 126 | 148 | 146 |
| session_other (derived) | 120 | 128 | 127 |
| transport (derived) | 114 | 119 | 113 |
| webmcp_poll | 59 | 58 | 57 |
| ttfb_root_prewarm (inside fetch join) | 39 | 41 | 40 |
| pw_global (skipped) | 12 | 13 | 12 |

Verdict per run: `pooled_largest_stage none`, largest bucket `engine_other` 38-42% of client wall. Partition gap 5-30 us (0.2-1.4%): PASS.
Largest NAMED stage is `load_async` (~21%). No stage reaches 50%, so the gate states none.

`engine_other` is b_navigate_total minus fetch_join_total, pre_load, load_async, finish_loading and service_websockets. It holds
time between those stamps (the phase_log writes, the fetch-branch emission, untimed glue). This note does not claim a cause; it
is unattributed and is a follow-up row.

## Mutant (red case)
`--mutate=load_async` drops load_async from the partition: `pooled_partition_gap` 393-463 us = 21-24% of wall, FAIL in all 3 runs,
`pooled_largest_stage` line FAIL. File: `fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a.keepalive-mutant-load_async.tsv`.

## Pre-existing check that is red on this run (not changed)
The older `sum_check_gap` (wall vs NAMED only, TOL 1.0 ms) FAILs on this box: 1.007 / 1.114 / 1.094 ms (base run), and in the
earlier run 1.20 / 0.99 / 1.12 ms. The earlier baseline recorded in fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a.new.tsv passed at
0.84-0.94 ms. The check excludes engine_other (~0.8-0.96 ms) by construction, so it passes only while that bucket stays under 1 ms.
The bench exits 1 because of it. The threshold was not edited. Whether to change that check is an owner decision.

Raw: `fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a_a.keepalive-base.tsv`, `...keepalive-mutant-load_async.tsv`.
