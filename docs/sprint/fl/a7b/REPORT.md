# FL.A7.b: gpt-oss-20b as the small driver (Groq HTTP 400 "Parsing failed")

chrome_ver=145.0.7632.116 · model openai/gpt-oss-20b · arm engine-proc-full · 3 reps x 3 tasks (seq, N=1)

## Cause

The 400 is not a tool-schema defect. It depends on the reasoning effort the provider uses by default (medium):

- Replayed failing history (the `late` task, turn 3), 4 trials each (`probe/effort.out`):
  - `reasoning_effort=low`: 4/4 valid tool call (`wait_for`)
  - `reasoning_effort=medium` (provider default): 4/4 HTTP 400 `output_parse_failed`, `failed_generation` empty
  - `reasoning_effort=high`: 4/4 empty output (no content, no tool call)
- Schema edits did not fix it (8/8 HTTP 400 each, `probe/trials1.out`): `fill_form` value `{}` replaced by a string; `act.at` and `act.steps` object items given properties; empty `required: []` arrays removed and descriptions cut to 120 chars (`cleaned`); descriptions blanked (`nodesc_fill`). Enums were kept.
- Tool count alone did not decide it either: each half of the 26-tool list (13 tools) passed, and dropping any one tool gave mixed results (`probe/`, 1 trial each, not repeated).

## Change (bench driver only)

`bench/conc/a6.py` gets an opt-in `A6_REASONING_EFFORT` (sent as `reasoning_effort`). Unset keeps the old request body, so the existing rows stay comparable. The setting applies identically to every arm of a run. Each run writes `driver.json` (model, reasoning_effort, chrome_ver).

## Gate: engine-proc-full, gpt-oss-20b, reasoning_effort=low

Command: `A6_MODEL=openai/gpt-oss-20b A6_REASONING_EFFORT=low a6.py seq --arms engine-proc-full --reps 3`

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model s | browser s | harness s | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 9 / 9 / 0 | 3.87 [3.47-5.40] | 9.62 [3.97-132.20] | 3.9 | 3.42 | 0.13 | 0.13 | 7.12 [4.03-34.94] % | 6 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 96.30 [90.91-96.58] % | 96.55 [91.08-96.64] % | 0.071 | 0.045 | 0.233 | 70.25 [0.00-72.15] % |

Per-run outcomes: 9 pass, 0 fail, 0 infra (`engine-gpt-oss-20b-low/a6-runs.tsv`). Gate `>= 7/9 with infra 0`: **met (9/9)**.

## Red control: same arm, provider-default effort, 1 rep

Command: `A6_MODEL=openai/gpt-oss-20b a6.py seq --arms engine-proc-full --reps 1` (reasoning effort unset)

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model s | browser s | harness s | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 1 / 0 / 2 | 8.85 [8.85-8.85] | 8.85 [8.85-8.85] | 63.8 | 6.70 | 0.47 | 1.68 | 5.33 [5.33-5.33] % | 7 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 90.91 [90.91-90.91] % | 90.91 [90.91-90.91] % | 0.077 | 0.327 | 0.044 | 53.07 [53.07-53.07] % |

Per-task: form infra (HTTP 400), walk infra (HTTP 400), late fail. The control is red, so the gate can go red. Earlier default-effort rows for the same arm (`docs/sprint/fl/a7/base-gpt-oss-20b`, 3 reps) had 0 pass and 8 infra of 9 (`ok 1 / pass 0 / infra 8`).

## Not established here

- Only the engine arm was run under `low`. The chrome-mcp and pw-proc arms on gpt-oss-20b at `low` are a follow-up row (FL.A7.b.a).
- The headline medians exclude 429 waits (`throttle_s`), as in every A6 report; the wall time including waits is in the `incl. 429 waits` column.
- `high` returns empty output, so `low` is the only tested setting that passes.
