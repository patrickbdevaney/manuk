# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: attribute engine_other

chrome_ver=145.0.7632.116. Binary: manuk-mcp release, `python3 -I bench/conc/w7_p1ba_attrib.py 3 200 --keepalive`.

## Finding
The ~840-960 us `engine_other` bucket (~40% of the pooled client wall) was the diagnostic's own stderr writes. With
MANUK_PHASE_TIMING set, every `phase_log` inside `b_navigate_total` did an `eprintln` (plus a cpu clock read). Holding those lines
(`phase_defer_begin`/`flush` around the engine navigate in `session.rs::navigate`) and writing them after the total is read took
`engine_other` from ~900 us to 36 us (31 us unstamped + 4 us build tail), and the client wall from 2.1-2.3 ms to 1.79-1.83 ms.
The writes did not vanish: they moved to a new stamp `nav_phase_flush` (~770 us, ~43% of the wall), which exists only while
MANUK_PHASE_TIMING is on. With it off nothing is written. This note does not claim a production speedup: the bench is a diagnostic run.

New stamps: nav_enter, lu_post_join, lu_settle_drop, nav_exit (all 0 us p50), build_tail (4 us), nav_phase_flush (768-777 us).
Remainder `engine_unstamped` 31 us = 1.7% of wall (bar <=15%). Partition gap 1.4-8.0 us (0.1-0.4%, bar <=10%).
`pooled_largest_stage`: none (largest bucket `nav_phase_flush`, 43%, diagnostic-only).

## Mutant
`--mutate=nav_phase_flush`: partition gap 776-778 us = 42-43%, FAIL x3, bench exits 1.
Files: `*.keepalive-base.tsv`, `*.keepalive-mutant-nav_phase_flush.tsv`.

## Follow-up
The honest pooled production wall needs a run with MANUK_PHASE_TIMING off (client wall only); the stamps cannot see it.
