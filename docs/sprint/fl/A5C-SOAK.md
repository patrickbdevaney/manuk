# FL.A5.c — three 1,000-flow soak runs at one HEAD

Command (each run): `systemd-run --user --scope --slice=backseat.slice -p MemoryMax=8G -- python3 -I bench/agent-tasks/full-browser/soak.py --flows 1000 --out docs/sprint/fl/a5c-runN-flows.tsv --summary docs/sprint/fl/a5c-runN-summary.json`
with `MANUK_CHROME_PIN=145.0.7632.116` (chrome_ver=145.0.7632.116 on every row).
HEAD: 0fb9deabb. `target/release/manuk-mcp` built 21:03, after the last change to crates/ or engine/ (FL.A5.a leak cut
7e744000d landed 00:45). soak.py unchanged across the three runs.

## Gate result

| metric (per run) | run 1 | run 2 | run 3 | band |
|---|---|---|---|---|
| crashes | 0 | 0 | 0 | **0 in each run: met** |
| hangs | 0 | 0 | 0 | **0 in each run: met** |
| restarts | 0 | 0 | 0 | |
| RSS slope, MB per 100 flows | -0.262 | +0.706 | +1.061 | **mean +0.50 [-0.26 to +1.06]** |
| RSS first -> last, MB | 33.9 -> 41.5 | 30.2 -> 43.1 | 32.1 -> 49.0 | |
| threads first -> last | 13 -> 16 | 13 -> 16 | 13 -> 16 | |
| fds first -> last | 10 -> 10 | 10 -> 10 | 10 -> 10 | |
| functional pass rate (shared profile) | 60.9% | 60.9% | 60.9% | |
| replay mismatches vs cycle 1 | 18 | 18 | 18 | all B04 (shared-profile login state) |
| replay gate (as written in soak.py) | RED | RED | RED | not the FL.A5.c gate; see below |
| wall, s | 1125.9 | 1125.0 | 1125.9 | |

Flows: 1000 per run (19 cycles of 54 non-restart A1 flows), one manuk-mcp process tree per run.

**Slope band:** mean +0.50 MB per 100 flows, range -0.26 to +1.06 over three runs. It sits near the FL.A5.a
post-cut band (0.53-0.56, `docs/sprint/fl/A5A-ATTRIBUTION.md`). The n=1 value of +5.04 in `A5-SOAK.md` was measured
before the leak cut (7e744000d), so it is not a contradiction. Three runs cannot separate run-to-run noise from a
small slope: run 1 is negative, run 3 is +1.06 (49.0 MB at the end). Report the band, not a single number.

**Replay gate RED in all three runs, not a crash or hang.** `soak.py` exits 1 when a replay mismatch names no page that
reads a clock or random value. All 18 mismatches per run are flow B04, which logs in at `/private` and depends on
state the shared profile carries between flows. This is the same finding as FL.A5 n=1, and FL.A5.b showed it goes
away with a fresh profile per cycle (0 mismatches over 270 flows). The FL.A5.c gate does not include replay, so it is
not a failure of this node. The run loop continued past the exit codes.

## Red controls (the gate can go red, at this HEAD)

* `--flows 12 --inject crash@5` -> crashes 1, restarts 1 (`docs/sprint/fl/a5c-ctrl-crash.json`)
* `--flows 12 --inject hang@5 --call-timeout 5` -> hangs 1, restarts 1 (`docs/sprint/fl/a5c-ctrl-hang.json`)

## Repro rows

No crash and no hang occurred in any run, so no repro row is required. (The gate's "any crash or hang has a repro row"
is vacuously met.)

## Scope and limits

* Model-free A1 flows only. The 40-task suite is not in the soak (FL.A5.d, TODO).
* Three runs. The slope band is three samples, not a confidence interval.
* Shared profile per run, so the replay numbers are not an engine-nondeterminism claim (see FL.A5.b).
