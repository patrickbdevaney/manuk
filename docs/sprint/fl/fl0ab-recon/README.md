# FL.0.a.b.a — the /heavy and trace-grid memory figures are the same engine, different pages (chrome_ver=145.0.7632.116)

Commit `40e26acc1`, one binary (`cargo build --release -p manuk-mcp` from a clean worktree, sha256
`261b35f28376…`, 57,257,400 B; `harness.check_mcp_bin` accepts it). N=5 agents, 3 runs each, PSS per agent in MB,
mean [min-max]. Every row in the TSVs carries `chrome_ver`. Host load 49-54; PSS is load-insensitive.

## Both figures at HEAD
| figure | method | then | HEAD `40e26acc1` |
|---|---|---|---|
| "/heavy" | navigate `/heavy`, settle, read PSS (`recon.tsv` mode `nav`) | 42.3 (c64dd8423) | **27.5 [27.5-27.6]** |
| "trace grid" | `harness.py run`: peak summed PSS over all 8 traces / 5 (`grid.tsv`) | 72.9 (ae90ae4d3) | **56.2 [50.6-61.7]** |

The gap is still there on one binary (28.6 MB), so it is not a commit or a build difference between the two old
measurements. Both figures fell by a similar amount (15 and 17 MB) between their old commits and HEAD; which commits did
that was not bisected.

## Cause: the trace mix
The grid number is the memory of the instant when all agents are on the largest real pages, not on `/heavy`.
Per trace, on fresh agents (`recon.tsv` mode `alone`, peak):

| trace | MB/agent |
|---|---|
| iso, form, late, walk | 17.1 - 18.2 |
| rfc | 30.3 [29.5-30.9] |
| heavy (navigate, snapshot, click) | 32.4 [32.4-32.4] |
| mdn | 46.4 [46.3-46.6] |
| **w3c** | **56.4 [55.1-57.5]** |

* w3c alone (56.4) matches the grid (56.2): residual -0.2 MB against the 5 MB limit.
* In all 3 grid runs, 5 of 5 agents are on `w3c` or `mdn` at the peak sample (`timeline.tsv`).
* The terms between 27.5 and 56.4: reading and clicking `/heavy` instead of only loading it, +4.9 (32.4); the w3c page
  instead of `/heavy`, +24.0.
* Accumulation across traces on a long-lived agent is small: the cumulative `ladder` peaks at w3c at 60.4 [56.7-62.6],
  +4 over w3c alone. The grid's runs 1 and 3 each had one agent at 79-81 MB at the peak sample; that single-agent
  excursion is not explained here and is why the grid band is wide.

## Gate
`python3 -I verdict.py` → GREEN. Red proof: `python3 -I verdict.py --drop w3c,mdn` (the named cause removed from the
data) → residual +23.8, RED, rc=1.

## A3 consequence
Lightpanda 1.0.6, same session (`lp.tsv`): 46.8, 44.6, 58.2 MB total → **10.0 [8.9-11.6]** MB/agent. Engine on the
grid is 56.2, **5.6x** Lightpanda against a bar of 2x. Bar NOT met. Quote a memory figure with its page: `/heavy`
load-only (27.5) is not the A3 number; the grid is.

## Reproduce
```
export MANUK_CHROME_PIN=145.0.7632.116 MANUK_MCP_BIN=<a -p build>
CONC_TIMELINE_OUT=D/timeline.tsv python3 -I bench/conc/harness.py run --arms engine-proc-full --ns 5 --runs 3 --out D/grid.tsv
python3 -I D/recon.py D/recon.tsv
LP_BIN=/tmp/lp/lightpanda python3 -I bench/conc/w7_lp_arm.py --n 5 --runs 3 --out D/lp.tsv
python3 -I D/verdict.py
```
