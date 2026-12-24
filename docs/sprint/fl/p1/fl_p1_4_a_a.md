# FL.P1.4.a.a — the 0.42 ms loopback fetch, split into sub-stages (chrome_ver = 145.0.7632.116)

Command (engine backend, confinement ON, the production config):
`MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/conc/w7_p1ba_attrib.py 3 200` — 3 runs x 200 timed tiny-page navigates
(distinct URLs, 5 untimed warm-ups per run). Raw rows: `fl_p1_4_a_a_attrib.tsv`.

## p50 per sub-stage, µs (median over the 200 navigates of each run)

| stage | what it times (contiguous, see `DocStages` in engine/net/src/lib.rs) | run 1 | run 2 | run 3 |
|---|---|---:|---:|---:|
| fetch_scratch | `set_top_level_document` + scratch dir | 2.0 | 2.0 | 2.0 |
| fetch_pre_send | outer glue + `send_raw`'s pre-send checks (scope, taint, ledger, headers, Web Bot Auth sign) + cookie read/store | 9.0 | 9.0 | 9.0 |
| fetch_connect | DNS+TCP+TLS of a NEW connection (task-local clock in `TimedConnector`; 0 when pooled) | 236.5 | 243.0 | 241.0 |
| fetch_ttfb | request handed to hyper → response head, connect excluded (includes the Python server's response time) | 165.5 | 179.5 | 169.0 |
| fetch_body | response head → last body byte | 43.0 | 44.0 | 43.0 |
| fetch_post | head→body glue + `http_cache::put` + replay record | 5.0 | 5.0 | 5.0 |
| fetch_decode | `decoded_text_named` | 1.0 | 1.0 | 1.0 |
| fetch_join_wait | the join's overhang past the fetch branch (prewarm + poll) | 0.0 | 0.0 | 0.0 |
| **sum of stages** | | 462.0 | 483.5 | 470.0 |
| **fetch_join_total** | | 460.5 | 482.0 | 470.5 |
| **sum gap** | must be <= 50 µs | **1.5 PASS** | **1.5 PASS** | **0.5 PASS** |

Per-call residual (|join_total − sum| per navigate, p50): 1.0 / 2.0 / 1.0 µs.

Runs ran on a loaded box (load avg ~9, memory PSI some avg10 ~8%); absolute values are those of this run, not a benchmark claim.
This is attribution, not a speed claim: no SCOREBOARD row, no "faster" claim.

## Gate evidence

- **Sum check**: all three runs PASS (table above).
- **Red case**: `--mutate=fetch_connect` drops the connect stage from the sum:
  gap 254.0 µs, `FAIL`, exit 1 (`fl_p1_4_a_a_mutant_connect.tsv`).
- **Trace**: `--net-trace` runs manuk-mcp with `--no-confine` and `MANUK_NET_TRACE=<file>` (landlock denied the file under confinement, see FL.P1.4.a):
  205 `connect`, 205 `req`, 205 `body` lines for 205 navigates, `net_trace_check PASS` (`fl_p1_4_a_a_net_trace.tsv`).
  Tracing perturbs the client wall (4 ms here, against ~1.3 ms untraced), so trace runs are not used for the table; the old wall-vs-named check is INFO in that mode.

## What the split says

- The engine-side stages are small: pre-send 9 µs, body 43 µs, post 5 µs, scratch+decode 3 µs. Together under 60 µs of ~470 µs.
- The two large stages are the connect (~240 µs) and the ttfb (~170 µs). The bench server answers HTTP/1.0 and closes every response, so every navigate pays a fresh connect;
  the ttfb includes that server's own response time. Neither is an engine lever as the bench is written.
- `fetch_connect` is larger than loopback TCP usually costs. It includes DNS through `GuardResolver` and the hyper connection setup, not separated here.
  That split is the follow-up FL.P1.4.a.a.a, not a claim made in this node.
- FL.P1.4.a stays BLOCKED: no engine stage above 10 µs was found on this path; the gate for a cut (>= 0.2 ms fall, arm off) is unchanged and unmet.
