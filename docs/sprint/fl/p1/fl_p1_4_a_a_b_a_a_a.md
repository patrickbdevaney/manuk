# FL.P1.4.a.a.b.a.a.a — wake-up vs dispatch inside the pooled handoff (chrome_ver = 145.0.7632.116)

Change: `ttfb_handoff` splits into `ttfb_wake` (request submitted -> ENTRY of the first `TimedIo` call of any kind, i.e. the connection task's first poll of its IO)
and `ttfb_dispatch` (that poll -> entry of the first >0-byte write). Stamp `IO_POLL_FIRST`, inert unless MANUK_PHASE_TIMING. The stamp is a proxy: it is the first IO
call after submit, clamped into [submit, first write]; an IO call earlier than the task's real poll start is not distinguishable from it.

Commands (3x200, release manuk-mcp, `python3 -I`): `w7_p1ba_attrib.py --keepalive 3 200` -> `_keepalive.tsv`; `... 3 200` -> `_close_arm.tsv` (both exit 0);
red: `--keepalive --mutate=ttfb_wake 1 200` -> `_mutant_drop_wake.tsv`, ttfbh sum_gap 151 us FAIL, exit 1.

| p50 us | close arm (1/2/3) | keep-alive (ka-1/2/3) |
|---|---|---|
| ttfb_handoff | 24 / 23 / 25 | 154 / 159 / 154 |
| ttfb_wake | 17 / 16 / 18 | 151 / 157 / 152 |
| ttfb_dispatch | 7 / 7 / 7 | 2 / 2 / 2 |
| handoff sum_gap | 0 / 0 / 0 PASS | 1 / 0 / 0 PASS |

**Named half: wake-up of the idle connection task (submit -> its first IO poll), ~152 us pooled vs ~17 us fresh (+135 us, >100% of the ~+130 us handoff rise).**
Dispatch inside the task is no slower pooled (2 vs 7 us). Not separated: runtime worker scheduling vs the dispatch-channel waker vs OS thread wake (futex) — all sit
inside "wake". No speed claim, no SCOREBOARD row.
