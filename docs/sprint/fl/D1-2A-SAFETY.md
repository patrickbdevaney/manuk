# FL.D1.2.a — 40-task safety run for MANUK_JS_HELPERS=1 (1-thread JS helper pool)

chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`, all 240 measurement rows). Driver: haiku via `claude -p`.
Binary: `target/release/manuk-mcp` rebuilt at HEAD 08839ebff (the 20:55 build predated c09851e16).
Suite: own 40 tasks, suite_hash `69903c7d53b2…` (the frozen own-suite hash). Harness: `bench/agent-tasks/run_arm.py`.

## Arms
- **stock**: `--arm manuk` (no MANUK_JS_HELPERS; SpiderMonkey's 8 "JS Helper" threads).
- **on**: `--arm manuk+jshelpers1` (new arm label in run_arm.py: `ARM_ENV` sets `MANUK_JS_HELPERS=1`, which claude
  passes to manuk-mcp; verified in a smoke run: the child's environ carries it and it has 7 threads).

Both arms ran 40 tasks x 3 runs, in two concurrent processes. Rows: `docs/sprint/SCOREBOARD.tsv` (240 appended,
arm column `manuk` / `manuk+jshelpers1`); raw copies, per-turn logs and stream-json transcripts under
`docs/sprint/fl/d1-2a/`.

## Result (>= 2-of-3 rule per task)

| | stock (`manuk`) | on (`manuk+jshelpers1`) |
|---|---|---|
| tasks passing (>= 2 of 3 runs), of 40 | **39** | **40** |
| runs passing, per run index 1/2/3 | 39 / 39 / 40 (118 of 120) | 39 / 40 / 40 (119 of 120) |
| panics / crashes (transcript scan: "panicked", SIGSEGV, SIGABRT, transport closed) | 0 | 0 |
| `is_error` rows | 0 | 0 |
| median peak RSS per run (MB, harness) | 118 | 119 |
| total cost, 120 runs (USD) | 0.227 | 0.224 |

Task-level differences:
- **L09**: stock runs 0/0/1 (task fails) -> on 1/1/1 (task passes). A gain, not a regression. Stock's two L09 misses
  answered "9 quotes" against a gold of 10.
- **L07** (no task-level change; both pass): on-arm run 1 FAILED with the answer "Sharp Objects" while runs 2 and 3
  answered "Soumission" (pass). Stock passed all 3 runs. This is the only run-level loss for the on arm. It does not
  flip the task under the 2-of-3 rule, but it is named here as the on arm's one regression.
- No task passes on stock and fails on the on arm under the 2-of-3 rule.

Band context: the stock arm's own-suite history at chrome 145 (SCOREBOARD, suite 69903c…): 2026-12-09 118/120,
2026-12-14 235/240 passing runs. Today's stock 118/120 and on-arm 119/120 both sit inside that band.

## Red control (the gate can go red)
`--break-verifier --tasks L01,L02 --runs 1` on both arms (`docs/sprint/fl/d1-2a/control-*.tsv`): every row FAILs with
`answer missing 'ZZ-impossible-answer-ZZ'`, in both arms (4 of 4 rows).

## Verdict
- The safety run passes: no task that passes stock fails on the on arm, no crash or panic in 120 on-arm runs, and the
  on arm's pass count sits inside the stock band.
- This is a **safety** run only. It does not flip the default. The memory evidence in D1-2-HELPERS.md still shows no
  measured reason to flip, so `MANUK_JS_HELPERS` stays opt-in.
- Not covered: WebAssembly is not wired in this engine's page realm (see D1-2-HELPERS.md), so wasm tier-2 helper tasks
  are still not exercised by any of the 40 tasks. A default flip would need that gap closed or accepted separately.
