# FL.A7.b.a.a.a.a.a.a.a: seed-2 replicate of the retry-on-400 A/B (completed GREEN by FL.A7.b.a.a.a.a.a.a.a.a)

Same recipe as docs/sprint/fl/a7baaaa-a2 (a6 seq, pw-proc, gpt-oss-20b, reasoning_effort=low, --ab-retry, 12 reps x 3 tasks = 36 pairs),
with `--seed 2` (run.py) and chrome_ver=145.0.7632.116. Scored with `python3 -I ../a7baaaa-a2/score.py out 2` (score.py now takes the seed;
`--swap` is the label-swap mutation).

## What happened
- Launched once via `go.sh` in `systemd-run --user --scope --slice=backseat.slice -p MemoryMax=8G`. No oomd kills.
- Stopped after 47 of 72 runs (partial output kept in out/, not scored): 15 pass, 7 fail, 24 infra. 21 of the infra rows are
  `rate limited after retries` and 3 are HTTP 400 (2 "tool call validation", 1 "Parsing failed"); the 400s are counted in the
  with/without tallies only once a pair is complete.
- Quota probe (one 1-token request per key, `x-ratelimit-*` headers, read 2026-12-24 after the stop):
  keys 1,5,10,11,14,17 at 0 remaining; key 6 returns 401; key 9,13,15 at 1; the rest between 2 and 55 remaining.
  Reset windows for the depleted keys are 10h48m to 24h, so the cap is per key per day (memory: groq-gpt-oss-120b-daily-request-cap).
  A full 36-pair run needs about 360 turn requests plus 429 retries; the headroom today is roughly 230 requests across all keys.
- Per the pre-registered rule, the rep count and key rule are NOT changed to fit. The row is calendar-gated.

## Default flip (not landed)
The node's first half (make reorder-retry the a6 default, A6_RETRY_400=off to opt out) is gated on this replicate being green.
The change is saved as `default-flip.patch` in this directory (apply with `git apply`). bench/conc/a6.py is unchanged on the branch.

## Gate
Not yet run to completion. The verdict is undetermined. The gate is: among without-run 400s (>=3), the with-run clears >=2/3, and
passes with >= without. Follow-up row: see docs/sprint/GRAPH.tsv (FL.A7.b.a.a.a.a.a.a.a.a).

## Completed run (FL.A7.b.a.a.a.a.a.a.a.a, 2026-12-25 22:33-23:30 EST)
- Key probe before launch (one 1-token request each): the 12 listed keys had 88-99 requests remaining (1095 total).
- `go2.sh` (same recipe, FRESH out dir `out2/`, log `run2.log`), run in a backseat.slice scope, MemoryMax=8G. 72/72 runs, 0 rate-limit rows.
- `python3 -I ../a7baaaa-a2/score.py out2 2`: `pairs 36 without-400 4 with-400-total 0 cleared 4 pass with 21 without 16` -> **green**.
  The arm column (`pw-proc` vs `pw-proc+retry`) agrees with the replayed order: all 4 HTTP 400 "Parsing failed" rows are in the without arm.
- Mutation `score.py out2 2 --swap`: `without-400 0 ... pass with 16 without 21` -> `BLOCKED(<3 400s)` (non-green).
- chrome_ver=145.0.7632.116, commit d55946345, model openai/gpt-oss-20b, reasoning_effort=low.
- default-flip.patch applied: reorder-retry is now the a6 default; `A6_RETRY_400=off` opts out.
