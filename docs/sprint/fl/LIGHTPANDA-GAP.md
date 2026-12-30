# FL.P1 — the Lightpanda gap plan (finish-line rows A2 and A3)

chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`) on every number below. Bars (FINISH-LINE.md, owner): **A2 <= 2x Lightpanda p50 = <= 8.2 ms per call with layout truth kept; A3 <= 2x Lightpanda at N=5 = <= 25.4 MB per agent.**
Lightpanda 1.0.6 reference numbers are the W7.A0 ones (4.1 [3.8-4.5] ms, 12.7 [12.6-12.7] MB/agent at N=5, `docs/sprint/w7/AGENT-SCORECARD.md`); the Lightpanda binary is not on this host today, so it was not re-run.
Every other figure was re-measured today at HEAD 648f81125 (release `manuk-mcp` built 2026-12-18 05:45, host load1 3.6-4.4, quiet): raw `docs/sprint/fl/p1/attrib-now.tsv` (`bench/conc/w7_p1ba_attrib.py 3 200`, sum check PASS x3) and `docs/sprint/fl/p1/grid-now.tsv` (`bench/conc/harness.py run --arms engine-proc-full --ns 1,5 --runs 3`).

## 0. Where the finish-line row stands today (the node row's "40 ms / 117 MB" is the W7.A0 baseline, now stale)

| row | W7.A0 (Nov 28) | today, 3 runs | bar | gap to bar |
|---|---|---|---|---|
| A2 p50 ms/call, 8-trace mix, N=1 | 40.2 [37.8-42.8] | 15.4 [15.3-15.5] (N=5: 16.2 [16.0-16.5]) | <= 8.2 | 1.9x over the bar, 3.8x Lightpanda |
| A2 tiny-page navigate, client wall | 38.4 (W7.P1 before) | 13.9 [13.87-13.89] | (sets the p50, see 1) | 1.7x over the bar |
| A3 MB/agent at N=5 | 117.4 [117.1-117.7] | 57.6 [50.2-66.7] (runs 66.7, 56.0, 50.2; quiet-host same-binary W7.P2.a.a.a runs read 44.4 [44.3-44.6]) | <= 25.4 | 2.0-2.3x over the bar |
| A3 MB at N=1 | 137.3 | 79.0 [69.3-92.4] | (info) | |

The N=5 peak is a sampled whole-cell peak: it is set by how many agents are inside the `heavy` trace (1,500-row table) in the same sample, which is why the band is wide today. The decomposition below therefore uses the per-holder
attributions already measured (W7.P2 sections 6-8), not this wide band.

## 1. Why the p50 is the tiny-navigate: the call mix

The 81-call trace mix is 33 `observe` (~2 ms), 27 `navigate`, 15 `act`, 3 `find`, 3 `type` (W7.P1 section 1). The 41st-smallest call is the p50, so it sits at the fast end of the navigate/act group: a tiny-page navigate (15 nodes, 90 bytes).
The bar therefore needs a **tiny-page navigate <= ~8 ms**, not a faster parser or layout. Cascade+layout of that page is 0.06-0.18 ms (W7.P1 section 1) and is not a lever.

## 2. Every remaining millisecond of a tiny-page navigate (3 runs x 200 navigates, p50 of each stage)

| stage | ms (3-run range) | share | keeps layout truth if cut? | source |
|---|---|---|---|---|
| `load_async`: **JS realm construction** (16 event-loop preludes instantiated+run 5.0, 329 KB window prelude run 2.9, native bindings `install_inner` 1.1) | ~9.0 of 10.19-10.47 | 65% | yes: no geometry/a11y path | attrib-now.tsv; split from W7.P1 section 4.1 (older run, same build lineage; today's `load_async` is 10.2-10.5 vs 11.6 then) |
| `load_async`: rest (page context, parse, cascade+layout of 15 nodes, settle bookkeeping) | ~1.4 | 10% | n/a (this is the layout) | derived: load_async - realm |
| `pre_load`: drop previous page + GC + `malloc_trim` | 1.11-1.20 | 8% | yes | attrib-now.tsv |
| `settled` (post-load settle) | 0.67-0.69 | 5% | yes | attrib-now.tsv |
| `fetch_join_total` (loopback fetch, overlaps realm prewarm) | 0.50-0.54 | 4% | yes | attrib-now.tsv |
| `finish_loading` | 0.28-0.29 | 2% | yes | attrib-now.tsv |
| `nav_fit` (tree + seed + lines + fit), `service_websockets`, `webmcp_poll` | 0.12 + 0.02 + 0.05 | 1.4% | yes | attrib-now.tsv |
| session gate/taint/format + engine glue + reply write | 0.17 + 0.11 + 0.15 | 3% | yes | attrib-now.tsv (derived rows) |
| MCP stdio round trip (bare no-op) | 0.04 | <1% | yes | W7.P1.b: 0.04 ms (Lightpanda 0.024) |
| **client wall** | **13.87-13.89** | | | sum of named 13.38, gap 0.39-0.41, bound 1.0: PASS |

Reading: 65% of the call is building a fresh full DOM realm in an interpreter, one `defineProperty` at a time (W7.P1 4.1: no section of the 8,100-line prelude is a cheap isolated cut, the largest is 0.28 ms).
Lightpanda does not pay this because it has no layout and a different JS embedding. We keep the DOM realm per document (isolation) and layout truth, so the realm cost must come off the critical path or be skipped,
not be shaved.

## 3. Every remaining MB of an agent at N=5 (per agent, `/heavy`-peak walk)

Measured holders (W7.P2 sections 6-9; livealloc >=48 B, `smaps` by mapping; one agent unless stated; a "-" projection means no lever, only context):

| holder | MB/agent today | where measured | lever | projected saving (MB) | layout truth kept? |
|---|---|---|---|---|---|
| tiny-page floor at N=5 (the part of an agent that exists for any page) | 13.75 [13.69-13.77] | W7.P2.b | see next 4 rows | | |
| - SpiderMonkey prelude stencil cache (parse arenas 2.1 + source strings 1.1) | 3.2 | W7.P2.b | drop arenas after compile / keep only bytecode (open: W7.P2.b.a.a.a, which found recompiling per realm costs ~2.5 ms) | 1.5-2.5 | yes |
| - binary text/rodata resident (r-x 3.7 + r-- 2.2, file-backed, PSS = shared / N) | 5.9 | W7.P2.b | order cold code out of the touched set (function ordering / PGO), drop GUI-only code from the `manuk-mcp` link | 1.5-3 (not measured; resident share unknown) | yes |
| - fonts (FontContext, now one shared fontdb) + realm/atoms/JIT + anonymous | ~4.6 | W7.P2.b | none cheap left (0.4 already cut) | 0 | |
| `/heavy`-specific, after style dedup (-12 MB) and box trim (-4 MB): LayoutBox vecs ~3.2 + 3.2 -> trimmed to ~7.3-4 | ~7 | W7.P2.a.a, W7.P2.a.a.a | shrink `LayoutBox` (544 B): move rare fields behind one `Option<Box<..>>` | 3-4 | yes (same boxes, same values) |
| - DOM arena 3.2 MB resident part + text | ~3-6 | W7.P2.a.a.a | not resident beyond what is written (checked); no cheap lever | 0 | |
| - tokio runtime (worker threads, stacks, queues) | 3.6 (livealloc, `/heavy`) | W7.P2.a.a | `current_thread` runtime / fewer workers for the engine backend, cap thread stacks | 2-3 (not measured: first step is to measure) | yes |
| - computed styles after dedup | ~1 | W7.P2.a.a | exhausted | 0 | |
| - SpiderMonkey GC heap (3,000 `onclick` handlers on `/heavy`) | ~3-4 | W7.P2.a.a | lazy handler compile (`wire_inline` already 0.09 ms) | 0-1 | yes |
| decoded images | 0 at the N=5 peak (ceiling measured 0: 43.6 vs 43.6 MB with every image at 1 px, W7.P2.a retry) | W7.P2 section 9 | none; a decoded-image lever cannot move this gate | 0 | |
| zygote / fork COW sharing | -0.2 .. -1.4 MB measured | W7.P2.b | already measured, small | 0.2-1.4 | yes |

## 4. Levers ranked by saving, with the projection sum against the bar

### A2 (ms): tiny-page navigate 13.9 ms -> <= 8.2 ms

| # | lever | projected saving (ms) | cost / risk | layout truth |
|---|---|---|---|---|
| 1 | **Build the next document's realm off the critical path** (a pre-built spare realm made while the agent is idle between calls, swapped in at navigate; W7.P1.a 4.4 identified this and could not file it) | 8.0-8.7 (the 9.0 realm cost minus the swap) | a spare realm resident per agent: +MB, **fights A3**. The realm itself is part of the 22 MB first-page step; its resident size is unmeasured, so the first node measures it. Needs `install_inner`/window prelude to take URL and DOM after the realm exists (`__wpv` already moved UA/URL out of the source) | yes |
| 2 | **No realm for a document that runs no script** (build lazily on the first script, inline handler, `eval`, WebMCP registration or timer) | 9.0 on script-less pages (not on the mixed trace unless they are common), plus the realm's MB while it does not exist | a page's `onclick` attributes need the realm at the first click; observable ordering must match (idlharness / event order) | yes |
| 3 | Cheaper `pre_load` (drop previous page + GC + trim): keep the drop-first order (it is the A3 win), take the GC and `malloc_trim` off the path or run them only above a heap threshold | 0.6-1.0 of 1.1-1.2 | W7.P2.c showed the trim is not a measurable p50 cost on the mix, so expect the low end | yes |
| 4 | Fold `settled` + `finish_loading` + `fetch_join_total` (0.67 + 0.28 + 0.5 = 1.45) for a page with no pending work | 0.3-0.6 | must keep the "late fetch+timer" trace green | yes |
| 5 | The rest of `load_async` (page context, parse, 15-node cascade/layout, ~1.4) | 0.2-0.5 | small | yes |

Sum of the projections for the A2 path with lever 1 landed: 13.9 - 8.0..8.7 - 0.6..1.0 - 0.3..0.6 - 0.2..0.5 = **2.9-4.8 ms for a tiny navigate**, below 8.2 with 3+ ms of margin. Without lever 1 the best case is
13.9 - 1.0 - 0.6 - 0.5 = 11.8 ms: **the bar is not reachable without taking the realm off the path** (lever 1 or lever 2 on script-less pages). Lever 1's real cost is memory, hence the coupling to A3 below.
This is a projection: the p50 of the mixed trace also contains act/type calls whose realm work (dispatch, re-cascade) is not in this table; the node that lands lever 1 re-measures the mix.

### A3 (MB at N=5): today ~44-50 (quiet) -> <= 25.4

| # | lever | projected saving (MB) | layout truth |
|---|---|---|---|
| 1 | shrink `LayoutBox` (the `/heavy` boxes) | 3-4 | yes |
| 2 | tokio runtime sized for one agent (measure, then cut) | 2-3 | yes |
| 3 | prelude stencil cache: bytecode only, no parse arenas / source strings | 1.5-2.5 | yes |
| 4 | binary resident text: cold-code ordering / drop unused crates from `manuk-mcp` | 1.5-3 | yes |
| 5 | zygote COW (already measured) | 0.2-1.4 | yes |

Sum of the projections: 8.2-13.9 MB off a 44.4 MB quiet-host peak = **30.5-36.2 MB, against a bar of 25.4. The shortfall is 5-11 MB, and it is stated, not hidden**: the listed levers cannot reach A3.
Lever 1 of A2 (a spare realm) makes it worse by its own resident size. What can reach the rest: (a) not materialising layout boxes for subtrees far outside the viewport until something observes them
(`/heavy` boxes + styles ~7 MB) — **this gives up eager layout truth and is NOT proposed**: it would only be acceptable if every observation (a11y tree, hit test, text-visibility filter) provably triggers the layout first,
which is a separate design node; (b) a smaller JS realm (J1, our own engine, wins MB/realm by design) which is why this plan feeds FL.J1 and FL.D1. A3 is therefore expected to land at ~30-36 MB with the cheap levers
and to need J1 for the last 5-11 MB.

## 5. Nodes opened (ordered by projected saving; see GRAPH.tsv rows FL.P1.1 ...)

A2: FL.P1.1 (spare realm off path, -8 ms) > FL.P1.2 (script-less lazy realm, -9 ms on those pages, -MB) > FL.P1.3 (pre_load, -0.6..1.0) > FL.P1.4 (settle/finish fold, -0.3..0.6).
A3: FL.P1.5 (LayoutBox, -3..4 MB) > FL.P1.6 (tokio sizing, -2..3 MB) > FL.P1.7 (binary resident text, -1.5..3 MB). The stencil-cache cut is the existing open row W7.P2.b.a.a.a (not duplicated).
Each node names the finish-line row it moves and carries its own before/after band and a mutation arm; none may weaken a threshold in SUCCESS.md.

## 5. FL.P1.1 result: spare-realm MB measured; the spare itself is blocked on shared per-thread state

Measured (scratch test, not committed; `Page::load_async` of the tiny form page plus one inline `<script>`, N pages kept live in one process, `--features spidermonkey` release, `/proc/self/smaps_rollup` Pss; raw `docs/sprint/fl/p1/spare-realm-mb.tsv`, 3 runs): marginal resident cost of one more live script-bearing document (realm + tiny page) = (51.1-28.3)/11 = **2.07 / 2.07 / 2.03 MB**. A script-less page of the same markup builds no realm and adds 0.01 MB per page (7.94 -> 8.02 over 12), so the 2.0 MB is the realm. That is under the 3 MB/agent line in the node note, so a resident spare would not by itself break A3's budget, but it is 2 MB of a 25.4 MB bar.

Why the spare is not landed here: building a realm is not self-contained, it writes state that the live page is using. Observed in `PageContext::load`/`install_inner`/`event_loop::install`: `DOC_URL`, `set_current_dom`, `CLICK_LISTENER_NODES` and `SCROLL` thread-locals, `esm_registry_clear`, `forget_held_windows`, `job_queue::reset_global_cache`, `determinism::reset`, the view maps, and the `__loc = __parseUrl(__wpv.url)` parse inside the 330 KB prelude. Building the next realm between calls would clobber the current page's timers, location and click targets (agent `act` calls after idle). It needs those split per-realm or saved/restored around the build, and the URL/DOM bound after the realm exists. Opened as FL.P1.1.a (the split, with a live-page-survives gate) and FL.P1.1.b (the spare).

## 6. FL.P1.2 result: lever 2 lands for latency on script-less pages; memory not moved (WebMCP poll builds the realm)

Measured (`bench/conc/fl_p1_2_ab.py 3 200`, raw `docs/sprint/fl/p1-2/ab.tsv`, release `manuk-mcp` with the change, lazy vs
`MANUK_LAZY_REALM=0` interleaved, chrome_ver=145.0.7632.116): **script-less tiny-page navigate p50 1.20 [1.17-1.22] ms lazy vs
18.71 [18.29-18.80] ms eager** (gap 17.1 ms, bands disjoint). Mutant (`--mutate=eager`, raw `ab-mutant-eager.tsv`): gap -1.5 ms,
FAIL. **PSS at N=5 on the same page: 16.23 [16.07-16.30] vs 16.38 [16.33-16.39] MB, not outside the 13.75 band** (which is itself
below today's eager figure on this page). Cause: the post-call `webmcp_list` poll evaluates the bridge when the form signature is
new (every agent's first navigate), which builds the realm lazily anyway. This moves row A2 on script-less pages only, and
only on navigates whose form signature the session has seen; it does not move A3. The fix is a native listing of a script-less
page's synthesized form tools (FL.P1.2.a).

## 7. FL.P1.2.b result: the 81-call trace mix does not move with the lazy realm

Measured (`bench/conc/fl_p1_2_b_mix_ab.py 3`, raw `docs/sprint/fl/p1-2b/mix-ab.tsv`, per-cell rows `cell-*.tsv`, per-call wall ms `calls/*.tsv`; release `manuk-mcp` built from HEAD 1884f1f1e, i.e. with FL.P1.2 and FL.P1.2.a; chrome_ver=145.0.7632.116; `engine-proc-full`, N=1, the 8 frozen traces = 27 calls per cell; 3 cells per arm, arm order alternating per rep; host load 3.7-5, PSI memory avg10 0.0-0.1). Lazy = default, eager = `MANUK_LAZY_REALM=0`.

| arm | mix p50 per run (27 calls) | mix p50 pooled (81 calls) | observe (11/run) | navigate (9/run) | act (5/run) | find (1/run) | type (1/run) |
|---|---|---|---|---|---|---|---|
| lazy | 12.90, 12.20, 11.50 → **12.20 [11.50-12.90]** | **12.20** | 1.40 | 62.8 [62.3-63.3] | 18.2 [17.2-19.5] | 25.8 [25.1-28.2] | 8.9 [8.8-9.2] |
| eager | 11.80, 12.20, 12.10 → **12.10 [11.80-12.20]** | **12.10** | 1.40 | 63.1 [62.2-63.3] | 18.5 [18.3-19.1] | 27.2 [26.6-28.7] | 9.0 [8.8-9.1] |

Verdict: **the mix p50 does not move.** The bands overlap (lazy min 11.50 < eager max 12.20), the pooled difference is -0.10 ms, and the A2 bar is ≤ 8.2 ms, so the mix is still 1.5x over it. The first pass of the same driver (before the op-name mapping, same cells) read lazy 14.80 [12.20-16.40] vs eager 15.50 [14.10-19.50] ms: a 0.7 ms gap, also inside both bands. Host noise between passes is 2-4 ms, so only the ~12 ms level is stable, not the difference.

Why, measured: the p50 is the 14th of 27 calls in every cell, and it is always the same call, a `click` in the `walk` trace (12.9, 12.2, 11.5 lazy; 11.8, 12.2, 12.1 eager). Its page carries an inline `<script>` (`bench/conc/fixtures.py` `_page` always emits one), so the realm is built on the navigate in both arms; the lazy realm can only save on script-less pages. The tiny script-less navigate win of FL.P1.2 (18.7 -> 1.2 ms) therefore does not reach the mix. Row A2 for the mix needs a lever on script-bearing pages (per-call act/click cost), not the lazy realm.

Comparison caveat: the W7.P1 mix p50 of 15.4 [15.3-15.5] ms was taken on a different day and host load; these rows are comparable only with each other.

## 7.1. FL.P1.2.b.a: where the walk click's wall goes (it is the dispatch)

Measured (`bench/conc/fl_p1_2_b_a_attrib.py 3 15`, rows `docs/sprint/fl/p1-2b/a-attrib.tsv`; release `manuk-mcp` with new fractional `MANUK_ACT_TRACE` stages and `act_pre_receipts`/`act_inner`/`act_post_receipts` phase lines; chrome_ver=145.0.7632.116; 3 fresh processes, 15 timed walks each after 3 untimed, pages from `bench/conc/fixtures.py`, each with an inline `<script>`). Per-run p50 over the 15 calls, ms, run 1/2/3:

| stage | click1 (/p/1 → /p/2) | click2 (/p/2 → /p/3) |
|---|---|---|
| **dispatch** (verify_landing + the click, which navigates) | **8.12 / 7.81 / 7.77** | **8.75 / 7.76 / 8.12** |
| settle | 0.64 / 0.66 / 0.63 | 0.69 / 0.64 / 0.64 |
| ask_overhead (tool dispatch outside act) | 0.38 / 0.18 / 0.14 | 1.22 / 0.66 / 0.67 |
| effect-diff, webmcp_poll, tree+resolve, snapshot, tail, receipts | each ≤ 0.08 | each ≤ 0.08 |
| **client wall p50** | 9.70 / 9.46 / 9.51 | 11.44 / 10.01 / 9.88 |

The named stages plus the 0.10 ms bare round-trip floor reproduce the wall within 1 ms in every run (residual 0.25-0.67 ms at p50); `scripts/fl_p1_2_b_a_gate.py` recomputes the sum and goes red if a stage (e.g. `--mutate=dispatch`) is dropped. Verdict: about 80-85% of the ~9.5-11 ms click is the `dispatch` stage, i.e. the navigation the click triggers; everything the agent layer adds around it (tree, snapshot, diff, receipts, webmcp poll, settle) totals under 2 ms. A lever for the A2 mix p50 has to be inside the click-triggered load, not in the MCP layer. Caveat: here the walk is run in isolation (the same pages, but not interleaved with the other seven traces), so the ~9.5 ms level is lower than the mix's 12 ms; the split, not the level, is the finding.

## 7.2. FL.P1.2.b.a.a: inside the walk click's dispatch (7.8-8.0 ms)

Measured (`bench/conc/fl_p1_2_b_a_attrib.py 3 15`, rows `docs/sprint/fl/p1-2b/a2-dispatch.tsv`; chrome_ver=145.0.7632.116; same fixtures as 7.1). `dispatch` is split into directly-timed sub-stages (phase lines held while the dispatch runs and written after its clock is read, so they do not inflate it). p50 over 15 calls, ms, runs 1-3 within 0.1 ms of each other; run 1 click1 shown:

| sub-stage | ms | share of dispatch |
|---|---|---|
| `act_click_event` (`dispatch_click`: the click event and its handlers; the page's inline script runs here) | 3.78-3.87 | ~49% |
| `load_async` (the navigation's build of the next page) | 2.33-2.36 | ~30% |
| `act_click_settle` (settle after the event, before the navigation) | 0.59 | ~7% |
| `fetch_join_total` | 0.48 | ~6% |
| `finish_loading` | 0.21 | ~3% |
| `act_verify_landing`, `act_pre_click`, `pre_load`, `service_websockets` | <= 0.03 each | <1% |
| **dispatch** | **7.76-7.96** | sub-stages sum within 0.31 ms (bound 0.5) |

Verdict: the largest single piece of the click is not the load at all: `dispatch_click` takes ~3.8 ms, more than `load_async`. `scripts/fl_p1_2_b_a_a_gate.py` recomputes the per-run per-call sum from the rows and goes red when a sub-stage is dropped (`--mutate=act_click_event`).

## 7.3. FL.P1.2.b.a.a.a: inside the walk click's `act_click_event` (3.5 ms)

Measured (`bench/conc/fl_p1_2_b_a_a_a_attrib.py 3 15`, rows `docs/sprint/fl/p1-2b/a3-click.tsv`; chrome_ver=145.0.7632.116; same fixtures as 7.1/7.2). `Page::dispatch_click_detail` now times its five phases directly (`click_*` lines, queued and written after the `act_click_event` clock is read). p50 over 15 calls, ms, run 1 click1 (runs 2-3 within 0.03 ms):

| sub-stage | ms | share |
|---|---|---|
| `click_hover_events` (`fire_hover_events`: mouseover/enter/move event dispatch into JS) | 2.56 | ~73% |
| `click_pointer_pair` (pointerdown/mousedown/pointerup/mouseup: rect map + reflow scope + 4 JS dispatches) | 0.62 | ~18% |
| `click_activation_event` (activation steps + the `click` event and its handler) | 0.27 | ~8% |
| `click_hover_restyle` (`:hover` recascade/relayout) | 0.04 | ~1% |
| `click_focus` | 0.00 | 0% |
| **act_click_event** | **3.47-3.50** | sub-stages sum within 0.01 ms (bound 0.3) |

Verdict: the page's own click handler is not the cost (0.27 ms). The largest piece is the hover events the pointer fires before it presses (2.56 ms, more than the whole `load_async`); the handler script plus layout/style recompute together are under 1 ms. `scripts/fl_p1_2_b_a_a_a_gate.py` recomputes the sum and goes red when a sub-stage is dropped.

## 7.4. FL.P1.9: the form `type` call (type "Ada" into one field), stage by stage (chrome_ver=145.0.7632.116)

`bench/conc/fl_p1_9_type_attrib.py 3 15`, one row per call in `docs/sprint/fl/p1-9/type-attrib.tsv`, gate `scripts/fl_p1_9_gate.py`
(per-call: named stages + 0.10 floor = wall within 0.5 ms, median per arm and run; observed <= 0.23 ms). Two arms interleaved on one
binary: `on` (as shipped) and `off` (`MANUK_NO_KEYDOWN_QUIET=1`). Median of 3 run p50s [min-max], ms. The committed run was taken at
load1 ~49, so absolute times are inflated in both arms.

| stage | off | on |
|---|---|---|
| keydown + keyup, 3 characters (`type_keys`) | 2.77 [2.66-2.89] | 0.93 [0.92-0.94] |
| `input` event dispatch | 1.83 | 1.85 |
| focus (set_focus: recascade, relayout, focus/focusin/selectionchange) | 1.69 | 1.75 |
| `beforeinput` dispatch | 1.37 | 1.50 |
| selectionchange + change after the entry | 0.48 | 0.49 |
| relayout after input + final | 0.28 | 0.29 |
| **engine dispatch total (`type_dispatch`)** | 8.80 [8.29-9.34] | 6.93 [6.83-7.40] |
| outside `Session::call` (`ask_overhead`, load-sensitive: 0.6 at load1 9) | 4.46 | 4.90 |
| post-call `webmcp_list` poll | 2.19 | 2.30 |
| act settle | 1.10 | 1.14 |
| snapshot, resolve, reach, gate, diff | 0.54 | 0.55 |
| **client wall p50** | 19.93 [17.54-22.95] | 17.52 [15.83-18.77] |

Same binary and script at load1 9 (not committed, p50-per-stage form): wall 9.72 [9.62-10.98] off, 8.99 [8.10-9.80] on; `type_keys`
2.00 [1.96-2.07] off, 0.72 [0.69-0.72] on; `type_dispatch` 6.15 off, 4.83 on. Wall bands overlap in both runs, so the cut is
established on the stage and on `type_dispatch`, not on the wall.

Cause of the top stage: the engine's own capture `keydown` listener on `document` (Escape close requests) counted as an observer, so
the FL.P1.8 quiet path never applied to any keydown and each character compiled and ran a full dispatch. It now counts only for Escape.

Left, not cut here: `input`, `beforeinput` and focus dispatches are still unconditional (about 5 ms together at load 49, 3.5 at load 9);
`ask_overhead` (the hub wrapper) and the `webmcp_list` poll are outside the engine.

## 7.5. FL.P1.9.a: input-path events nobody listens for are not dispatched (chrome_ver=145.0.7632.116)

`input`, `beforeinput`, `focus`, `focusin`, `blur`, `focusout`, `selectionchange` and `change` now ask `__quietEvent` first, as hover and
key events already did (7.4). An unheard `input` still inserts the typed text (`__insertTyped`); it stays loud if a `select` listener is on
the path. `FL_P19_OFF=MANUK_NO_QUIET_INPUT bench/conc/fl_p1_9_type_attrib.py 3 15`, rows in `docs/sprint/fl/p1-9/quiet-input.tsv`, gate
`scripts/fl_p1_9_a_gate.py`. Two arms interleaved on one binary, load1 ~52. Median of 3 run p50s [min-max], ms.

| stage | off | on |
|---|---|---|
| focus (`set_focus`) | 1.74 [1.64-1.78] | 0.80 [0.77-0.83] |
| `beforeinput` dispatch | 1.33 [1.31-1.40] | 0.11 [0.10-0.11] |
| `input` event | 1.82 [1.75-1.86] | 0.32 [0.30-0.33] |
| selectionchange + change after the entry | 0.49 [0.48-0.50] | 0.06 [0.06-0.06] |
| **engine dispatch total (`type_dispatch`)** | 6.89 [6.88-6.94] | 2.43 [2.31-2.49] |
| client wall p50 | 18.19 [17.31-19.62] | 15.74 [14.23-19.09] |

The three gated stages together: 4.98 [4.79-5.06] to 1.23 [1.18-1.27] ms. The wall bands overlap, so no wall claim is made.

## 7.6. FL.P1.10: the two act settles are folded on an idle page (chrome_ver=145.0.7632.116)

Walk-click settle sum (`act_click_settle` + `settle`), one binary, fold off/on interleaved, 3 runs x 2 clicks:
off 1.84-1.95 ms, on 0.17-0.18 ms. Details, grid and mutant rows: `docs/sprint/fl/p1-10/README.md`.

## 7.7. FL.P1.9.b: the `type` call's time outside the session's stages (chrome_ver=145.0.7632.116)

`bench/conc/fl_p1_9_b_attrib.py 3 15`, one row per call in `docs/sprint/fl/p1-9/ask-attrib.tsv` (load1 9.4), gate
`scripts/fl_p1_9_b_gate.py` (every call closes within 0.5 ms; observed <= 0.02 ms). The sub-stages are contiguous stamps along one
job's path (`mcp/src/server.rs`), the parents are timed by their own outer clock. Median of 3 run p50s, ms.

Top stage: **ask_queue_busy** at **2.45 ms**: the `type` job sits in the queue while the session thread is doing idle work.

| `ask_overhead` (3.02) | ms | `webmcp_poll` (1.07) | ms |
|---|---|---|---|
| `ask_queue_busy` (job sent while the session thread is busy) | 2.45 | `poll_list_read` (building the tool list) | 0.89 |
| `ask_phase_flush` (writing held timing lines) | 0.48 | `poll_settle` | 0.07 |
| `ask_call_rest` (rest of `Session::call`) | 0.05 | `poll_call_rest` | 0.05 |
| `ask_reply_wake` | 0.03 | `poll_reply_wake` | 0.02 |
| `ask_hub_post`, `ask_hub_pre`, `ask_queue_wake` | <= 0.01 each | `poll_queue_wake`, hub pre/post, queue busy | <= 0.01 each |

**Cause of the top stage.** Three rounds, interleaved (load1 11-24; `ask-attrib-base2/-nospare/-think200.tsv`):

| arm | `ask_overhead` | `ask_queue_busy` |
|---|---|---|
| default (30 ms between calls) | 5.66 [4.93-6.25] | 4.52 [4.23-5.42] |
| `MANUK_SPARE_REALM=0` | 0.81 [0.77-0.81] | 0.00 |
| 200 ms between calls (`FL_P19B_THINK_MS=200`) | 0.84 [0.82-0.85] | 0.00 |

After 20 ms of quiet the session thread builds the next document's JS realm (FL.P1.1.b). The script's next call arrives 30 ms
after the last reply, in the middle of that build, and waits for it. A client that pauses longer than the build does not pay
this; one that pauses 20-35 ms does, and more under load. This is the bimodality FL.P1.9 saw in `ask_overhead`. It says nothing
about turning the spare realm off: that moves the build into the next `navigate`, which was not measured here.

**What is not product cost.** `ask_phase_flush` only exists with `MANUK_PHASE_TIMING` set. FL.P1.9's `ask_overhead` included it,
and its `webmcp_poll` also included the `call_ask` line's own write, now moved after the clocks.

**Load.** A first run at load1 41-45 (not committed; poll not yet split) had `ask_queue_busy` at 0.09 p50, 0.38 mean, so the
collision's size depends on how long the build takes relative to the 30 ms pause, not on load alone.
