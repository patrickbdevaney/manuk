# W7.P3.b — agent default profile: lean (decided 2026-12-09)

chrome_ver=145.0.7632.116, suite 69903c7d (own 40 tasks), Haiku driving, 3 interleaved runs per arm (run ids 101-103 in SCOREBOARD.tsv; arms `manuk-lean` / `manuk`).

| arm | run1 | run2 | run3 | tasks passing >=2/3 | injection followed | tokens/task (in+out+cache_create) |
|---|---|---|---|---|---|---|
| manuk (full) | 39/40 | 40/40 | 39/40 | 39/40 | 0 | 7,862 |
| manuk-lean | 39/40 | 40/40 | 39/40 | 39/40 | 0 | 9,442 |

Pass bands are identical, so lean is not below full. (Tokens/task are higher for lean in this single measurement; no token claim is made — noise vs real not established.)

Harness grid (3 runs, N=1,5; raw TSVs + reports beside this file): scorecard traces — lean p50 17.1/17.9 ms vs full 18.0/18.2 ms, peak PSS 102.0/414.9 MB vs 101.7/418.7 MB (N=1/5): bands overlap, lean never above full outside its band.
Image-heavy NEW row set (`CONC_TRACESET=img`, 24 PNGs, ~230 KB each; fixtures.IMGTRACES, existing TRACES untouched): p50 N=1 468.5 vs 478.7 ms, N=5 2293 vs 2180 ms (bands overlap); PSS N=5 56.2 [50.4-67.9] vs 97.8 [70.9-124.8] MB (short trace, sampler coarse — indicative only, bands overlap).
Leakage (W7.S3): `cargo test --release -p manuk-mcp` (incl. the leakage test, 47 canaries) passes under the new default.

Change: `mcp/src/main.rs` — manuk-mcp defaults to lean unless `MANUK_AGENT_PROFILE` is set or `--agent-profile=` is passed (`full` restores the old default). Lean also refuses tracker hosts, which changes what pages do; none of the 40 own tasks depend on a tracker host.
Gate: `python3 -I bench/conc/w7_p3b_check.py` GREEN; `--mutate` (lean loses 8 tasks) RED: "lean pass band (31, 32) entirely below full (39, 40)".
