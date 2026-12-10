# CPU.4.c — what runs in the navigate tail, and what was redundant — chrome_ver=145.0.7632.116

The tail (last load phase -> navigate reply, `manuk-mcp navigate`) runs: `settled()` (pump timers/fetches, relayout if dirty; real work),
then `session.tree()` -> `b.tree()` (a11y build, 7 ms on rfc-editor) + `shield()` + click-hint promotion, `seed`, `snapshot`, `lines`+`fit`,
then `warn()` which calls `shield()` again. Per-stage process cpu (`MANUK_PHASE_TIMING=1` now prints `cpu_ms=` on every phase line,
`nav_tree`/`nav_seed`/`nav_lines`/`nav_fit` are new lines) showed **the shield (`AgentBrowser::shield`, ~13 ms on rfc-editor, a walk
over every box/node) computed 4 times per navigate** (twice in `tree()`, once in `snapshot`, once in `warn()`), 4 x 13 = 52 of the ~66 ms.

## Cut
`AgentBrowser::shield` caches its result keyed by (DOM mutation count, box geometry hash by value) — the facts of the page's own a11y
cache key — and `tree()` reads the shield once instead of twice. First call is unchanged. Navigate output is byte-identical
(port and doc counter normalised). `MANUK_SHIELD_CACHE_MUTATE=off` restores recompute-every-call, `=stale` never invalidates (red mutants).

## Result (`gate.py`, 3 runs via cpu4/attrib.py mcp arm, medians of the "navigate tail" row, host load ~5)
| page | before, same tree (cache off) | after |
|---|---|---|
| rfc-editor | 0.075 | **0.048** (bar <= 0.05) |
| mdn-css | 0.073 | 0.065 |
The cpu4 baseline was 0.129 rfc / 0.157 mdn on a busier host (load 8-20) and an older tree; read the same-tree column. Margin on rfc is thin
(runs 0.048-0.049; a second run of the same code read 0.051 under different load — see `gate.out` history in git). mdn's remaining 0.065 is
the first (uncached) a11y+shield build on a 600-line tree, not a repeat. Remaining rfc tail: settle 7 ms, a11y 7 ms, first shield 13 ms.
Gate red proofs in `gate.out`: cache off -> 0.075 > 0.05 red; stale cache -> second navigate (a page with hidden text) shows the wrong shield marker, red.
