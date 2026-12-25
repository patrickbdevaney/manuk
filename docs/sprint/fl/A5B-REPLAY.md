# FL.A5.b — replay identity with a fresh profile per cycle

Command: `python3 -I bench/agent-tasks/full-browser/soak.py --flows 270 --fresh-profile-per-cycle --out docs/sprint/fl/a5b-flows.tsv --summary docs/sprint/fl/a5b-summary.json`
chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Binary `target/release/manuk-mcp` (built 21:03, after the last engine/ change).

## What changed
* `soak.py --fresh-profile-per-cycle`: at each cycle boundary (every 54 flows) the manuk-mcp process is stopped and a new one is
  started on a new empty profile and download dir. Flow definitions are untouched.
* Replay gate: every replay mismatch must name a served page of its flow that reads a clock or random value
  (`Math.random|Date.now|new Date|performance.now|getRandomValues`). Otherwise `replay_gate` is RED and the script exits 1.
* Control: `--mutate-random B01` draws B01's verdict from `random.random()` in cycles 2+ (a verdict that reads a random value).

## Result (clean run, 5 cycles x 54 flows = 270 flows, 5 processes)
| metric | value |
|---|---|
| cycle restarts (fresh process + profile) | 4 (5 processes total) |
| crashes / hangs / restarts | 0 / 0 / 0 |
| replay mismatches vs cycle 1 | **0** of 216 non-cycle-1 flow outcomes |
| B04 pass bit, cycles 1-5 | 1, 1, 1, 1, 1 (was 18 mismatches on the shared profile in the FL.A5 run) |
| replay_gate | PASS |
| functional pass (not the gate) | 62.96% |

## Control (the gate goes red)
`--mutate-random B01 --flows 270 --fresh-profile-per-cycle`: 3 mismatches (B01 in cycles 2, 3, 5), each with
`clock_random_pages: []` (B01's login pages read no clock or random value), so `replay_gate = RED`, exit 1.

## Caveats
* (Superseded by FL.A5.b.a, below.) The old attribution scan was a candidate list, not a causal proof. Many IMG-style pages use `Math.random()` only for a cache-busting
  `?r=` query, so a flow with such a page would be attributed even if its verdict does not read it. Filed as FL.A5.b.a.
* The RSS slope in `a5b-summary.json` is not used: the fit spans process restarts at each cycle boundary (a sawtooth), so it is not
  a leak measurement. The leak attribution is FL.A5.a / FL.A5.a.a; FL.A5.c runs the bands.

## FL.A5.b.a — counterfactual attribution (replaces the page scan)
A mismatch is attributed only if the server log the verdict reads is what changed: the verdict is re-evaluated on the mismatching
run's page text/downloads with cycle 1's log swapped in, and must (a) reproduce the observed verdict with the real log and
(b) equal cycle 1's verdict with the swapped log. A page that calls Math.random only for a `?r=` cache-buster, or a verdict
override that does not come from the log, is not attributed. Controls:
* `soak.py --selftest`: verdict reading a random value in the log -> attributed; verdict ignoring a differing `r=` -> not (exit 0 only if both).
* `--only B01,B04 --flows 8 --fresh-profile-per-cycle --mutate-random B01`: 1 mismatch (B01 cycle 4), `verdict_reads_log_change=false`,
  replay_gate RED, exit 1 (the old scan marked it attributed only when a page matched; the first counterfactual draft wrongly passed it
  until the observed-verdict condition (a) was added).
* Clean 270-flow run: 0 mismatches, replay_gate PASS.
