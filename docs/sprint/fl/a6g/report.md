| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 6 / 6 / 0 | 17.65 [15.23-20.07] | 23.60 [21.08-26.12] | 19.0 | 15.46 [13.04-17.89] | 12.54 | 3.44 | 2.19 | 0.00 | 0.314 / 0.048 | 22.30 [21.57-23.02] % | 5.5 |
| engine-proc-full | 6 / 6 / 0 | 11.44 [10.75-12.12] | 14.28 [13.40-15.16] | 11.6 | 9.25 [8.57-9.93] | 9.25 | 0.11 | 2.18 | 0.00 | 0.264 / 0.046 | 1.90 [1.74-2.06] % | 5.0 |
| pw-proc | 6 / 6 / 0 | 17.32 [16.76-17.87] | 18.26 [17.82-18.70] | 17.3 | 14.11 [13.27-14.96] | 11.98 | 1.56 | 3.05 | 0.00 | 1.309 / 0.136 | 9.50 [9.12-9.88] % | 7.0 |

ratio chrome-mcp / engine-proc-full, s/task unthrottled: 1.54x [1.26-1.87 per rep]

ratio chrome-mcp / pw-proc, s/task unthrottled: 1.02x [0.85-1.20 per rep]

ratio chrome-mcp / engine-proc-full, model+browser s/task: 1.67x [1.31-2.09 per rep]

ratio chrome-mcp / pw-proc, model+browser s/task: 1.10x [0.87-1.35 per rep]

| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |
|---|---|---|---|---|---|---|
