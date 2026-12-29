# FL.P1.12: holders of an agent's memory at its peak on `/heavy` (chrome_ver=145.0.7632.116)

Build: HEAD 33e6938ee, `cargo build --release -p manuk-mcp` with `CARGO_PROFILE_RELEASE_STRIP=none
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` (symbols only; a clean worktree, because the shared tree had another node's
uncommitted `manuk-css` edit that did not compile). One agent, engine backend, full profile, the scorecard's own `heavy`
trace (navigate, then click "Pick 1337"), 3 runs. Unit: **Pss_Anon of one agent** (private memory). This is not the
scorecard's PSS-per-agent at N=5, which also holds the agent's share of the binary's file-backed pages.

## Tool
`bench/conc/fl_p1_12/`: `peakheap.c` (LD_PRELOAD; tracks every allocation with its stack and, at each new Pss_Anon high,
records the live set, page residency, smaps and mallinfo2), `run.py OUT 3`, `report.py OUT`.
The tracker's own pages are subtracted. Its peak (48.3-48.8 MB) is within
1.2% of the untracked twin runs (48.2-48.5 MB), `run.tsv`.

## Result (`peak.md`)
Holders sum to 99.7-99.8% of Pss_Anon at the peak (peak 47.39 MB, after the trace 45.05 MB).

| holder | at peak, MB | after load, MB |
|---|---|---|
| **layout solve memo: a private `Box<ComputedStyle>` per node** (`solve_memo::begin`) | **12.91** | 12.91 |
| MCP session element maps | 6.61 | 2.58 |
| SpiderMonkey malloc data | 5.86 | 6.46 |
| a11y tree (built per snapshot) | 4.16 | 1.04 |
| malloc free/retained + chunk slack (a remainder, bounded by G3) | 3.73 | 6.59 |
| SpiderMonkey GC heap | 3.46 | 4.74 |
| DOM, layout boxes, cascade styles | 2.48 + 2.04 + 1.38 | same |

* **The largest holder was not in the unattributed estimate at all.** The solve memo keeps a stripped copy of each node's
  style (`State::styles`) beside the `Arc` it already holds (`State::arcs`), so style dedup does not reach it. Independent
  check: with the existing `MANUK_NO_SOLVE_MEMO=1`, peak Pss_Anon is 34.54 [34.36-34.64] against 47.39 [47.14-47.70] MB
  (-12.9 MB, `peak-nosolvememo.md`). That switch turns the whole memo off, so it confirms the size and is not a fix.
  W7.P2.a.a's "cascade_node 12.6 MB" was a different holder, since cut by dedup.
* **Transient:** peak minus after-load is only 2.35 [2.10-2.61] MB net. The session maps and a11y tree give back 7.2 MB,
  but the GC heap and allocator retention grow by about 4.1 MB over the same window. So the node note's condition
  (">= 8 MB transient") is **not met**; the lever is the retained memo, not load-time scratch.

## Gate
`report.py OUT` exits 0 iff, in every run: **G1** named holders within 10% of Pss_Anon at the peak sample; **G2** tracked
live bytes within 5% of glibc's in-use bytes; **G3** the free/retained remainder <= glibc's free bytes + 10% of Pss_Anon.
* green: 3/3 runs, named/pss 0.997-0.998, G2 43.1 vs 43.3 MB.
* red, one holder hidden (`--hide @largest`): named/pss 0.723-0.726, G1 RED, exit 1.
* red, tracker missing allocations (`PEAKHEAP_MUTANT=miss run.py`): G1 stays green (the remainder absorbs it), G2 RED
  (30.2 vs 43.3 MB) and G3 RED, exit 1.
