# FL.0.a.b — A3 re-band at HEAD (chrome_ver=145.0.7632.116)

Node: FL.0.a.b (A3 memory per agent, N=5, 3 runs). Commit under test: `ae90ae4d3` (HEAD at run time, clean worktree
`../manuk-wt-FL.0.a.b`). Binary: `cargo build --release -p manuk-mcp` (the `-p` build; no Stylo marker), frozen copy
used by both arms. Lightpanda: pinned release 1.0.6, sha256 `a9bff4c0b8498433cd16d8165a5e5b47181e5690d4c8e1f011d601f1f2e8a467`.
Both arms ran in the same harness and the same 8 traces, one after the other in one backseat.slice scope. The engine
rows are caged (`caged=True`, 8 GB cgroup, `cage_gb=8`); the Lightpanda rows are `caged=False` because `w7_lp_arm.py`
calls `run_cell` directly, not `caged_cell`. Peak PSS of 5 agents is ~63 MB for Lightpanda, far under the cage, so
the cage does not bind. Host load ~47-52 during the run; PSS is load-insensitive.

## Commands
```
MANUK_CHROME_PIN=145.0.7632.116 MANUK_MCP_BIN=/tmp/lp/manuk-mcp-p LP_BIN=/tmp/lp/lightpanda \
  python3 -I bench/conc/harness.py run --arms engine-proc-full --ns 5 --runs 3 --out docs/sprint/fl/fl0ab/engine.tsv
MANUK_CHROME_PIN=145.0.7632.116 MANUK_MCP_BIN=/tmp/lp/manuk-mcp-p LP_BIN=/tmp/lp/lightpanda \
  python3 -I bench/conc/w7_lp_arm.py --n 5 --runs 3 --out docs/sprint/fl/fl0ab/lp.tsv
```
Guard proof: `harness.check_mcp_bin` accepts the `-p` binary and refuses a copy with `Stylo cascade panicked`
appended (`refusing: ... is the workspace-unified Stylo build`). Red proof for the 2x bar: the FINISH-LINE A3 bar
(<= 2x Lightpanda = 25.4 MB) is missed by the engine band below.

## Result (MB PSS per agent = peak PSS / 5; 3 runs each; success 5/5 traces x 8 for both arms)

| arm | runs (peak PSS MB) | per agent, mean [min-max] | chrome_ver |
|---|---|---|---|
| engine-proc-full (`-p` build) | 386.6, 326.3, 381.2 | **72.9 [65.3-77.3]** | 145.0.7632.116 |
| lightpanda-mcp 1.0.6 | 63.3, 63.4, 63.3 | **12.7 [12.7-12.7]** | 145.0.7632.116 |

Engine / Lightpanda = 5.7x against a bar of 2x (25.4 MB). **Bar NOT met.** The stale 117.4 MB figure (W7.A0, 11-28)
is superseded for FINISH-LINE A3.

Caveat, not yet explained: `docs/sprint/fl/p1/fl_p1_6_a_a.md` measured 42.3 MB per agent at N=5 on the `/heavy` page
with a `-p` build at c64dd8423. This grid (all 8 traces, iso included) gives 72.9 on a `-p` build at ae90ae4d3. The
two are not yet reconciled; see the follow-up node FL.0.a.b.a in GRAPH.tsv.

Raw rows: `engine.tsv`, `lp.tsv` (harness COLS; `chrome_ver` column on every row).
