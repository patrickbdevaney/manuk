# FL.D1.2 — cap the SpiderMonkey helper threads on the agent path

chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`). Engine tree identical to origin/main at measurement time
(`git diff a7b88e2d6 origin/main -- engine mcp` is empty); the only engine change is `engine/js/src/sm/forkpool.rs`.

## What changed
`MANUK_JS_HELPERS=<n>` (n >= 1) turns on the embedder-owned helper pool (`JS::SetHelperThreadTaskCallback`, the
mechanism the zygote already uses) on the plain agent path, with `n` threads. Unset, `0` or unparsable = SpiderMonkey's
stock pool (8 "JS Helper" threads on this 24-core box, `min(cpus, 8)`). The zygote keeps its own 4-thread pool.
**Default is still stock.** Flipping the default is not done here: the memory row did not move (below), so there is no
measured reason to change behaviour for everyone.

## Gate (`bench/conc/fl_d1_2_ab.py 3 200`, interleaved, alternating order, 3 reps x 2 arms)
Raw rows: `docs/sprint/fl/d1-2.tsv`. Mutant (`--mutate`, "on" arm set to 0): `docs/sprint/fl/d1-2-mutant.tsv`.

| metric | on: `MANUK_JS_HELPERS=1` | off: stock | verdict |
|---|---|---|---|
| threads of a live agent after one navigate (N=1), 6 cells | **8** (1 JS Helper) every cell | **15** (8 JS Helper) every cell | PASS (<= 8) |
| PSS per agent, engine-proc-full N=5, /heavy (MB) | 43.389 [43.345-43.419] | 43.463 [43.414-43.504] | **FAIL**: bands overlap by 0.005 MB; the difference is 0.07 MB (0.2%) |
| tiny-page navigate p50, N=200 per rep (ms) | 0.839 [0.824-0.864] | 0.848 [0.826-0.868] | PASS (bands overlap, not worse) |

Overall: **FAIL** (`check mb_disjoint_lower`). Per the node's own note ("If MB does not move, say so and mark DONE
with the band"), the node is DONE with the band recorded: the cap works, and it does not move A3.

## Why memory does not move
The 7 helper threads' stacks are reserved, not touched; their PSS is a few pages each. At N=1 the agent's 34 MB
PSS is 70% mapped binary (DEPS-live.tsv), and the thread stacks are inside the "anon" 5.2 MB, which the cap does
not shrink measurably. The 0.07 MB difference is within noise. The thread count is a real change (15 -> 8) but it is
not one of the bars.

## Mutation (the gate goes red)
`--mutate` runs the "on" arm with `MANUK_JS_HELPERS=0`: threads 15, `check threads_on_le_8 FAIL`,
`check mb_disjoint_lower FAIL`, verdict FAIL (`d1-2-mutant.tsv`).

## Safety of a 1-thread pool
Checked (both arms): a 400k-object GC loop plus 30 x 50k string allocations completes and returns the right result
on both arms (`document.title` "OK gc 400000"). WebAssembly is not wired in this engine's page realm
(`WebAssembly.Module` throws; the title stays "x" in both arms), so wasm tier-2 helper tasks are not exercised.
Before any default flip: a 40-task agent run with `MANUK_JS_HELPERS=1` is needed; this node did not do it.

## Honest limits
- Threads are counted from `/proc/PID/task/*/comm`; memory is PSS from `/proc/PID/smaps_rollup`.
- 3 reps per arm, so the bands are narrow but small-N; the 0.07 MB gap is far inside the spread of either arm.
