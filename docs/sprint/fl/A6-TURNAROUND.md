# FL.A6 — end-to-end agent turnaround (finish-line row A6), chrome_ver=145.0.7632.116

Driver: GroqCloud `openai/gpt-oss-120b` over the OpenAI-compatible API (temperature 0), one named key per repetition
(GROQ_API_KEY_2/3/4; names only, values are read from `.env` by `bench/conc/layer2.py read_key`). Arms: `engine-proc-full`
(`manuk-mcp --backend engine`), `chrome-mcp` (`manuk-mcp --backend chrome`, Chrome 145.0.7632.116), `pw-proc` (Playwright MCP on the
same Chrome). Tasks: the CONC Layer 2 fixture tasks `form`, `late` (fetch + timer), `walk` (bench/conc/layer2.py TASKS), on the
local fixture server. Script: `bench/conc/a6.py`; raw data in this directory: `a6/a6-runs.tsv` (one row per task run),
`a6/a6-turns.tsv` (one row per turn: model_s / throttle_s / browser_s / harness_s), `a6/a6-conc.tsv`, `a6/a6-traj.jsonl`.
Commits under test: d2660121b (almost all rows) and 8227e12f7 / 2f2098e88 (last N=20 reps; no engine/ change between them).

Not run: arm (a), Haiku called directly through the Anthropic API. This box has no Anthropic API key (`.env` holds only Groq and judge
keys). That is follow-up FL.A6.a.

## 1. Sequential (N=1), live model, 3 tasks x 3 reps per arm, arms interleaved in random order within each (task, rep)

Headline seconds are **unthrottled**: wall minus the time lost to Groq free-tier 429s (TPM 8000; rejected round trips plus sleeps). That time is
recorded in `throttle_s` and are shown in their own column. Bands are [min-max] of the three per-rep medians.

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 8 / 8 / 1 | 10.16 [7.09-11.59] | 12.04 [11.34-17.48] | 31.9 | 10.14 [7.08-11.57] | 4.57 | 4.93 | 0.02 | 25.15 | 0.000 / 0.000 | 51.09 [49.79-65.01] % | 6.0 |
| engine-proc-full | 9 / 9 / 0 | 3.90 [3.55-5.87] | 9.33 [4.16-20.97] | 37.5 | 3.89 [3.54-5.86] | 3.67 | 0.10 | 0.01 | 34.46 | 0.000 / 0.000 | 6.18 [4.10-53.01] % | 6 |
| pw-proc | 9 / 9 / 0 | 8.07 [7.40-8.94] | 11.46 [8.76-13.05] | 129.5 | 7.60 [6.92-8.44] | 5.45 | 1.56 | 0.49 | 121.45 | 0.000 / 0.000 | 30.74 [18.44-42.36] % | 7 |

Re-scored 2026-12-29 (FL.A6.b): the columns above come from the unchanged raw rows with `a6.py report --rebill`. Until then the rejected
429 requests' round trips (all of the 1.34 s/task "harness" on manuk) were counted in the headline seconds.

- End to end with a fast model, manuk takes 3.90 s per task against 10.16 s for chrome-mcp, or 2.61x (bands do not overlap: 5.87 < 7.09), and 2.07x against Playwright MCP (8.07).
- With a fast model, Chrome is the bottleneck on its own arm: 51.09% of chrome-mcp's unthrottled wall time is browser time (4.93 s of browser vs 4.57 s of model per task). On manuk the browser takes 0.10 s per task.
- The infra row is one TLS-handshake timeout to Groq (chrome-mcp, form, rep 3). It is excluded, not scored as a fail.
- **The tail**: the 53.01% engine browser share and the 20.97 s p90 come from one run (`late`, rep 3). There the model called
  `wait_for text='idle' timeout=15` after its click had already replaced "idle", so the call waited out the full 15 s it had asked for
  (a6-turns.tsv: turn 4, browser_s 15.101). The engine was not slow; the model asked for a wait that could not succeed. This is the
  same shape as the earlier claude -p tail (median 6.8, mean 17.8).
- Including 429 waits, the free tier dominates every arm (31.9 / 37.5 / 129.5 s). Those numbers measure quota, not browsers.

