# FL.0.a.c: A2 think-gap arm (zero-gap and think-gap published side by side)

Owner amendment 2026-12-28 (docs/research/FINISH-LINE.md "Owner amendments"): A2 stays pinned at 8.2 ms p50 on the zero-gap
trace; a think-gap arm (a fixed 50 ms untimed gap before every tool call, all arms incl. Lightpanda, interleaved in one run) is
published next to it. The zero-gap rows are NOT replaced.

- chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`) on every row. commit 969174259 (manuk-mcp built from a clean worktree of that commit).
- Protocol: N=1, the 8 scripted traces (bench/conc/fixtures.py), 3 interleaved reps. Each rep runs engine-proc-full and lightpanda-mcp
  at think 0 and think 50 ms. Arm and think order alternate per rep. Every cell is caged (8 GB, no swap). host_load1 was 9.7-12.5 across the rows.
- Driver: `bench/conc/fl_0_a_c_think_gap.py 3 docs/sprint/fl/fl0ac --mutant`. Gate: `bench/conc/fl_0_a_c_gate.py fl0ac/fl0ac-rows.tsv [fl0ac/mutant-rows.tsv]`.
- Raw rows: `fl0ac-rows.tsv` (harness columns + think_ms + actions). Red proof: `mutant-rows.tsv` is one engine think-50 cell run with
  CONC1_MUTATE=think-timed (the gap is billed to the call); the gate goes RED on it (`engine: think-50 p50 is +52.6 ms over its zero-gap rep`).

## Result (p50 ms per call, 3 reps; band = min-max over reps)

| arm | zero-gap (think 0) p50 | think-gap (think 50) p50 | zero-gap p95 | think-gap p95 | actions/cell |
|---|---|---|---|---|---|
| engine-proc-full | 7.50 [6.30-7.70] (6.3, 7.5, 7.7) | 5.70 [5.30-11.00] (5.7, 5.3, 11.0) | ~405 | ~400 | 27 |
| lightpanda-mcp | 3.50 [3.30-3.60] (3.3, 3.6, 3.5) | 3.10 [2.70-3.60] (3.1, 2.7, 3.6) | ~13 | ~14 | 35 |

Ratios on the zero-gap band: engine / Lightpanda = 7.50 / 3.50 = 2.1x (bar: <= 2x Lightpanda, i.e. 8.2 ms pinned by the owner).

## Read this before quoting it

- **The FL.0.a.a band is stale at this HEAD.** docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md (006bc2a90) had engine 14.8 [13.5-17.3] and
  Lightpanda 2.8 [2.4-3.5]. Here the zero-gap engine p50 is 6.3-7.7 ms, outside that band (the gate prints it as DRIFT). The
  Between 006bc2a90 and 969174259 the engine changed; host load was 9.7-12.5 here vs 13-19 then. This run does not separate code from host
  effects. A re-band at HEAD is follow-up FL.0.a.c.a.
- **The zero-gap A2 row is now close to its bar.** 7.5 ms against 8.2 pinned: one 3-rep run, not a verdict. FINISH-LINE should not move on it before the re-band (FL.0.a.c.a).
- **Think-gap engine p50 is noisy.** rep 3 read 11.0 ms; the other two reps read 5.3 and 5.7 ms. The gap itself is applied: wall grows by
  ~1.2-1.4 s per cell (27 actions x 50 ms = 1.35 s; see the gate's check 5).
- **Engine p95 is ~400 ms against Lightpanda's ~13 ms** (same as the FL.0.a.a band). The A2 bar is on p50 only; which calls make up the p95 tail was not measured here.
- Call counts differ: engine 27 per cell, Lightpanda 35 (cause not checked here). Both arms run the same traces through the harness, as in the FL.0.a.a band.

## Gate (bench/conc/fl_0_a_c_gate.py)

GREEN on fl0ac-rows.tsv: every row at MANUK_CHROME_PIN, 3 distinct reps per arm and think level, success 1.0 everywhere, the think-50 p50 is within 25 ms of its paired think-0 p50 in every rep (untimed), and the wall grows by >= 0.8 x 50 ms x actions.
RED on mutant-rows.tsv (check 4). The zero-gap drift is printed, not gated.
