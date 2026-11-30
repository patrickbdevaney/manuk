# W7.H7 scroll smoothness bench (chrome_ver=145.0.7632.116)

`node scripts/scroll-bench.mjs 3` — 4 local fixtures (tests/fixtures/scroll: light, heavy shadow/gradient cards, fixed header, busy script), 60 wheel steps, 3 runs.
Rows: `docs/sprint/w7/SCROLL-BENCH.tsv`. Bar (HUMAN-UX scroll-smooth): manuk p95 <= 16.7 ms and <= max(Chrome p95, 16.7).

What is and is not compared (stated, not hidden):
- manuk arm = `manuk frame-bench`: CPU paint cost of one scrolled viewport (no present, no page script). It says nothing about a busy script stalling scroll, so the `busy` row is NOT evidence of immunity (follow-up W7.H7.c).
- Chrome arm = rAF frame interval under wheel scroll in headless; vsync-capped, so ~16.7 ms is its floor, not its work.

Result (3 runs): light 3.5-4.2 ms, fixedhdr 3.6 ms, busy 3.5 ms: all inside the bar; heavy 90.9-92.0 ms, 100% dropped: 3/12 rows OVER (lost, attacked by W7.H7.a/b).
Before the viewport cull (same HEAD otherwise): light 5.83, heavy 111. Cull: off-screen items/groups are skipped in `render_scrolled` (engine/paint), proven byte-identical by engine/page/tests/g_h7_scroll_cull.rs (cull-too-eager mutant goes red).
Gate can go red: `STALL_MS=20 node scripts/scroll-bench.mjs 1` -> 4/4 OVER.
