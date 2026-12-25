# FL.A7.b.a.a.a.a.a.a: retry-on-400 A/B, conditions interleaved per (task, rep)

a6 seq, arm pw-proc, gpt-oss-20b, reasoning_effort=low, 12 reps x 3 tasks = 36 pairs (72 runs), chrome_ver=145.0.7632.116.
Each pair: without-retry and with-retry (A6_RETRY_400=reorder semantics via `--ab-retry`) back to back, random order, same key.
Command: `go.sh` (run.py passes `--ab-retry`). Raw: out/a6-runs.tsv, out/a6-turns.tsv, run.log.

Note: this run's runs.tsv arm column lacks the `+retry` suffix (a6.py fixed afterwards); `score.py` replays the seeded rng
(seed 1) to recover the condition per run. Cross-check: the log's final retry stats (11 retried 400s, 9 cleared) equal the
with-arm 400 count the replay yields (11 hit 400 once, 2 still ended on a 400).

## Result (python3 -I score.py out)
pairs 36; without-run ended on HTTP 400: 11; of those the with-run did not end on a 400: 10 (>= 2/3); total passes with 18 vs without 10.
Verdict: GREEN. Mutation (condition labels swapped) gives without-400 = 2 -> BLOCKED(<3 400s), so the gate can go red.
Caveat: one 36-pair run on one model/effort; the 8 extra passes are mostly the without-arm's infra-400 runs counted as failures.
