# W7.P2 — where an engine agent's memory goes, and the first cut

chrome_ver = 145.0.7632.116 on every row (`MANUK_CHROME_PIN`). Host: shared dev box, load 28-42 during the grids — comparable within this file only.
Instruments: `/proc/<pid>/smaps` by mapping (`bench/conc/w7_p2_tools/smaps_by_mapping.py`), a `LD_PRELOAD` live-allocation tracker with symbolised stacks
(`bench/conc/w7_p2_tools/livealloc.c` + `livealloc_report.py`; needs a non-stripped build: `CARGO_PROFILE_RELEASE_STRIP=none`), and the W7.A0 harness grid. Raw: `grid-*.tsv`.

## 1. One engine process, by mapping and by page (fresh process, one navigate each, PSS sampled every 10 ms)

| state | PSS MB |
|---|---|
| idle (after `initialize`) | ~10 |
| after a 15-node form page | ~32-35 (a JS realm + preludes + fonts ≈ +22) |
| after /heavy (1500 rows) / rfc / w3c / mdn alone (peak) | 68 / 59 / 85 / 68 |
| same, walked in ONE process rfc>w3c>mdn>form, end of walk (before) | 99-126 |

By mapping at the end of a long walk (232 MB run): anonymous heap ~197 MB, binary text 19.6 MB + rodata 6.2 MB (file-backed; shared between N processes, so PSS/N), SpiderMonkey GC heap 7.5 MB,
JIT code 0.3 MB, mapped fonts ~1.0 MB. **Almost all of the growth is anonymous malloc heap**, not the binary, the fonts or the JS GC heap.

## 2. What the anonymous heap held (live allocations ≥16 KB, after navigating to a 15-node page at the end of rfc>w3c>mdn>form)

Before the fix 43.0 MB was live in large allocations after the walk, of which:

| holder | MB | note |
|---|---|---|
| decoded page images (`decode_bitmap_uncapped`, RGBA ≤1080p) | ~28 (16.2 + 7.4 + 4.8) | of **previous** pages, kept alive by `canvas::RAW_SOURCES` (an `Rc` per image) and `SOURCES` (a premultiplied copy) — `canvas::reset()` existed and **nothing called it** |
| image bytes read from the network (`read_to_end`) | 2.2 | |
| swash shaper feature stores (`FeatureStoreBuilder`) | 1.7 | |
| SpiderMonkey source strings (`SharedImmutableStringsCache`) | 0.9 | |
| `FontContext::new` (fonts) | 0.8 x2 | per session + per scratch thread-local |

After the fix: 13.3 MB live in large allocations at the same point (images of previous pages gone). Image bitmaps of the CURRENT page remain the largest single item (w3c alone: 16.2 + 7.4 + 4.8 = 28 of its 37.9 MB of live large allocations): each is held at decode size
(up to 1080p, 8 MB) regardless of the size it is laid out at — the next cut (W7.P2.a).

A second, smaller effect: the old document stayed alive while the next one loaded, so the peak was old + new (rfc 59 MB then w3c 85 MB alone peaked at 125-135 MB in one process).

## 3. The cut

`AgentBrowser::build_loaded` now, once the new document has been fetched: drops the old `Page`, clears the layout memo (`manuk_page::forget_layout_memo`), clears the canvas/image-source tables (`manuk_js::reset_canvases`) and `malloc_trim`s,
then builds the new page. `MANUK_DROP_BEFORE_LOAD=0` keeps the old order (the A/B arm and the gate's mutant). Nothing keeps a document across a navigation on this path (history stores URLs only).

Things tried that did NOT move the scorecard peak, measured and dropped: `malloc_trim` after navigation only (N=5 112.0 [110.4-112.9] vs 112.8 [111.8-113.6] off, `grid-trim-after-nav-only.tsv` / `grid-trim-arm-off.tsv`):
the peak is reached while the old page is still held, so trimming after the load cannot lower it.

## 4. Result (harness grid, engine-proc-full, 3 runs each, same 8 traces)

| arm | N | MB per agent (peak PSS / N), mean [min-max] | p50 ms/call, mean [min-max] | chrome_ver |
|---|---|---|---|---|
| old order (`MANUK_DROP_BEFORE_LOAD=0`) | 1 | 133.9 [133.8-134.1] | 25.3 [23.6-27.7] | 145.0.7632.116 |
| drop-first (this change) | 1 | 108.8 [103.2-119.7] | 26.6 [25.0-28.8] | 145.0.7632.116 |
| old order | 5 | 113.6 [111.7-115.2] | 26.9 [25.5-29.5] | 145.0.7632.116 |
| drop-first | 5 | **83.2 [82.4-83.6]** | 29.7 [27.5-32.8] | 145.0.7632.116 |
| Lightpanda 1.0.6 (W7.A0, same machine) | 5 | 12.7 [12.6-12.7] | 4.3 | 145.0.7632.116 |

Bands are disjoint for MB per agent at both N. **The pre-registered bar (<=2x Lightpanda at N=5 = <=25.4 MB per agent) is NOT met: 83 MB is 6.5x.** p50 differs by +1.3 / +2.8 ms between arms but the arms ran at different host load (28-36 vs 37-40) and the bands overlap at N=1;
whether `malloc_trim` per navigation costs p50 is not settled here (W7.P2.c). Gate: `python3 -I bench/conc/w7_p2_check.py` (one process walks rfc>w3c>mdn>form, 3 reps per arm: steady PSS 111 MB old order vs 55 MB drop-first; `--mutate` runs old order as the candidate and FAILs).

## 5. W7.P2.a — cap decoded images at the viewport (921,600 px) instead of 1080p: NULL on the scorecard (one attempt, reverted)

chrome_ver = 145.0.7632.116. Lever: `set_decode_cap_px(921_600)` (1280x720) in manuk-mcp, old arm = `MANUK_IMG_MAX_PX=2073600`. Raw: `grid-cap921k.tsv`, `grid-cap1080p.tsv`.
The cap DID bite (`MANUK_IMG_LOG`, rfc>w3c>mdn): w3c's three photos 8.29+8.29+6.0 MB -> 3.68+3.68+3.68 MB decoded (22.6 -> 11.0 MB).
AGENT-SCORECARD engine-proc-full N=5, 3 runs each, harness peak PSS (5 agents): cap 921,600 = 417.4/416.0/416.2 MB = 83.2 [83.2-83.5] per agent; cap 1080p = 416.0/416.3/416.0 MB = 83.2 [83.2-83.3]. Bands overlap completely, so the cut is outside no band.
Reading: the N=5 peak is not set by decoded image bitmaps at these fixtures (the w3c bitmaps are live only while w3c is the current page and are freed by W7.P2's drop-first). Reverted (no fidelity risk for no measured gain). Bar (<=25.4 MB) still open; next: W7.P2.a.a finds which trace/phase sets the 416 MB peak.
