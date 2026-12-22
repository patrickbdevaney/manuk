# AGENT-SCORECARD N=1 re-band at HEAD (FL.0.a.a)

Re-band of the A2 speed row (`docs/sprint/w7/AGENT-SCORECARD.md` is the W7.A0 baseline, 40.2 ms, and is NOT edited).
Commit under test: 006bc2a90 (HEAD of main when run; binary built from a clean worktree of that commit, copied to /tmp/fl0aa/manuk-mcp).
chrome_ver = 145.0.7632.116 on every row (`MANUK_CHROME_PIN`). Protocol as W7.A0: N=1, 3 runs, scripted traces, per-arm caged cells.
Arms run: engine-proc-full and chrome-mcp interleaved (`bench/conc/harness.py run --arms engine-proc-full,chrome-mcp --ns 1 --runs 3`),
then lightpanda-mcp (`bench/conc/w7_lp_arm.py --n 1 --runs 3`, LP_BIN = pinned 1.0.6, sha256 a9bff4c0...e467 verified).
Host: shared dev host, load1 13-19 during the runs (per-row `host_load1` in the raw TSVs). Raw rows: `n1-harness.tsv`, `n1-lp.tsv`.
The table below is produced by `bench/conc/w7_a0_report.py n1-harness.tsv n1-lp.tsv`; the same format as the W7.A0 table so
`scripts/finish-line.py` A2 can read it.

## 1. Scripted axes, N=1: 3 runs, mean [min-max]

| arm | N | runs | success | p50 ms/call | p95 ms/call | cold first-call p50 ms | ok traces/min | peak PSS MB | PSS MB per agent | chrome_ver |
|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 1 | 3 | 1.00 [1.00-1.00] | 1072.5 [1063.9-1080.8] | 2842.0 [2661.2-3154.6] | 7.2 [5.8-9.8] | 14.6 [14.2-14.9] | 651.3 [642.7-667.6] | 651.3 [642.7-667.6] | 145.0.7632.116 |
| engine-proc-full | 1 | 3 | 1.00 [1.00-1.00] | 14.8 [13.5-17.3] | 426.6 [408.1-438.6] | 17.9 [9.3-32.0] | 133.8 [127.7-137.9] | 69.4 [63.1-81.9] | 69.4 [63.1-81.9] | 145.0.7632.116 |
| lightpanda-mcp | 1 | 3 | 1.00 [1.00-1.00] | 2.8 [2.4-3.5] | 16.2 [12.8-19.9] | 44.0 [14.1-88.7] | 266.2 [257.9-272.0] | 18.8 [18.5-18.9] | 18.8 [18.5-18.9] | 145.0.7632.116 |

## 2. Reading

- engine-proc-full p50 14.8 [13.5-17.3] ms: OUTSIDE the W7.A0 band 37.8-42.8 ms, so the A2 today cell moves to this band.
- Lightpanda p50 2.8 [2.4-3.5] ms on this host (W7.A0: 4.1 [3.8-4.5]); the Lightpanda band moved with the host too.
- A2 bar (SUCCESS.md, unchanged): engine <= 2x Lightpanda p50. Ratio of medians here 13.5-14.8 / 2.6-2.8 ~ 5x: NOT met.
- The W7.P1 claim (22-27 ms, docs/sprint/JOURNAL.md:982) is not reproduced by this band (14.8 ms); it is superseded by this later
  measurement. It is not the 37.8-42.8 band, so the gate rule for the P1 claim (retract when inside the W7.A0 band) is not triggered.
- Chrome p50 1072.5 [1063.9-1080.8] ms matches the W7.A0 1067.5 [1055.2-1076.7] band: the harness is stable across the two dates.
