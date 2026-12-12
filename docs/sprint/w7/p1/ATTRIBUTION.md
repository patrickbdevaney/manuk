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

## 4. W7.P1.a: the realm left over, line by line, and the one lever tried

chrome_ver = 145.0.7632.116. Host: same dev box, **quiet** (load 0.9–1.3), so these numbers are not comparable with sections 1–3 (load 29–81); the
A/B arms below were taken interleaved in one session. Instruments: `bench/conc/w7_p1a_realm_probe.py` (new `realm.*` and `el:<file>` phase lines,
`MANUK_PHASE_TIMING`), raw in `realm-p1a.tsv`; scorecard rows in `grid-p1a.tsv`.

### 4.1 Tiny-page navigate, engine side (median of 196 navigations, default build)

| stage | ms |
|---|---|
| `b_navigate_total` | 12.6 |
| — `load_async` | 11.6 |
| — — `realm.event_loop_install` (16 preludes, instantiated from cached stencils + run) | 5.0 |
| — — — `event_loop_prelude.js` (8,100-line prelude, run) | 2.54 |
| — — — `reflect.js` | 0.95 |
| — — — `collections.js` | 0.23 |
| — — — `reflect_table.js` (22 KB JSON literal, compiled from source each time) | 0.16 |
| — — — mutation 0.12, iframe 0.11, clock_skew 0.11, wire_inline 0.09, range 0.08, **mse 0.07**, attrs 0.06, **xpath 0.04**, **animatable 0.03**, traversal 0.02, document_url 0.02, inline_handlers 0.01, doc_proto 0.01 | 0.77 |
| — — `realm.window_prelude` (329 KB window prelude, from stencil, run) | 2.9 |
| — — `realm.install_inner` (native bindings + global) | 1.1 |
| — — rest of `load_async` (page context, parse, cascade/layout of 15 nodes, settle bookkeeping) | ~2.6 |
| `settled` / `fetch_join_total` / `finish_loading` / `tree_seed_snapshot` | 0.7 / 0.6 / 0.4 / 0.05 |

Realm construction is 9.0 ms of the 12.6 ms. That alone is above the bar (≤ 8.2 ms per *call*, Lightpanda 4.1).

Inside `event_loop_prelude.js` (diagnostic build, not committed: a native high-resolution mark before each of its ~90 top-level sections,
30 navigations): 3.3 ms in total, spread out. The largest section is 0.28 ms (the known-HTML-tag tables), and the next are 0.27, 0.19, 0.16 and 0.15 ms
(inert-interface sweep, `defineProperty` loops over name lists, `DOMException` code tables). No section is a cheap, isolated cut. This is a full
DOM realm being built in an interpreter, one `defineProperty` at a time.

### 4.2 Levers