## 2. Concurrency (N = 1, 5, 20 agents on one machine), 3 reps per cell, model latency replayed

Each agent replays its arm's median recorded trajectory from section 1. Every recorded tool call runs for real on a fresh server
per task, and each model call is replaced by a sleep of the recorded unthrottled Groq latency, so no quota is used and 20 agents are
not throttled. Each agent runs 3 tasks; pass means the expected token appeared in a tool result. All 702 replayed tasks passed.
Peak PSS is the whole arm's process tree (sampled every 0.25 s).

| arm | N=1 passed/min | N=5 | N=20 | N=20 / N=1 | peak PSS MB at N=20 |
|---|---|---|---|---|---|
| engine-proc-full | 16.12 [15.98-16.26] | 81.31 [81.28-81.32] | 323.44 [323.01-323.68] | 20.1x | 261 [261-261] |
| chrome-mcp | 6.93 [6.86-7.03] | 33.44 [33.40-33.44] | 127.50 [126.57-128.93] | 18.4x | 4503 [4494-4562] |
| pw-proc | 7.03 [6.99-7.06] | 35.09 [34.83-35.19] | 123.96 [28.51-129.26] | 17.6x | 4890 [4872-5019] |

- At N=20 manuk does 323.44 passed tasks/min against 127.50 for chrome-mcp (2.54x), with 261 MB of PSS against 4,503 MB (5.8% of it).
- pw-proc N=20 rep 2 (28.51/min, 126 s wall) ran while another project's 33 GB job held the host (avail 19.0 GB before the run;
  systemd-oomd killed five earlier invocations of this node in that window). Its other two reps are 123.96 and 129.26.
- Per-rep rows (with avail_gb_before and process count): `a6/a6-conc.tsv`.

## 3. Bars (FINISH-LINE.md row A6)

| bar | measured | verdict |
|---|---|---|
| browser share of wall time <= 10% with a fast model | engine 6.18% median, per-rep 4.10-53.01% | met on the median and in 2 of 3 reps; one rep fails because of the model-chosen 15 s wait_for |
| >= 3x Chrome-backed MCP end to end with a fast model | 2.61x (3.90 vs 10.16 s/task), 2.54x in passed tasks/min at N=20 | NOT MET |
| tasks/min scales near-linearly to N=20 | engine N=20/N=1 = 20.1x (323.44 / 16.12) | met |

Why 3x is not reached: on manuk the model is now 94% of each task (3.67 of 3.90 s) and the browser is 0.10 s. With the model's own
3.67 s as the floor, the ratio against chrome-mcp cannot exceed about 2.8x (10.16 / 3.67) at this model latency. Getting past it
needs fewer or faster model turns (FL.A7: fast drivers and cache-friendly observations), not a faster engine.

## 4. Mutation (the gate can go red)

`A6_MUTATE=sleep1` adds 1 s inside the tool-call path (timed as browser). Replay, engine-proc-full, N=1, 3 tasks:

    clean browser 0.80s / wall 11.22s = 7.1% ; mutated browser 13.66s / wall 24.07s = 56.8% ; rise 12.86s over 13 tool calls (need >= 10.4)

`python3 -I bench/conc/a6.py mutcheck a6/mutation/clean a6/mutation/sleep1` exits 0. The same check run against `clean clean`
exits 1. Raw data: `a6/mutation/{clean,sleep1}/`.

## Reproduce

    export MANUK_CHROME_PIN=145.0.7632.116
    python3 -I bench/conc/a6.py seq --reps 3 --out docs/sprint/fl/a6
    for n in 1 5 20; do for arm in engine-proc-full chrome-mcp pw-proc; do for rep in 1 2 3; do
      python3 -I bench/conc/a6.py conc --arm $arm --n $n --tasks-per 3 --rep $rep --out docs/sprint/fl/a6 --traj docs/sprint/fl/a6/a6-traj.jsonl
    done; done; done
    python3 -I bench/conc/a6.py report --rebill docs/sprint/fl/a6   # --rebill: these rows predate FL.A6.b
    python3 -I bench/conc/a6.py selftest

On this shared host, run the N=20 Chrome arms in their own scope (`systemd-run --user --scope --slice=backseat.slice -p MemoryMax=8G ...`) so an oomd kill takes the bench, not the agent.
