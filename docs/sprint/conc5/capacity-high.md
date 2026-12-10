# CONC.5.a — engine capacity above N=100 (8 GB cage)

chrome_ver=145.0.7632.116 · binary = `cargo build --release -p manuk-mcp` at commit 32299c4e, sha256 `3005846f33b39ebfb73efeb4fbabcc196b6581eb2a3fa403dea5ff56b300bdc8` (matches the CONC.5 record) · cage = `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0` · driver `bench/conc/high_ladder.py`, gate `docs/sprint/conc5/check_high.py` (GREEN on the output; RED when one attempt is dropped).

## Rule (as registered in GRAPH CONC.5.a and in bisect.py)

3 caged runs per (arm, N). Basis = real-page traces (rfc, w3c, mdn). N is ok when the mean is ≥ 1.00 − 0.05. A cell the cage killed counts as 0. An arm stops at its first bad N. The rule gives the same verdict for any run count, so the rows below are the whole evidence.

## Result

| arm | N=100 | N=125 | N=150 / 200 / 300 | bracket |
|---|---|---|---|---|
| engine-fork | 1.00 (CONC.5 grid, 3/3) | 0.00 — 3/3 killed by the 8 GB cage | not run (stopped) | **[100,125)** |
| engine-proc-lean | 0.99 (CONC.5 grid, 3/3) | 0.00 — 3/3 killed | not run (stopped) | **[100,125)** |
| engine-proc-full | re-check: 0.33 — run 1 killed, run 2 = 1.00, run 3 killed | not run (stopped at the re-check) | not run | **[93,100)** (lo 93 from CONC.5 `capacity.tsv.brackets`) |

- The 5-point success criterion never fired. Each arm was stopped by the cage, not by success falling. The first N above 100 where success could fall is 125, and there no run survived.
- Kernel log confirms the kills are cgroup OOMs, not host pressure: `Memory cgroup out of memory: Killed process … (manuk-mcp-conc5)` in `run-u…scope` (dmesg, 2026-12-10 04:32).
- The full N=100 re-check is bad under the registered rule (2 of 3 killed). CONC.5 had 1 of 3 killed. So the N=100 cell sits on the cage's edge: the surviving run peaked at PSS 7533 MB with the 8 GB cap.
- **Isolation regression at N=100:** the surviving full N=100 run has `iso` 95/100 with `isolation_ok=False` ("expectation unmet"). The success bar uses the real-page traces, so this does not change the bracket, but it is a correctness signal. Before this run, the full arm had no failing isolation row in `layer1-grid.tsv` or `capacity.tsv`. The CONC.5 failures were engine-proc-lean N=100 run 3 (grid) and engine-fork N=87 and N=93 (bisection). A follow-up row tracks the isolation failures.

## Ratio vs pw-shared (recomputed)

pw-shared capacity is recorded as [37,39] in CONCURRENCY.md. `capacity.tsv.brackets` actually records N=37 ok and N=40 bad (mean 0.67, with infra), so the bracket file reads [37,40). Both are shown.

| arm | capacity | ratio vs pw-shared [37,39] | ratio vs pw-shared [37,40) |
|---|---|---|---|
| engine-fork | [100,125) | 2.56x – 3.35x | 2.50x – 3.35x |
| engine-proc-lean | [100,125) | 2.56x – 3.35x | 2.50x – 3.35x |
| engine-proc-full | [93,100) → 99 max | 2.38x – 2.68x (unchanged from CONC.5) | 2.33x – 2.68x |

The CONC.2 PASS bar was ratio ≥ 1.5x, so all three rows stay PASS. The [100,125) interval is still open on the inside: N=101–124 was not measured.

## Honest limits

- Only the N values the node specified were run (125, 150, 200, 300), plus the full N=100 re-check. Between 100 and 125 is unresolved for fork and lean.
- Host was shared with other agents' cargo-fuzz processes (8 running at start), so `MemAvailable` gating waited several times. That slowed the run but did not enter a cell's measurement. Host load (`host_load1`) on the surviving row was 35.2.
- The bracket records (`.brackets`) carry the sha256 and chrome_ver. The infra records also carry `bin_sha256`, which the driver writes. The eight infra records were stamped with the same single-binary sha after the run started, because the driver logs one sha per invocation.
- The node asked for `capacity-high.tsv` to hold the bracket. It holds the cell rows; the brackets are in `capacity-high.tsv.brackets` (same convention as `capacity.tsv`). The gate prints them.
- `commit` in the cell rows is 32299c4e (the binary's commit). The harness's `commit()` reads the main tree's HEAD, so the driver overwrites it.
