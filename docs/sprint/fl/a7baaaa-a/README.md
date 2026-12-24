# FL.A7.b.a.a.a.a.a — retry-once-with-reordered-tools on HTTP 400, end-to-end at low effort

chrome_ver=145.0.7632.116, openai/gpt-oss-20b, reasoning_effort=low, temperature 0, `a6 seq --arms pw-proc --reps 12 --seed 1`
(36 runs per condition), same 12 keys (GROQ_API_KEY_1,3,5,9-17), 2026-12-24. Request count checked first: ~450 needed, ~1150 left across keys.
Switch: `A6_RETRY_400=reorder` (bench/conc/a6.py `chat`: on 400, one retry with the tool list in a seeded new order; every arm; default off).
Mechanism checked offline with a mock server that 400s unless the first tool changes (without the switch -> Infra, with it -> ok).
Launch: `go.sh` (with-arm first, then without-arm, sequential), `run.py` (runpy wrapper).

| condition | pass | fail | infra-400 | infra other |
|---|---|---|---|---|
| with retry | 16 | 16 | 3 | 1 (rate limited after retries) |
| without retry | 22 | 14 | 0 | 0 |

With-arm: 12 requests got a 400 and were retried; 8 cleared, 4 still 400 (3 ended a run on the second 400; the fourth
then hit the rate limit and ended that run infra). Without-arm: not one run hit a 400.

Gate (pre-registered): infra-400 runs with <= 1/3 of the without-arm count, no arm's pass count falls. Without-arm count = 0,
with-arm = 3, and passes fell 22 -> 16. **RED.**

Reading: the 400s are not a steady rate. The earlier capture (hours before) saw 7/36 runs end on a 400; the without-arm
here saw 0/36, so there was nothing for the retry to remove, and the A/B cannot show a benefit. The 8/12 clear rate agrees
with the replay result (17/21), but the with-arm still lost runs to 400s the without-arm never met, and 6 fewer passes.
The two arms ran one after the other (~1 h apart), so time-varying provider behaviour and 429 throttling are confounded
with the condition. Not claimed: that the retry helps or hurts end-to-end.
