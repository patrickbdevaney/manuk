# W7.P1 — where the engine's per-call time goes, and the first cut

chrome_ver = 145.0.7632.116 on every row (`MANUK_CHROME_PIN`). Host: shared dev box, load 29–81 during the runs — numbers are comparable within this file only.
Instruments: `bench/conc/w7_p1_attrib.py` (stage lines per call: `MANUK_PHASE_TIMING`, `MANUK_ACT_TRACE`), the harness's `CONC_CALLS_OUT` per-call TSV, and
`MANUK_LAYOUT_PROFILE=1` (the existing `load phase done` ledger). Raw: `calls.tsv` / `grid.tsv` (before), `calls-after.tsv` / `grid-after.tsv` (after), `attrib-raw.tsv`.

## 1. What the p50 is made of (engine-proc-full, N=1, the 8 W7.A0 traces, 81 calls × 3 runs)

The p50 per call is the median of a mixed bag: 33 `observe` (≈2 ms), 27 `navigate`, 15 `act`, 3 `find`, 3 `type`. The median call is a small-page navigate or a click,
so the p50 is set by the **fixed cost of a navigation on a tiny page**, not by parse/layout of big pages.

| call (median, ms) | form/late/walk nav (tiny page) | heavy nav (1500 rows) | rfc / w3c nav | mdn nav | observe (small) | observe (heavy) |
|---|---|---|---|---|---|---|
| before | 38.4 | 706 | 435 / 457 | 1551 | 2.0 | 107 |

Stage split of one tiny-page navigate (about 35–45 ms wall; `late`/`walk` rows of `attrib-raw.tsv`):

| stage | ms | share |
|---|---|---|
| fetch (loopback) | 1–6 | ~5–10% |
| JS realm prewarm (overlaps fetch) | 0.5 warm (29.7 cold, first nav only) | ~1% |
| html parse | 0 | 0 |
| **cascade + layout + blocking scripts (`from_dom`)** | **26–28** | **~70%** |
| — of which cascade+layout of 15 nodes (`LAYOUT PHASES`) | 0.06–0.18 | <1% |
| — of which realm setup: `install` (bindings + preludes) | ~15 | |
| — — of which the 329 KB window prelude, compiled from source on every page | 11–15 | |
| — — of which listener/CSSOM/cs-proto preludes (24+28+9 KB) | ~1.4 | |
| — of which `event_loop::install` (14 stenciled preludes, instantiate + run) | 7–9 | |
| — of which the page's own blocking scripts | 0.7–0.9 | |
| settle line | 1.1 | ~3% |
| tree + seed + snapshot, serialisation | 0.1 | <1% |
| IPC (MCP stdio round trip, client side minus server phases) | 4–8 | ~12% |

Reading: for the typical call the engine is not slow at fetch, parse, cascade, layout, a11y build or serialisation — they are each ≤ 1 ms there. The time is **per-navigation JS realm
construction**, and the single largest item is re-compiling the 329 KB `WINDOW_PRELUDE` string on every page (the other 14 preludes were already compiled once per runtime, PERF.1.4.a).

On the big pages the split is different (this is the p95, not the p50): heavy (1500 rows) nav 706 ms = load_async 294–358 + finish_loading 170–179 (layout/images) + tree_seed_snapshot 51–69 + 133–140
unattributed (the 1500-row a11y/serialisation + IPC); a click on it is 507–589 ms with `dispatch` 320–367 ms (re-cascade + relayout of the table). mdn: nav 1.5 s of which load_async 1.3 s. Those are the
cascade/layout rows `CPU.4.c` already owns; they do not move the p50.

## 2. The cut (landed): the window prelude compiles once per runtime

`WINDOW_PRELUDE` embedded the UA, platform, UA-CH values and the document URL by text substitution, so its source differed per page and could not be cached. It now reads them from
`globalThis.__wpv` (set by a one-line script, read and deleted by the prelude), so the source is constant and goes through the same per-runtime stencil cache as the other 14 preludes
(`event_loop::eval_stenciled`). `MANUK_NO_STENCIL=1` still compiles it from source (the A/B arm). Layout truth is untouched: no geometry or a11y path changed.

Gate (`bench/conc/w7_p1_prelude_check.py`): two consecutive navigations in one process, navigator platform / UA-CH platform / `location.pathname` / no leaked `__wpv`, stencil ON must equal stencil OFF.
It prints PASS on the build, and FAIL under `--mutate` (a deliberately stale second URL), so it can go red.

| engine-proc-full N=1, 3 runs | p50 ms/call | p95 ms/call | peak PSS MB |
|---|---|---|---|
| before (same session, `grid.tsv`) | 40.9, 38.4, 41.5 | 772.9, 706.1, 654.0 | 137.5, 137.6, 138.9 |
| after (`grid-after.tsv`) | 22.1, 27.7, 26.6 | 534.7, 601.9, 681.9 | 135.6, 133.6, 133.2 |
| W7.A0 baseline for reference | 40.2 [37.8–42.8] | 657 [559–723] | 137.3 |

p50 per call: 40.2 → 25.5 (mean of the three after-runs; band 22.1–27.7, disjoint from the before band 38.4–41.5). Small-page navigate median 38.4 → 24.5 ms (`calls*.tsv`).

## 3. Verdict against the bar

Bar: `<=2x Lightpanda on the same traces` = ≤ 8.2 ms p50 (Lightpanda 4.1 [3.8–4.5]). **Not met**: engine 25.5 vs 8.2. The gap is cut from ~10x to ~6x. What remains of a tiny-page
navigate (~24 ms): `event_loop::install` 7–9 ms, the binding/prelude remainder in `install` ~4 ms, IPC 4–8 ms, fetch 1–6 ms. Follow-ups are in GRAPH.tsv (W7.P1.a, W7.P1.b).
Lightpanda has no layout, no a11y-from-layout and no real JS realm per page; whatever fixed cost remains after the follow-ups is the price of keeping layout truth and a full DOM realm, and will be
stated as such rather than cut.
