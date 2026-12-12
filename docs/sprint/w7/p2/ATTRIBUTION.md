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

## 6. W7.P2.b — the per-realm floor of a tiny page (/form), attributed by holder, and one cut

chrome_ver = 145.0.7632.116 on every row. Host quiet (load ~1.5). Tool: `bench/conc/w7_p2b_form.py` (N=5 agents, one navigate to the 15-node form fixture each, PSS of every agent process;
zygote arm adds the zygote parent's PSS; per agent = sum/N). Summaries per invocation: `grid-p2b.tsv`. Baseline before any change, 3 reps: **proc 14.17 [14.14-14.19] MB/agent, zygote 12.79 [12.78-12.80]**.
(The "~33 MB single-process" figure in the node row is one process alone; at N=5 the 54 MB binary's file-backed text is shared, which is most of the difference.)

**Zygote vs proc.** They DO differ outside their bands here (12.79 vs 14.17, -1.4 MB, 3 reps each, disjoint): what a zygote parent shares across forks is the binary mapping that is already file-shared between N exec'd processes, plus the
pre-scanned font table (`warm_system_fonts`). A plain zygote cannot hold a SpiderMonkey realm (thread-affine, helper threads; only the `--after-load` zygote can), so the realm, preludes and stencils are built per child in both arms; W7.A0's "no sharing"
reading came from a workload where those per-child costs dominated.

Per mapping (one agent after /form, N=5, proc arm; `smaps_by_mapping.py`): anonymous rw 5.8 MB, binary r-x 3.7 MB PSS (shared /N), binary r-- 2.2, js-gc-heap 1.8, [heap] 0.2, js exec memory 0.1; total 14.3. Fork child: anon 5.5, text 3.4, gc heap 1.9, total 12.4.

Live large allocations (>=2 KB; `livealloc.so`, non-stripped build, same page) by holder — idle process 0.1 MB, after /form:

```
    2064 KB    93 allocs  SpiderMonkey parser/bytecode (preludes)
    1752 KB     8 allocs  fonts: FontContext::new (fontdb scan)
    1088 KB    17 allocs  SpiderMonkey source strings cache
     492 KB    28 allocs  SpiderMonkey other (realm/atoms/shapes)
     247 KB    20 allocs  SpiderMonkey JIT/IC
      88 KB    12 allocs  other manuk
      78 KB     8 allocs  tokio
      55 KB     4 allocs  SpiderMonkey self-hosted
      12 KB     1 allocs  DOM
       7 KB     2 allocs  layout
       3 KB     1 allocs  swash/shaping
    5887 KB  total live allocations >=2 KB
```

So of the ~5.9 MB the tracker sees: SpiderMonkey prelude stencils (parse arenas + bytecode retained by the per-thread `STENCILS` cache, 14 preludes) 2.1 MB; **FontContext x3 (session, page, thread-local scratch) 1.75 MB — each a private clone of the system fontdb**;
SpiderMonkey source-string cache 1.1 MB; realm/atoms/shapes 0.5; JIT/IC 0.25; everything else <0.2 (swash feature stores are not live at this size).

**The cut (one attempt):** `FontContext` holds `Arc<fontdb::Database>`, filled from one process-wide lazily-scanned table (`WARM_FONTS.get_or_init`), copy-on-write (`Arc::make_mut`) on the two webfont-registering paths. Before: the 2nd and 3rd contexts in a non-zygote process
each re-scanned the font directories and kept their own copy.

| arm (N=5, /form) | before MB/agent | after MB/agent | chrome_ver |
|---|---|---|---|
| proc | 14.15 [14.09-14.19] (4 reps over 2 invocations) | **13.75 [13.69-13.77]** (4 reps over 2 invocations) | 145.0.7632.116 |
| zygote | 12.79 [12.77-12.81] (4 reps over 2 invocations) | **12.59 [12.57-12.60]** (4 reps over 2 invocations) | 145.0.7632.116 |

Bands disjoint on both arms: -0.40 MB (-2.8%) proc, -0.20 MB zygote. Smaller than the 1.75 MB the tracker implied (the scan's allocations were partly freed / not all resident). The bar (<=2x Lightpanda) is nowhere near: the largest remaining holder is the
prelude stencil cache (2.1 MB parse arenas + 1.1 MB source strings), filed as W7.P2.b.a. Gate: `python3 -I bench/conc/w7_p2b_check.py <baseline-binary>` (PASS: candidate band below baseline band; `--mutate` FAILs).

## 7. W7.P2.a.a — which trace sets the N=5 peak, and the cut (computed-style sharing)

chrome_ver = 145.0.7632.116 on every row. Timeline: `CONC_TIMELINE_OUT=f python3 -I bench/conc/harness.py cell --arm engine-proc-full --n 5` writes per-sample total PSS, per-process PSS and every agent's current trace (`docs/sprint/w7/p2a/timeline.tsv`).
**Peak holder, by trace:** all five agents sit in `heavy` (1,500-row table, 3,000 `onclick` buttons) at the peak sample (352.6 MB total, 71 MB each); w3c (<=258 MB) and mdn (<=321 MB with one agent in w3c) are below it; form/late/walk are ~77 MB total. Phases (`w7_p2aa_phases.py`, one process): idle 10.5 -> after `navigate /heavy` 66 MB; snapshot and click add 0.
**Holder, by smaps + livealloc** (`/heavy`, anon rw 37 MB, js-gc-heap 3 MB; live allocations >=48 B total 36.8 MB): `MinimalCascade::cascade_node` **12.6 MB in 9,006 allocs** (one private ~1.4 KB `Arc<ComputedStyle>` per node), layout boxes 9.4, DOM 5.9, tokio 3.6, SpiderMonkey 4.0.
**The cut (one attempt):** `intern_style` in `engine/css` shares the `Arc` of a byte-equal style among the last 12 styled nodes (every `<td>`/text run of a table row equals its neighbour's); writers already use `Arc::make_mut`. `MANUK_STYLE_DEDUP=0` = old behaviour.
Result: `/heavy` after navigate 66.0 -> 54.2 MB (2 reps x 2 invocations each, dedup off 65.8-66.4, on 53.5-54.4). AGENT-SCORECARD engine-proc-full N=5, 3 runs/arm, same binary, host load 9-11 (absolute MB differ from section 4: different build and host state; compare within this section only):
dedup on **46.1 [43.3-48.7]** MB/agent vs off **68.7 [64.4-70.9]** (`grid-dedup1.tsv`, `grid-dedup0.tsv`), bands disjoint. Gate `python3 -I bench/conc/w7_p2aa_check.py` PASS; `--mutate` (arm off as candidate) FAIL.
Bar (<=25.4 MB) still open. Next holders at /heavy: layout boxes (`LayoutBox` vec 3.2 + 3.2 MB per 1,500 rows), DOM node arena 3.1 MB.

## 8. W7.P2.a.a.a — layout boxes: the spare `Vec` capacity, trimmed. Real, but short of the row's band

chrome_ver = 145.0.7632.116 on every row. Holder at `/heavy` (livealloc, >=48 B, one process): layout boxes ~7.3 MB against the DOM arena's 3.2 MB, so the boxes were cut.
Much of it was unused capacity: a `Vec`'s first push reserves 4 slots and a `LayoutBox` is 544 B, so a cell holding one button kept three empty boxes (one-fragment lines the same, at 176 B).
**Cut (one attempt):** `layout_document` shrinks every child/fragment `Vec` of the finished tree; `MANUK_BOX_TRIM=0` = old behaviour.
Tracked live heap 27.4 -> 22.2 MB; one process after `navigate /heavy` 55.1-55.4 -> 51.7-52.1 MB PSS (the freed remnants are not all returned to the OS).
AGENT-SCORECARD engine-proc-full N=5, one binary, 3 runs x 2 invocations per arm, load 3-4 (`w7/p2aaa/grid-trim*.tsv`):
trim on **44.4 [44.3-44.6]** MB/agent vs off **48.6 [47.3-49.5]**, disjoint. **The row's gate is NOT met:** it names 46.1 [43.3-48.7] (section 7, another build, load 9-11) and 44.4 is inside it.
The off arm (= HEAD before this change) already reads above 46.1; why it moved is not investigated.
Gates: `engine/layout` unit test `a_finished_box_tree_holds_no_spare_capacity` (red with `MANUK_BOX_TRIM=0`), `bench/conc/w7_p2aaa_check.py` (same-binary PASS; `--mutate` FAIL; prints the row-band verdict).
Not tried (stop rule): trimming where each `Vec` is built, so the holes are reused during the same layout. Other holders: DOM arena 3.2 MB, MCP session snapshot map 1.3 MB.

**Escalated retry (same node, second lever, one attempt): give the load's freed scratch back right after `finish_loading`** (a `malloc_trim(0)` in `build_loaded`, `MANUK_TRIM_AFTER_LOAD=0` = off). NULL, reverted, not landed.
engine-proc-full N=5, one binary (HEAD ea0ebb0e5 + the change), 3 runs x 2 invocations per arm, interleaved, load1 2.6-3.7: on 44.16/44.54/44.20/44.78/43.92/44.26 (mean 44.3) vs off 44.60/44.26/44.42/44.46/44.38/44.52 (mean 44.4) MB/agent; bands overlap, so the N=5 peak is set while a page is loading, not by garbage left behind after it.
DOM arena checked and not cut: `/heavy` has ~9,000 nodes in one `Vec<Node>` (~200 B per node, capacity 16,384 = the 3.2 MB livealloc figure). The spare capacity is never written, so it is not resident; trimming it cannot reach the ~1.1 MB/agent still needed to leave 43.3-48.7.

## 9. W7.P2.a retry — the ceiling of any decoded-image lever on the N=5 peak is zero (node BLOCKED, no product change)

chrome_ver = 145.0.7632.116 on every row (`w7/p2a/img-ceiling.tsv`), one binary at HEAD 4b73a2453, load1 ~4. Instead of building a second lever (decode to the displayed box, or release far-from-viewport
rasters), its upper bound was measured first: `MANUK_IMG_MAX_PX=1` decodes every image to one pixel (w3c page, `MANUK_IMG_LOG`: 9 decodes, 29.1 MB -> ~0).
engine-proc-full N=5, 6 interleaved runs per arm, 40/40 traces pass in every run:

| arm | MB per agent, mean [min-max] |
|---|---|
| default (1080p cap) | 43.6 [41.0-44.9] |
| every image 1 px | 43.6 [42.8-44.5] |
| control `MANUK_STYLE_DEDUP=0` | 63.6 [60.4-67.8] |

The bands of the first two arms overlap completely; the control is disjoint, so the instrument does see a memory change. At the peak sample all five agents are in `heavy` (no images) in 5 of the 6 default
runs (`mdn` in one). No image policy can do better than the 1 px arm on this gate. The row's written band (83.2 [82.4-83.6]) is already left behind, but by sections 7 and 8 (style sharing, box trim), not by images, so it is not claimed here.
Not measured: image-heavy trace sets; that would be a different benchmark from the one the row registered. Check: `bench/conc/w7_p2a_check.py` (`--mutate` FAILs).

**Found on the way (W7.P2.a.b):** the existing 1080p cap changes layout. A 2400x1600 `<img>` with no CSS size reports `naturalWidth` 1763x1175 and lays out at that size under `--agent-profile=full`; with `MANUK_IMG_MAX_PX=0` it is 2400x1600.
