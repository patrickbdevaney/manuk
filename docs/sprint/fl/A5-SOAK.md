# FL.A5 — reliability soak (finish-line row A5)

Command: `python3 -I bench/agent-tasks/full-browser/soak.py --flows 1000` (defaults write `docs/sprint/fl/a5-flows.tsv` and
`docs/sprint/fl/a5-summary.json`). chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Binary: `target/release/manuk-mcp` rebuilt
at HEAD (engine/ last changed 06:42, binary built after that).

## What was run
* **One manuk-mcp process tree** (one profile, one download dir, engine backend) served all 1,000 flows, 19 cycles.
* Flows: the 60 A1 full-browser flows minus the 6 that restart the browser (A01-A06). A restart needs a second process, so it
  cannot be inside a one-process soak. Flow i = `flows[i % 54]`.
* **Not included: the 40-task suite.** It is driven by a model against live sites; its outcomes cannot be reproduced cheaply
  or deterministically enough to count crashes against. The soak is therefore model-free and local. This is a gap, not a
  substitute: see FL.A5.d.

## Result (one run, n=1)
| metric | value |
|---|---|
| flows | 1000 (19 cycles of 54) |
| crashes (manuk-mcp exited) | **0** |
| hangs (a step > 60 s) | **0** |
| restarts | 0 |
| RSS of the process tree, first flow → last flow | 37.5 MB → 84.5 MB (flow 900; last 87.9 MB) |
| RSS slope, least squares | **+5.04 MB per 100 flows**, no plateau |
| fds | 10 → 10 |
| threads | 15 → 17 (16 at most flows, 17 from ~flow 500) |
| functional pass (shared profile, all cycles) | 59.1% |
| cycle 1 pass vs A1 run 1 (same 54 flows, fresh profile per flow) | 33/54 vs 34/54; one disagreement (J05) |
| replay: pass bit identical to cycle 1 | 982 of 1000; **all 18 mismatches are flow B04** |
| step time, max | 3.6 s |

### Why B04 "mismatches" (not an engine nondeterminism)
B04 logs in at `/private` and expects a login form. In cycle 1 the shared profile holds no session, so the form appears and the
flow passes. Once an earlier flow in the same profile has logged in, `/private` is already signed in, the `User` field is
absent, and the step fails. The outcome changes because the profile carries state between flows, which is the point of
the soak, not because of a crash or a wrong render. Every other flow gives the same verdict in every cycle.

## Controls (the gate can go red)
* `--inject crash@5` on 12 flows: **crashes 1**, restarts 1 (SIGKILL before flow 5 is counted, the run continues).
* `--inject hang@5 --call-timeout 5` on 12 flows: **hangs 1** (SIGSTOP; flow B07 reported `step exceeded 5.0s`), restarts 1.
Both are in /tmp; the counts are what the detector reports, not what the soak happens to see on a healthy run.

## Verdict against the FL.A5 bar (`docs/research/FINISH-LINE.md`: 0 crashes/hangs in 1,000 consecutive flows; replay 100% identical)
* **0 crashes / 0 hangs in 1,000 flows: met** on this build, one run. Not a 3-run band yet (FL.A5.c).
* **Replay 100% identical: not met as written.** 982/1000 identical; the 18 misses are one flow whose outcome depends on the
  shared profile. Under a fresh profile per flow the number would be expected to be 100%, but that is an untested claim until
  FL.A5.b measures it.
* **RSS: grows about 5 MB per 100 flows** (0.05 MB per flow) with no plateau over 1,000 flows. Not a crash, but a per-flow
  leak signal. The sign matches the per-navigation retention recorded in W7.P1.a.a and W7.P1.a.a.a (`docs/sprint/GRAPH.tsv`), but the
  size differs: those rows measured 0.0158 MB per navigation, here it is ~0.05 MB per flow. Not yet attributed: FL.A5.a.

## Follow-up rows (opened in GRAPH.tsv)
* FL.A5.a — attribute the RSS slope (smaps by mapping at flows 100/500/1000) and name the holder.
* FL.A5.b — replay identity with a clean profile per cycle, to separate harness state from engine nondeterminism.
* FL.A5.c — three full 1,000-flow runs, for an RSS slope band and crash/hang counts with bands.
* FL.A5.d — a model-driven slice of the 40-task suite on one process tree (crashes/hangs counted, not verdicts).
