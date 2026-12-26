# twitch: the work behind the two generic event-loop owners (USABLE.0.a.b.b.a.a.a.a.a)

chrome_ver=145.0.7632.116. Command per run: `MANUK_JS_SAMPLE=1 MANUK_NET_TRACE=<d>/net.tsv target/release/manuk render https://www.twitch.tv/ -o out.png --width 1280 --height 720 --gui-path`; gate: `python3 -I scripts/twitch-budget.py --owners <3 runs>`.

Method: with `MANUK_JS_SAMPLE=1` (and tracing) each task/microtask runs in a 1 ms stack-sampling window (watchdog interrupt, engine/js watchdog.rs); the event loop traces one `js_stack` line per distinct stack. Inner function = innermost frame (line:col stripped).

Finding (3 runs, identical to within 2 points): both generic owners are the same work: **our own CSSOM `insertRule` path** (`__splitRules`, `__ruleOf`, `asArray` in event_loop_prelude.js / collections.js), reached from the page's styled-components-style `flushStyles` -> `insertRules` -> `insertRule`.

| owner | time | `__splitRules` | `asArray` | top-5 cover |
|---|---|---|---|---|
| task `p1.onmessage` scheduler wrapper | ~2.0-2.2 s | 72.5-73.7% | 3.8-4.1% | 80.8-82.5% |
| microtask `function(){0==(6&i3)&&n5()}` | ~1.4-1.5 s | 53.7-56.0% | 20.0-21.0% | 79.6-80.3% |

Mutation: runs without `MANUK_JS_SAMPLE` (o1-o3) have no `js_stack` lines: 0 samples, gate RED.
Sampling is a diagnostic: it perturbs timing slightly (wall 12.0-13.4 s vs 12.1-16.1 s unsampled).
Follow-up: make `__splitRules` incremental (node USABLE.0.a.b.b.a.a.a.a.a.a).

## After: incremental `<style>` sheet (USABLE.0.a.b.b.a.a.a.a.a.a)

chrome_ver=145.0.7632.116, same command, 3 sampled runs each, baseline binary (HEAD 488f42c0f) vs patched, same session.
`insertRule`/`deleteRule` now reuse a split cached per sheet text and `__syncRules` rebuilds only the tail after the common prefix (an append builds one rule instead of re-splitting and re-binding all of them).

| | baseline (b1/b2/b3) | patched (n1/n2/n3) |
|---|---|---|
| event-loop eval | 3760 / 5445 / 5512 ms | 3097 / 3070 / 2803 ms (-39% on the means) |
| `p1.onmessage` task time | 1726 / 2522 / 2630 ms | 897 / 975 / 796 ms |
| `n5` microtask time | 837 / 1522 / 1510 ms | 869 / 776 / 719 ms |
| `__splitRules` share of task | 68.7 / 72.0 / 73.1% | not in top-5 |
| `__splitRules` share of microtask | 36.6 / 48.5 / 50.8% | not in top-5 |
| `asArray` share of microtask | 36.0 / 23.7 / 21.8% | 41.5 / 41.9 / 42.0% (absolute 300-360 ms, unchanged) |

Gate status: the `__splitRules` clause and the >=30% loop-eval clause are met; the "`__splitRules`+`asArray` < 20%" clause is NOT met for the microtask, because `asArray` (collections.js `live()` recomputing `childNodes`/`children` on every `.length`/index) is a separate, unchanged ~300 ms. Follow-up node filed.

## USABLE.0.a.b.b.a.a.a.a.a.a.a — live childNodes/children/getElementsByTagName snapshots cached per child-list epoch

`collections.js` live() rebuilt the whole native child list on every `.length`/`[i]`; it now caches per (element, accessor) keyed on `__treeSeq(el)` (new `Dom::tree_seq`, bumped on every child-list link/unlink). chrome_ver=145.0.7632.116, 3 sampled runs (target/u0a-run/d1-d3) vs n1-n3:

| | before (n1-n3) | after (d1-d3) |
|---|---|---|
| event-loop eval | 3097 / 3070 / 2803 ms | 2261 / 2301 / 2343 ms (-24% vs mean) |
| `asArray` in n5 microtask | 40.7-46.6% (317-385 ms, run c1-c3 on the pre-cache binary) | absent from top-5 inner functions; microtask is 19.3% of loop time (437 ms) |
| `asArray` in p1.onmessage task | 11-13% | absent from top-5 |

Gate: g_live_collection_snapshot_cache (every mutation kind: append/insertBefore/remove/replace/fragment/move/innerHTML/textContent); red when `snap()` ignores the sequence.

## Re-check of USABLE.0.a.b.b.a.a.a.a.a.a's blocked clause (after .a landed)

chrome_ver=145.0.7632.116, HEAD 5685a7345 (no engine change since 6ed8eae6b), 3 fresh sampled runs target/u0a-run/e1-e3, same command.
Gate: `python3 -I scripts/twitch-rule-share.py target/u0a-run/e1 e2 e3` (innermost frame `__splitRules`/`asArray`, share of each owner's samples; RED at >=20%).

| runs | `__splitRules`+`asArray` in `p1.onmessage` task | in `n5` microtask | event-loop eval (js_owner) |
|---|---|---|---|
| baseline b1-b3 | 74% (b1) | 73% (b1) | 3760 / 5445 / 5512 ms |
| incremental sheet only n1-n3 | 11.8-14.7% | 41.5-42.0% (RED) | 3097 / 3070 / 2803 ms |
| + live-collection cache e1-e3 | 0.0-0.4% | 0.0-0.5% | 2212 / 2139 / 2170 ms (-55% vs baseline mean) |

Mutation: the same script on n1-n3 (old per-access recompute) and b1-b3 (old re-split path) exits 1.
