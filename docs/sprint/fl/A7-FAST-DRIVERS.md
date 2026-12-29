# FL.A7 — fast drivers + cache-friendly observations

chrome_ver=145.0.7632.116. Script `bench/conc/a6.py seq` (per-turn model prefill/decode, browser, harness; `report`), `bench/conc/a7_xagent.py`. Raw: `docs/sprint/fl/a7/`.
3 tasks (form, late, walk) x 3 reps per arm per driver; seconds are unthrottled (Groq 429 rejected round trips and waits subtracted); bands are [min-max] of per-rep medians.

Re-scored 2026-12-29 (FL.A6.b) from the same raw rows with `a6.py report --rebill`: the rejected 429 requests' round trips, previously counted as harness, are now throttle. The raw files are unchanged.

## What was and was not run

- Run: three Groq drivers (`openai/gpt-oss-120b`, `openai/gpt-oss-20b`, `qwen/qwen3.8-27b`), arms engine-proc-full / chrome-mcp / pw-proc, 3 reps (`base-*`).
- NOT run: a local speculative-decoding MoE with prefix caching (the RTX 3090 was at 23,994/24,576 MiB with Kimi's jobs, no llama-server binary on the box -> FL.A7.a), Cerebras (no key in .env -> owner), Haiku via the API (FL.A6.a).
- GROQ_API_KEY_6 is invalid (401). Keys used by name: 7-15 (baseline), 11-16 (A/B). Values never recorded.
- `llama-3.1-8b-instant` no longer exists on this account (404); the small-model arm is `gpt-oss-20b`.

## Per driver, baseline binary (before the change)

### gpt-oss-120b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 9 / 9 / 0 | 8.06 [8.00-9.98] | 12.32 [10.99-30.44] | 31.3 | 8.04 [7.96-9.93] | 4.46 | 3.58 | 0.07 | 11.22 | 0.031 / 0.010 | 51.66 [51.00-68.50] % | 6 |
| engine-proc-full | 8 / 8 / 1 | 4.25 [3.14-5.09] | 4.51 [3.41-6.17] | 35.6 | 4.21 [3.12-5.06] | 4.03 | 0.11 | 0.03 | 32.03 | 0.028 / 0.005 | 4.13 [3.01-5.85] % | 6.5 |
| pw-proc | 9 / 8 / 0 | 8.20 [7.93-11.15] | 11.84 [10.48-13.58] | 84.4 | 7.73 [7.45-10.67] | 4.85 | 1.56 | 0.48 | 73.95 | 0.037 / 0.003 | 34.45 [30.71-36.44] % | 7 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| chrome-mcp | 96.37 [91.57-96.47] % | 96.44 [91.71-96.70] % | 0.072 | 0.241 | 1.085 | 56.39 [50.73-59.90] % |
| engine-proc-full | 96.40 [92.69-96.44] % | 96.54 [92.80-96.65] % | 0.075 | 0.249 | 0.038 | 56.92 [51.64-61.41] % |
| pw-proc | 97.80 [94.29-97.90] % | 97.90 [94.35-97.93] % | 0.138 | 0.197 | 0.419 | 41.84 [40.04-60.50] % |


### gpt-oss-20b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 4 / 1 / 5 | 7.47 [7.29-8.03] | 7.47 [7.29-9.48] | 52.7 | 7.45 [7.25-8.00] | 4.63 | 2.55 | 0.03 | 45.37 | 0.019 / 0.004 | 35.60 [33.50-45.22] % | 4.0 |
| engine-proc-full | 1 / 0 / 8 | 6.66 [6.66-6.66] | 6.66 [6.66-6.66] | 72.3 | 6.64 [6.64-6.64] | 6.56 | 0.08 | 0.01 | 65.60 | 0.021 / 0.004 | 1.23 [1.23-1.23] % | 6 |
| pw-proc | 8 / 3 / 1 | 8.02 [4.32-9.92] | 15.35 [11.65-16.64] | 169.2 | 7.55 [3.79-9.42] | 6.04 | 1.24 | 0.48 | 161.40 | 0.069 / 0.002 | 14.84 [10.45-30.83] % | 9.0 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| chrome-mcp | 96.82 [85.28-97.05] % | 97.11 [85.63-97.23] % | 0.105 | 0.311 | 0.986 | 10.98 [0.00-11.66] % |
| engine-proc-full | 96.82 [83.49-96.86] % | 96.95 [83.90-97.34] % | 0.090 | 0.164 | 0.070 | 25.42 [15.39-29.08] % |
| pw-proc | 98.01 [94.89-98.13] % | 98.05 [94.94-98.23] % | 0.180 | 0.237 | 0.205 | 13.60 [13.34-25.78] % |


### qwen3.8-27b

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 9 / 9 / 0 | 8.97 [7.72-10.14] | 10.49 [10.09-11.61] | 92.6 | 8.96 [7.69-10.12] | 3.85 | 4.05 | 0.02 | 85.19 | 0.025 / 0.003 | 49.91 [46.54-54.26] % | 5 |
| engine-proc-full | 8 / 8 / 1 | 4.78 [4.73-5.33] | 6.14 [5.45-7.78] | 120.3 | 4.76 [4.72-5.32] | 4.34 | 0.12 | 0.01 | 115.13 | 0.002 / 0.000 | 11.36 [10.08-17.18] % | 5.0 |
| pw-proc | 9 / 9 / 0 | 8.00 [7.58-8.07] | 9.82 [8.70-10.16] | 285.2 | 7.51 [7.09-7.60] | 6.16 | 1.46 | 0.49 | 278.27 | 0.022 / 0.000 | 17.16 [15.41-17.18] % | 6 |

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

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 9 / 9 / 0 | 3.98 [3.76-5.19] | 6.14 [4.02-7.21] | 41.9 | 3.97 [3.73-5.17] | 3.87 | 0.11 | 0.02 | 38.14 | 0.021 / 0.001 | 4.56 [4.35-6.00] % | 6 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 96.42 [93.10-96.49] % | 96.50 [93.21-96.72] % | 0.091 | 0.230 | 0.035 | 48.45 [41.75-74.92] % |

**chg gpt-oss-120b**

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 9 / 9 / 0 | 4.56 [4.13-5.38] | 7.99 [5.10-17.16] | 48.3 | 4.55 [4.08-5.37] | 4.47 | 0.11 | 0.02 | 44.26 | 0.015 / 0.001 | 5.97 [4.15-41.16] % | 7 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 96.41 [92.90-96.53] % | 96.48 [93.01-96.67] % | 0.045 | 0.234 | 0.179 | 67.17 [42.23-70.34] % |

**ctrl gpt-oss-20b**

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 2 / 0 / 7 | 4.43 [4.43-4.43] | 5.07 [5.07-5.07] | 46.3 | 4.41 [4.41-4.41] | 4.13 | 0.28 | 0.02 | 41.90 | 0.020 / 0.003 | 6.30 [6.30-6.30] % | 3.5 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 97.02 [86.55-97.03] % | 97.19 [86.87-97.50] % | 0.092 | 0.247 | 0.073 | 9.71 [0.00-29.13] % |

**chg gpt-oss-20b**

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 3 / 0 / 6 | 4.05 [3.82-4.09] | 4.05 [3.82-4.09] | 41.6 | 4.04 [3.81-4.07] | 3.95 | 0.09 | 0.01 | 37.58 | 0.020 / 0.002 | 2.13 [1.96-2.25] % | 3 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 96.58 [88.23-96.58] % | 96.74 [88.48-97.06] % | 0.076 | 0.304 | 0.065 | 31.00 [19.32-48.31] % |

**ctrl qwen3.8-27b**

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 1 / 1 / 8 | 13.92 [13.92-13.92] | 13.92 [13.92-13.92] | 37.1 | 13.91 [13.91-13.91] | 3.43 | 10.48 | 0.02 | 23.22 | 0.003 / 0.001 | 75.27 [75.27-75.27] % | 5 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 97.32 [78.77-98.90] % | 97.32 [78.77-100.00] % | 0.191 | 0.172 | 1.329 | 35.94 [0.00-46.96] % |

**chg qwen3.8-27b**

| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 9 / 9 / 0 | 3.54 [3.39-4.07] | 5.01 [4.59-6.04] | 41.3 | 3.53 [3.36-4.05] | 3.42 | 0.12 | 0.02 | 37.98 | 0.024 / 0.002 | 13.99 [13.08-14.93] % | 5 |

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
| engine-proc-full | 96.89 [90.79-96.89] % | 96.99 [90.99-97.20] % | 0.161 | 0.182 | 0.113 | 59.36 [47.49-65.30] % |

Reading: only gpt-oss-120b is a valid equal-pass A/B (9/9 pass both). Provider-reported cached_tokens / prompt tokens: 48.45 [41.75-74.92] % -> 67.17 [42.23-70.34] %: the median rises, the bands overlap, so the live effect is NOT established at 3 reps; the model-free gate is what establishes the mechanism. The estimated exact-prefix reuse is ~96.5% before and after: inside one conversation the previous turn already supplies the prefix, so the ids matter for a cold server slot, another replica, or another agent, not for a warm single stream.
gpt-oss-20b: 0 passes on both binaries (Groq answers HTTP 400 `Parsing failed` on its tool calls for form/late; walk fails) - a small-driver compatibility problem, not a cache one (FL.A7.b). qwen3.8-27b ctrl: 8 of 9 runs rate-limited after retries (infra), so there is no qwen A/B; its chg arm passed 9/9.

## Findings that bear on the owner's thesis

- Prefill is small: 0.07-0.4 s per turn on these traces; decode of the tool call dominates (0.1-0.3 s per turn). Provider caching can move only the prefill share, so it cannot decide end-to-end speed on traces this short.
- Provider-reported cache hits are partial (cached_tokens come in 256-token blocks and only sometimes: 56.9 [51.6-61.4] % of prompt tokens on gpt-oss-120b/engine, 12.8 % qwen, 0 on pw-proc/qwen).
- The change does not alter task seconds (120b engine median 3.98 ctrl vs 4.56 chg s/task unthrottled, bands overlap).
