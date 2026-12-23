# FL.S1.b.b isolation-on vs off, corpus runs (chrome_ver=145.0.7632.116)

Human corpus: `bench/human-tasks/run.py --arms manuk --runs 3 --jobs 2` (v1 rules, live web, Xvfb GUI path), with and without `MANUK_ISOLATE=1`. Raw rows: `human-isolation-off.tsv`, `human-isolation-on.tsv`.

| mode | per-run passes /100 | tasks >=2 of 3 |
|---|---|---|
| isolation off | 22, 18, 19 (band 18-22) | 19/100 |
| isolation on  | 27, 28, 26 (band 26-28) | 27/100 |

The live web moved between the two passes (off ran first, on ~70 min later), so the +8 tasks is NOT credited to isolation; the bands do not overlap but the runs were not interleaved. The only claim: isolation on is not worse on the human corpus.

40-task suite (`run_arm.py --arm manuk` vs `--arm manuk-isolated`, Haiku driver, 3 runs, interleaved per run; rows appended to SCOREBOARD.tsv):

| mode | passes per run /40 | tasks >=2 of 3 | median peak_rss_mb (tree) | median s/task | mean output tokens |
|---|---|---|---|---|---|
| manuk (in-process) | 40, 40, 39 | 40/40 | 156.0 | 6.9 | 453.8 |
| manuk-isolated | 39, 39, 40 | 39/40 | 174.5 | 7.1 | 458.2 |

Deltas: +18.5 MB per task process tree (+12%), +0.2 s per task (+3%, whole task incl. model turns, so ms/call not separable here). Pass bands overlap (39-40 vs 39-40).
Not measured: per-call latency in ms isolated from model time (no per-tool timing in the turns log), and the human corpus has no memory column.
Red control: run_arm.py --arm manuk-isolated --break-verifier L01 -> FAIL (verifier can go red).
