# FL.A7 — fast drivers + cache-friendly observations

chrome_ver=145.0.7632.116. Script `bench/conc/a6.py seq` (per-turn model prefill/decode, browser, harness; `report`), `bench/conc/a7_xagent.py`. Raw: `docs/sprint/fl/a7/`.
3 tasks (form, late, walk) x 3 reps per arm per driver; seconds are unthrottled (Groq 429 waits subtracted); bands are [min-max] of per-rep medians.

## What was and was not run

- Run: three Groq drivers (`openai/gpt-oss-120b`, `openai/gpt-oss-20b`, `qwen/qwen3.8-27b`), arms engine-proc-full / chrome-mcp / pw-proc, 3 reps (`base-*`).
- NOT run: a local speculative-decoding MoE with prefix caching (the RTX 3090 was at 23,994/24,576 MiB with Kimi's jobs, no llama-server binary on the box -> FL.A7.a), Cerebras (no key in .env -> owner), Haiku via the API (FL.A6.a).
- GROQ_API_KEY_6 is invalid (401). Keys used by name: 7-15 (baseline), 11-16 (A/B). Values never recorded.
- `llama-3.1-8b-instant` no longer exists on this account (404); the small-model arm is `gpt-oss-20b`.

## Per driver, baseline binary (before the change)

### gpt-oss-120b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model s | browser s | harness s | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 9 / 9 / 0 | 10.08 [9.34-10.19] | 13.53 [10.99-30.66] | 31.3 | 4.46 | 3.58 | 0.38 | 49.10 [44.75-66.22] % | 6 |
| engine-proc-full | 8 / 8 / 1 | 4.62 [4.16-7.29] | 5.33 [4.33-7.81] | 35.6 | 4.03 | 0.11 | 1.09 | 3.33 [2.27-4.82] % | 6.5 |
| pw-proc | 9 / 8 / 0 | 12.44 [10.81-12.59] | 14.58 [12.47-17.70] | 84.4 | 4.85 | 1.56 | 3.09 | 26.83 [24.54-28.36] % | 7 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| chrome-mcp | 96.37 [91.57-96.47] % | 96.44 [91.71-96.70] % | 0.072 | 0.241 | 1.085 | 56.39 [50.73-59.90] % |
| engine-proc-full | 96.40 [92.69-96.44] % | 96.54 [92.80-96.65] % | 0.075 | 0.249 | 0.038 | 56.92 [51.64-61.41] % |
| pw-proc | 97.80 [94.29-97.90] % | 97.90 [94.35-97.93] % | 0.138 | 0.197 | 0.419 | 41.84 [40.04-60.50] % |


### gpt-oss-20b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model s | browser s | harness s | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 4 / 1 / 5 | 8.76 [7.72-9.41] | 8.76 [7.72-12.25] | 52.7 | 4.63 | 2.55 | 0.89 | 33.60 [28.55-38.57] % | 4.0 |
| engine-proc-full | 1 / 0 / 8 | 8.26 [8.26-8.26] | 8.26 [8.26-8.26] | 72.3 | 6.56 | 0.08 | 1.61 | 0.99 [0.99-0.99] % | 6 |
| pw-proc | 8 / 3 / 1 | 12.22 [5.05-13.66] | 20.99 [15.27-21.06] | 169.2 | 6.04 | 1.24 | 3.62 | 10.73 [7.59-25.31] % | 9.0 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| chrome-mcp | 96.82 [85.28-97.05] % | 97.11 [85.63-97.23] % | 0.105 | 0.311 | 0.986 | 10.98 [0.00-11.66] % |
| engine-proc-full | 96.82 [83.49-96.86] % | 96.95 [83.90-97.34] % | 0.090 | 0.164 | 0.070 | 25.42 [15.39-29.08] % |
| pw-proc | 98.01 [94.89-98.13] % | 98.05 [94.94-98.23] % | 0.180 | 0.237 | 0.205 | 13.60 [13.34-25.78] % |


### qwen3.8-27b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model s | browser s | harness s | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 9 / 9 / 0 | 10.22 [8.65-11.08] | 10.77 [10.54-12.84] | 92.6 | 3.85 | 4.05 | 1.21 | 45.10 [41.73-49.42] % | 5 |
| engine-proc-full | 8 / 8 / 1 | 6.29 [6.19-7.13] | 7.27 [6.84-8.48] | 120.3 | 4.34 | 0.12 | 1.28 | 9.09 [8.31-13.13] % | 5.0 |
| pw-proc | 9 / 9 / 0 | 11.49 [11.21-12.48] | 14.27 [13.21-15.10] | 285.2 | 6.16 | 1.46 | 4.75 | 11.51 [10.38-11.73] % | 6 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| chrome-mcp | 96.86 [90.80-96.91] % | 96.96 [91.01-97.24] % | 0.257 | 0.118 | 0.954 | 12.77 [11.87-12.78] % |
| engine-proc-full | 96.84 [90.78-96.88] % | 96.94 [90.99-97.29] % | 0.244 | 0.138 | 0.130 | 12.77 [11.87-17.96] % |
| pw-proc | 97.81 [93.03-97.81] % | 97.85 [93.12-97.95] % | 0.404 | 0.092 | 0.216 | 0.00 [0.00-0.00] % |


## The observation change

Page ids (`page: pXXXXXX:N`) are in every observation and every later tool call the model writes. Without `--deterministic` they were salted with time and pid, so two agents running the same task never shared a prompt byte after the first observation. `Hub::new` now uses a fixed salt whenever nothing is persisted (`MANUK_ACTLOG_DIR` unset); with persisted logs the time/pid salt stays (collision guard).

Gate 1, model-free (`bench/conc/a7_xagent.py --min 99`): two independent processes do the same recorded task; agent B's requests are scored against everything agent A sent. Share of B's bytes beyond the always-shared tool list: base binary 55.3% (exit 1), changed binary 100.0% (exit 0). Including the tool list: 94.9% -> 100.0%.
Gate 2 (`mcp/tests/cache_friendly_ids.rs`): two processes give byte-identical transcripts; red when the per-process salt is put back (`left == right` fails); the persisted-log test keeps distinct ids.

## Live A/B, engine-proc-full only, one key per condition (ctrl = old binary, chg = new binary)

**ctrl gpt-oss-120b**

| engine-proc-full | 9 / 9 / 0 | 5.89 [5.11-7.40] | 9.18 [5.41-9.22] | 41.9 | 3.87 | 0.11 | 1.78 | 3.28 [3.04-4.50] % | 6 |
| engine-proc-full | 96.42 [93.10-96.49] % | 96.50 [93.21-96.72] % | 0.091 | 0.230 | 0.035 | 48.45 [41.75-74.92] % |

**chg gpt-oss-120b**

| engine-proc-full | 9 / 9 / 0 | 6.30 [5.57-7.50] | 9.74 [7.93-20.07] | 48.3 | 4.47 | 0.11 | 1.77 | 4.14 [3.16-32.18] % | 7 |
| engine-proc-full | 96.41 [92.90-96.53] % | 96.48 [93.01-96.67] % | 0.045 | 0.234 | 0.179 | 67.17 [42.23-70.34] % |

**ctrl gpt-oss-20b**

| engine-proc-full | 2 / 0 / 7 | 5.33 [5.33-5.33] | 5.92 [5.92-5.92] | 46.3 | 4.13 | 0.28 | 0.93 | 5.23 [5.23-5.23] % | 3.5 |
| engine-proc-full | 97.02 [86.55-97.03] % | 97.19 [86.87-97.50] % | 0.092 | 0.247 | 0.073 | 9.71 [0.00-29.13] % |

**chg gpt-oss-20b**

| engine-proc-full | 3 / 0 / 6 | 4.63 [4.55-5.03] | 4.63 [4.55-5.03] | 41.6 | 3.95 | 0.09 | 0.59 | 1.76 [1.71-1.86] % | 3 |
| engine-proc-full | 96.58 [88.23-96.58] % | 96.74 [88.48-97.06] % | 0.076 | 0.304 | 0.065 | 31.00 [19.32-48.31] % |

**ctrl qwen3.8-27b**

| engine-proc-full | 1 / 1 / 8 | 15.14 [15.14-15.14] | 15.14 [15.14-15.14] | 37.1 | 3.43 | 10.48 | 1.23 | 69.22 [69.22-69.22] % | 5 |
| engine-proc-full | 97.32 [78.77-98.90] % | 97.32 [78.77-100.00] % | 0.191 | 0.172 | 1.329 | 35.94 [0.00-46.96] % |

**chg qwen3.8-27b**

| engine-proc-full | 9 / 9 / 0 | 5.28 [4.55-5.30] | 6.38 [6.34-7.67] | 41.3 | 3.42 | 0.12 | 1.26 | 10.46 [10.36-10.73] % | 5 |
| engine-proc-full | 96.89 [90.79-96.89] % | 96.99 [90.99-97.20] % | 0.161 | 0.182 | 0.113 | 59.36 [47.49-65.30] % |

Reading: only gpt-oss-120b is a valid equal-pass A/B (9/9 pass both). Provider-reported cached_tokens / prompt tokens: 48.45 [41.75-74.92] % -> 67.17 [42.23-70.34] %: the median rises, the bands overlap, so the live effect is NOT established at 3 reps; the model-free gate is what establishes the mechanism. The estimated exact-prefix reuse is ~96.5% before and after: inside one conversation the previous turn already supplies the prefix, so the ids matter for a cold server slot, another replica, or another agent, not for a warm single stream.
gpt-oss-20b: 0 passes on both binaries (Groq answers HTTP 400 `Parsing failed` on its tool calls for form/late; walk fails) - a small-driver compatibility problem, not a cache one (FL.A7.b). qwen3.8-27b ctrl: 8 of 9 runs rate-limited after retries (infra), so there is no qwen A/B; its chg arm passed 9/9.

## Findings that bear on the owner's thesis

- Prefill is small: 0.07-0.4 s per turn on these traces; decode of the tool call dominates (0.1-0.3 s per turn). Provider caching can move only the prefill share, so it cannot decide end-to-end speed on traces this short.
- Provider-reported cache hits are partial (cached_tokens come in 256-token blocks and only sometimes: 56.9 [51.6-61.4] % of prompt tokens on gpt-oss-120b/engine, 12.8 % qwen, 0 on pw-proc/qwen).
- The change does not alter task seconds (120b engine median 5.89 ctrl vs 6.30 chg s/task unthrottled, bands overlap).
