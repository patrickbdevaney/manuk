# FL.A6.c: more tool calls per turn. Result: RED (chrome_ver=145.0.7632.116)

Registered before any batch rows existed: on **every** arm, tool calls / model turns (the final answer turn included) >= 1.5, and
passes not below control. Change = `parallel_tool_calls: true` plus one instruction line (`driver.json` parallel_text), identical on
all arms. Control = the request as it was. 3 tasks x 3 reps x 3 arms x 2 conditions, each pair back to back in random order.
Commit bdaa32f57 (manuk-mcp built from a clean worktree), one Cerebras key.

## Driver
gpt-oss-120b (the A6 driver) returned exactly 1 tool call in 3 of 3 live requests on Groq and 3 of 3 on Cerebras that asked for 3
calls at once, with parallel_tool_calls=true. So the batch uses `qwen-3.8-27b` on Cerebras, which returned 3 on that request.
These rows are not comparable with the gpt-oss A6 rows.

## Result (`a6.py pargate docs/sprint/fl/a6c`, exit 1)

| arm | runs ctrl/+par | passes ctrl/+par | infra ctrl/+par | calls/turn ctrl | calls/turn +par | turns/task ctrl/+par | median s/task unthrottled ctrl/+par |
|---|---|---|---|---|---|---|---|
| chrome-mcp | 9/9 | 9/9 | 0/0 | 0.79 | 0.79 | 4.7/4.7 | 12.17/12.69 |
| engine-proc-full | 9/9 | 9/9 | 0/0 | 0.79 | 0.79 | 4.7/4.7 | 2.80/2.46 |
| pw-proc | 9/9 | 9/9 | 0/0 | 0.84 | 0.84 | 6.3/6.3 | 8.91/8.87 |

ratio chrome-mcp / engine-proc-full, control: 4.35x [4.29-4.35 per rep]

ratio chrome-mcp / engine-proc-full, parallel: 5.16x [4.19-6.39 per rep]

GATE RED: chrome-mcp calls/turn 0.79 < 1.5; engine-proc-full calls/turn 0.79 < 1.5; pw-proc calls/turn 0.84 < 1.5

- **0 of 282 recorded turns had more than one tool call**, in either condition. The change had no effect on behaviour.
- The verdict does not depend on the denominator: with no multi-call turn, calls per *tool* turn is 1.00 everywhere.
- The three tasks are mostly dependency chains (navigate, then act on a handle from that page, then read the result). Some batching
  was possible (form: type + click from one snapshot) and the model did not do it. Even with every order-only batch taken, the
  manuk ceiling counting the final turn is about 1.1 on these tasks (11 calls / 10 turns), so this gate could not reach 1.5 there.

## The ratio is not a citable number
Load average at run start was 62 to 223 on 24 cores (other projects' jobs; per-run value in the `note` column). Chrome's browser
time is most of its wall time here and moves with load. The control/parallel difference (4.35x vs 5.16x) is noise, since both sent
the same calls. No speed claim is made from this batch; FL.A6.c.b re-measures on a quiet box.

## Gate controls
- `a6.py selftest`: stubbed two-call turn runs, answers and counts both, and the flag and text are sent only when asked. Red with
  "only the first call runs" and with "flag not sent".
- `pargate` on a copy of these rows with +par calls set to 2: GREEN; the same with one +par pass removed: RED.

## Reproduce
    export MANUK_CHROME_PIN=145.0.7632.116 A6_PROVIDER=cerebras A6_MODEL=qwen-3.8-27b
    python3 -I bench/conc/a6.py seq --reps 3 --ab-parallel --out <fresh dir> && python3 -I bench/conc/a6.py pargate <dir>
