# FL.A5.d — model-driven slice of the 40-task suite on one manuk-mcp process tree

Gate (GRAPH.tsv): run_arm-style driving of 120 consecutive 40-task runs (Haiku driver, manuk arm) on one process tree;
crashes 0 and hangs 0; RSS slope reported; chrome_ver pinned; any crash or hang has a repro row.
chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Suite: suite-v1 (`verify.load(False)`, 40 tasks), suite_hash
69903c7d53b2856e5f993f8e510a32173584da3bfadd2b099693419bfd6d5f5e. Driver: `bench/agent-tasks/fl_a5d_run.py`; shim:
`bench/agent-tasks/zygote_shim.py`.

## Design: one process tree

`run_arm.py` starts a fresh `manuk-mcp` for every `claude -p` run, so it cannot test one tree by itself. FL.A5.d uses
the existing `manuk-mcp --zygote <socket>` pool (W4.E4): one pool root process, started once and kept alive. Each
claude run's MCP server is `zygote_shim.py`, which bridges stdio to the socket. Every session is a child forked by that
same root. The driver reuses `run_arm.one()` unchanged for the run and verification. Only the MCP config differs.

## Result (n=1 gate run, 120 runs x 40 tasks = 4,800 task runs)

| metric | value |
|---|---|
| task runs | 4,800 (120 runs, 40 tasks each, every run complete) |
| crashes | **0** |
| hangs (run exceeded the 300 s timeout) | **0** |
| MCP server status in every stream-json init | connected: 4,800 / 4,800 |
| pool root pid | one pid for all 4,800 runs (2702487); pool restarts 0 |
| leftover session processes after a run | 0 in every run |
| pool RSS (PSS of the root tree, sampled after each task) | 7.9 MB first, 5.9 MB last; least-squares slope **-0.01 MB per 100 task runs** |
| driver time / cost | 11.4 h driver time, about $7.48 (stream-json `total_cost_usd`) |
| info only, not the gate: pass | 4,758 / 4,800 (0.991); is_error 0 |

Pass rates are not a claim here (the gate is process health only). They are recorded in rows.tsv.

## What the RSS slope measures, and what it does not

The sample is taken after each claude run has exited and its session children have ended. It therefore measures the
persistent pool root and its tree, not the per-session Chrome/engine state during a task. The pool root stayed flat
over 4,800 task runs. Per-session RSS during a task is not measured here (see follow-up FL.A5.d.a).

## Crash detection, and its limit

A crash is counted when any of these holds: the shim sees the session socket close while claude still holds stdin
(`shim_state=EARLY_EOF`), the MCP server is not `connected` in the init event, or the pool root exits (and is restarted).
Hangs are counted when the run exceeds `--timeout` (run_arm kills it).

Limit: the shim writes `CLEAN` only if it sees the socket close after stdin EOF. In the real runs claude ends the MCP
server before that, so every normal row shows `shim_state=-`. That absence is not evidence of a crash by itself. The
detection that counts a crash is `EARLY_EOF`, and that path was proven live (below).

## Controls (the gate must be able to go red)

* **Crash control, current code** (`controls/crash/summary-current-code.json`): `--inject crash@1.2` on 3 tasks ->
  **1 crash** (task L02, shim `EARLY_EOF`), 0 hangs, 0 pool restarts, the other tasks event=ok.
  An earlier crash control (before the state-dir move, `controls/crash/summary.json`) also gave 1 crash.
* **Hang control** (`controls/hang/summary.json`): `--inject hang@1.2 --timeout 60` on 3 tasks -> **1 hang** (task L02),
  the SIGSTOPped session child counted as leftover and killed; 0 crashes.
* Repro rows: every crash and hang control event has a repro JSON in `controls/*/repro/`. The 4,800-run gate has no
  crash or hang, so `repro.tsv` is empty (header only).

## Files

* `docs/sprint/fl/a5d/rows.tsv` — 4,800 rows: run_arm COLS + idx, event, mcp_status, shim_state, timed_out,
  zygote_pid, zygote_rss_mb, leftover_procs.
* `docs/sprint/fl/a5d/summary.json` — cumulative summary (above).
* `docs/sprint/fl/a5d/repro.tsv` — crash/hang repro index (empty for the gate run).
* `docs/sprint/fl/a5d/controls/` — the two control runs.

## Follow-ups

* FL.A5.d.a — per-session RSS during a task, and a CLEAN marker, so that the slope is not only the pool root.