* **Lazily install xpath / mse / iframe / animatable** (the node's suggestion): **not taken.** The four cost 0.25 ms together (table above). A
  lazy accessor would also change what a page can observe: `Object.getOwnPropertyDescriptor(window, 'MediaSource')` becomes an accessor instead
  of a writable data property, which idlharness checks.
* **Eager delazification of the cached stencils** (`ParseEverythingEagerly`, so a new realm runs full bytecode instead of re-parsing every
  prelude function it calls): **landed opt-in, default off** (`MANUK_STENCIL_EAGER=1`); on by default since 4.5.

| engine-proc-full N=1, interleaved, load ~1 | p50 ms/call | p95 ms/call | peak PSS MB |
|---|---|---|---|
| lazy stencils (default) | 16.2, 16.2, 16.4 | 436.8, 408.3, 410.0 | 104.4, 104.2, 104.5 |
| eager stencils | 14.6, 14.9, 14.7 | 407.7, 407.5, 424.2 | 109.9, 110.0, 109.9 |

  The p50 bands are disjoint (−1.6 ms, −10%). The cost is memory, and it grows with each navigation: the PSS after 200 tiny navigations is 447 MB
  with lazy stencils and 521 MB with eager ones (+0.36 MB per navigation). That is because **old realms are never freed** (4.3). As long as they
  are retained, eager bytecode multiplies the leak, so the default stays lazy. Re-run this A/B once 4.3 is fixed.

  Gates: `w7_p1_prelude_check.py` PASS on both arms and FAIL under `--mutate`. The `r31-determinism-gate.sh` a11y digest is `c44d7b0fd590b951`
  for both arms and for the Dec-01 binary.

### 4.3 Found: every navigation retains ~2.08 MB, with no plateau

PSS of one manuk-mcp engine process navigating a 90-byte page: 9.7 MB → 239 MB (100 navs) → 447 MB (200) → 655 MB (300) → 862 MB (400) →
1,071 MB (500) → 1,278 MB (600). The growth is linear and is the same when the URL repeats (655 MB after 300 navs to one URL). A long agent session leaks about 2 MB per page.
Follow-up: W7.P1.a.a.

### 4.4 What is left, and why the bar is not met by this node

The engine-side tiny navigate is 12.6 ms. 9.0 ms of it is building a fresh full DOM realm (5.0 event-loop preludes + 2.9 window prelude + 1.1 bindings).
The rest is page bookkeeping, about 2.6 ms, plus ~1.7 ms of settle/fetch/finish. On top come IPC and serialisation per call. To reach ≤ 8.2 ms per call, the
realm has to come off the critical path: build the next document's realm during the agent's idle time between calls, before the DOM exists. Today
that is blocked by `install_inner` / the window prelude taking the DOM and URL at install time. Not filed, per the stop rule: the one follow-up goes
to the leak in 4.3, which costs more.

### 4.5 W7.P1.a.a.a: eager stencils are now the default

chrome_ver = 145.0.7632.116, quiet host (load 1.3–1.8), arms interleaved, engine-proc-full N=1 x3, run after the 4.3 leak was fixed (W7.P1.a.a).
`MANUK_STENCIL_EAGER=0` is the lazy arm. Raw: `eager-ab-preflip.tsv`, `eager-ab-flipped.tsv`, `eager-ab-mutant.tsv`.

| | p50 ms/call | navigate ms (median of 195) | peak PSS MB |
|---|---|---|---|
| before the flip: default (lazy) | 18.7, 19.4, 20.0 | — | 64.1–64.6 |
| before the flip: `=1` | 17.9, 19.2, 19.8 | — | 65.2 |
| flipped: default (eager) | 17.6, 17.7, 18.7 | 14.06, 14.11, 14.24 | 64.7–64.9 |
| flipped: `=0` (lazy) | 18.6, 19.1, 20.8 | 17.59, 17.84, 17.87 | 63.8–64.1 |

The per-call bands overlap at the edges (18.7 vs 18.6), so the claim there is only "no worse"; the earlier −1.6 ms was not reproduced before the flip
(−0.2 ms at the median). The engine-side navigate is disjoint, −3.7 ms (−21%). `w7_p1a_leak_gate.py` PASS (35.5 → 43.3 MB, ratio 1.22),
`w7_p1_prelude_check.py` PASS (FAIL under `--mutate`), deterministic a11y digest equal for `=0` and `=1`. With the default flipped back to lazy the
A/B gate is FAIL (navigate 17.55–17.60 vs 17.51–17.58 ms).

## 5. W7.P1.b: the fixed per-call cost outside the engine (no-op calls)

chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`) on every row. Host: shared dev box, load1 1.16 during the run, no cage (a 200-call no-op session holds no page memory).
Harness: `bench/conc/w7_p1b_noop.py`; raw rows in `noop-raw.tsv`. Each cell is one live stdio MCP session: 20 untimed warm-up calls, then 200 timed calls, client-side wall time.
Interleaved per run: manuk-mcp (`--backend engine --agent-profile=full`) and Lightpanda (`lightpanda mcp`), 3 runs. Two no-ops:

* `ping`: the JSON-RPC `ping` request. It is answered by the MCP layer alone: no tool, no backend, no page. This is the pure stdio + JSON + dispatch floor.
* `unknown`: `tools/call` on a tool name that does not exist. It still goes through each server's tool dispatch (manuk: the backend channel, which replies with `unknown tool` without loading a page).

| server | no-op | run 1 p50 / p95 ms | run 2 p50 / p95 ms | run 3 p50 / p95 ms | success |
|---|---|---|---|---|---|
| manuk-mcp (engine) | ping | 0.039 / 0.049 | 0.040 / 0.048 | 0.040 / 0.046 | 600 / 600 |
| manuk-mcp (engine) | unknown tool | 0.096 / 0.119 | 0.080 / 0.094 | 0.082 / 0.097 | 600 / 600 |
| Lightpanda mcp | ping | 0.024 / 0.028 | 0.023 / 0.029 | 0.025 / 0.029 | 600 / 600 |
| Lightpanda mcp | unknown tool | 0.024 / 0.029 | 0.024 / 0.028 | 0.024 / 0.029 | 600 / 600 |

**Reading.** The stdio round trip is not what costs 4–8 ms. The bare MCP round trip is 0.04 ms on manuk and 0.024 ms on Lightpanda, and a
no-op tool call through the backend is 0.08–0.10 ms. The "IPC 4–8 ms" residual in section 1 is therefore not the MCP transport. It is time inside the
navigate call that no stage timer covers. Where exactly is unmeasured: the candidates are server work between the timed stages and the reply's
build, and the per-call stage table cannot split them. This node does not attribute it; the follow-up does (W7.P1.b.a). Against the ≤8.2 ms bar, the transport is about 0.1 ms, so the
remaining gap sits in the engine path, not in the IPC.

**Gate red case.** `MANUK_MCP_BIN=/nonexistent/manuk-mcp python3 -I bench/conc/w7_p1b_noop.py --servers manuk` writes `success 0` rows and exits 1 (run as the
red case, 2026-12-09). The script also refuses to run without `MANUK_CHROME_PIN`, so no row lands without a pin.

## 6. W7.P1.b.a: the 4–8 ms that is not transport, attributed (tiny-page `navigate`)

chrome_ver = 145.0.7632.116 on every row. Host: shared dev box, load1 1.13 at start. Harness `bench/conc/w7_p1ba_attrib.py`, raw rows in `attrib-ba-raw.tsv`:
3 runs × 200 timed navigates (distinct URLs of a 90-byte page, 5 untimed warm-ups per run), one live `manuk-mcp --backend engine --agent-profile=full` per run,
p50 per stage. Seven stage timers existed; this node added four (`pre_load`, `service_websockets`, `build_loaded_total` in `agent/src/lib.rs`; `call_ask` and
`call_total` in `mcp/src/server.rs`), all behind `MANUK_PHASE_TIMING`, off by default.

| stage (disjoint, server side) | run 1 | run 2 | run 3 |
|---|---|---|---|
| `load_async` (page + realm build, section 4) | 13.82 | 13.81 | 13.80 |
| **`webmcp_poll`** = `call_total − call_ask`: the tool-list signature round trip run after every state-changing call | 3.02 | 2.98 | 3.01 |
| `pre_load`: drop previous page + GC + `malloc_trim` | 1.01 | 1.03 | 1.01 |
| `settled` | 0.70 | ~0.70 | ~0.70 |
| `fetch_join_total` (fetch ‖ realm prewarm) | 0.48 | ~0.48 | ~0.48 |
| `finish_loading` | 0.29 | ~0.29 | ~0.29 |
| `nav_fit` (tree + seed + lines + fit, cumulative) | 0.11 | ~0.11 | ~0.11 |
| `service_websockets` | 0.02 | 0.02 | 0.02 |
| **sum of named stages** | 19.52 | see raw | see raw |
| **client wall** | 19.91 | 19.86 | 19.87 |

Sum check (wall − (named stages + 0.10 ms no-op floor from section 5)): gap 0.363 / 0.365 / 0.353 ms, bound 1 ms: PASS ×3. Unnamed remainder, derived: session
gate/taint/format 0.13 ms, engine glue 0.10 ms, reply write + client read 0.16 ms.

**Reading.** The unexplained time is not transport and not the engine's page build: **3.0 ms is `webmcp()`**, the post-call `webmcp_sig` check in
`mcp/src/server.rs` (`call_tool`), which asks the backend for the page's WebMCP tool list after every call that is not read-only, so that a page registering a tool can
raise `tools/list_changed`. A tiny page registers none. It is 15% of the 19.9 ms wall and is the largest piece after the realm build. A further 1.0 ms is dropping the previous page
(`pre_load`; the W7.P2 memory cut). Everything else is below 0.7 ms. Not cut here (measurement node); follow-up W7.P1.b.a.a.

**Gate red case.** `--mutate=webmcp_poll` (drop one stage from the sum): gap 3.344 ms, FAIL, exit 1. `--mutate=load_async`: gap 14.145 ms, FAIL. The script refuses to run without `MANUK_CHROME_PIN`.

## 7. W7.P1.b.a.a: the post-call WebMCP poll is skipped when the tool list cannot have changed

chrome_ver = 145.0.7632.116 on every row. Same shared host, load1 2.6-2.8. `bench/conc/w7_p1baa_ab.py BEFORE AFTER 3 200`, two release binaries (before =
commit 988b13a78), interleaved, phase timing off.

| run | navigate p50 before | after | navigate + observe p50 before | after |
|---|---|---|---|---|
| 1 | 16.84 | 14.55 | 18.90 | 16.16 |
| 2 | 16.88 | 14.51 | 17.93 | 16.28 |
| 3 | 16.91 | 14.72 | 18.08 | 16.18 |

Navigate drops by 2.13 ms worst case (lowest before minus highest after); gate bound 2.0 ms. The node's 19.9 ms baseline (section 6) predates the
eager-compile default, so the same-day before is the fair comparison. `webmcp_poll` in the stage table (`w7_p1ba_attrib.py`, `attrib-baa-raw.tsv`) is
0.052 ms (was 3.0), sum check PASS x3. Its `--mutate=webmcp_poll` red case no longer goes red because the stage is now below the 1 ms bound;
`--mutate=load_async` still does.

**What changed.** The list is made of (a) tools the page registered, (b) declared `toolname` forms, (c) one synthesized tool per form. On a page with neither (a)
nor (b), the engine backend fingerprints the forms, labels and `form=` controls natively; if it equals the fingerprint of the list last sent, the poll runs no
script. The poll's extra page settle is then paid by the next non-navigate call instead (a navigate drops the page). Pages with (a) or (b), and the chrome
backend, poll as before.

**Limits.** A tiny page has one synthesized tool, so this measures a repeated identical form; a first visit to a different form still runs the bridge. A timer that
first registers a tool during the skipped settle is announced one state-changing call later (`tools/list` still lists it at once). Page text becoming hidden so
that it would newly withhold a *synthesized* tool does not raise `list_changed` (the tool call re-checks).

**Gate.** `mcp/tests/cdp.rs::webmcp_list_changed_is_raised_exactly_when_the_list_changes` counts notifications over seven steps;
`webmcp_list_changed_mutants_go_red` fails it with `MANUK_WEBMCP_MUTATE=no-poll`, `stale-key` and `no-marker`.
