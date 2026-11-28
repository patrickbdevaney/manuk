# AGENT-SCORECARD (W7.A0 baseline)

Track A. chrome_ver = 145.0.7632.116 on every row (`MANUK_CHROME_PIN`). Bar written first: `docs/sprint/w7/AGENT-BAR.md`
(commit 884881d5, before any row below existed). Machine: shared dev host, load average 14–35 during runs (recorded per
row as `host_load1` in the raw TSVs; numbers are comparable within this table, not across hosts). Raw data:
`docs/sprint/w7/a0/{grid.tsv,lp.tsv,determinism.log,tasks.md}`. Commit under test for the scripted rows: 884881d5 (binaries as built at that time).

Arms: **engine** = `manuk-mcp --backend engine` (`engine-proc-full`, and `engine-fork` = zygote fork); **cdp-layer** = `manuk-mcp --backend chrome`
(`chrome-mcp`, the current agent default); **playwright** = Playwright MCP + the same Chrome (`pw-proc`, context only);
**Lightpanda** = pinned release `1.0.6` (`lightpanda-x86_64-linux`, sha256 `a9bff4c0b8498433cd16d8165a5e5b47181e5690d4c8e1f011d601f1f2e8a467`), driven through its own `mcp` stdio server by `bench/conc/w7_lp_arm.py`
(same fixture site, same 8 traces, same harness, same 8 GB cage). Lightpanda has no layout: it is scored only on what these traces ask
(navigate / read the a11y tree / click / fill by accessible name); every layout-dependent row is **n/a**.

## 1. Scripted axes (no model): 3 runs, mean [min–max]

Traces: form, late (fetch+timer), walk, heavy (1500 rows), rfc/w3c/mdn (frozen real pages), iso (per-agent storage isolation). N agents run all 8 concurrently.

| arm | N | runs | success | p50 ms/call | p95 ms/call | cold first-call p50 ms | ok traces/min | peak PSS MB | PSS MB per agent | chrome_ver |
|---|---|---|---|---|---|---|---|---|---|---|
| chrome-mcp | 1 | 3 | 1.00 [1.00-1.00] | 1067.5 [1055.2-1076.7] | 2960.2 [2585.7-3312.0] | 17.3 [7.9-34.3] | 14.1 [13.3-14.7] | 663.6 [660.5-665.5] | 663.6 [660.5-665.5] | 145.0.7632.116 |
| engine-fork | 1 | 3 | 1.00 [1.00-1.00] | 43.7 [37.1-47.0] | 764.6 [701.4-876.6] | 38.1 [9.3-93.9] | 76.6 [75.0-78.6] | 137.7 [136.5-139.1] | 137.7 [136.5-139.1] | 145.0.7632.116 |
| engine-proc-full | 1 | 3 | 1.00 [1.00-1.00] | 40.2 [37.8-42.8] | 657.0 [558.9-722.8] | 16.8 [13.4-20.9] | 81.1 [78.0-85.8] | 137.3 [136.4-138.0] | 137.3 [136.4-138.0] | 145.0.7632.116 |
| lightpanda-mcp | 1 | 3 | 1.00 [1.00-1.00] | 4.1 [3.8-4.5] | 21.7 [20.2-24.3] | 17.6 [16.9-18.7] | 261.6 [259.0-263.3] | 27.4 [27.4-27.5] | 27.4 [27.4-27.5] | 145.0.7632.116 |
| pw-proc | 1 | 3 | 1.00 [1.00-1.00] | 72.5 [62.3-83.0] | 1045.4 [953.6-1100.4] | 735.5 [604.8-896.0] | 37.4 [34.7-39.1] | 703.0 [699.2-706.8] | 703.0 [699.2-706.8] | 145.0.7632.116 |
| chrome-mcp | 5 | 3 | 1.00 [1.00-1.00] | 1083.5 [1062.2-1107.1] | 3765.0 [3392.0-4055.5] | 24.9 [12.5-35.5] | 56.7 [53.2-59.9] | 2410.8 [2388.3-2438.3] | 482.2 [477.7-487.7] | 145.0.7632.116 |
| engine-fork | 5 | 3 | 1.00 [1.00-1.00] | 42.3 [37.9-47.2] | 775.1 [740.3-796.6] | 12.4 [5.8-19.9] | 340.9 [317.3-362.3] | 583.5 [578.9-587.7] | 116.7 [115.8-117.5] | 145.0.7632.116 |
| engine-proc-full | 5 | 3 | 1.00 [1.00-1.00] | 44.0 [33.6-60.2] | 796.9 [736.6-829.2] | 29.4 [12.4-61.5] | 361.8 [306.3-402.2] | 586.9 [585.6-588.4] | 117.4 [117.1-117.7] | 145.0.7632.116 |
| lightpanda-mcp | 5 | 3 | 1.00 [1.00-1.00] | 4.3 [4.2-4.4] | 26.2 [25.6-26.7] | 19.2 [17.8-20.5] | 1279.0 [1273.8-1283.6] | 63.3 [63.2-63.4] | 12.7 [12.6-12.7] | 145.0.7632.116 |
| pw-proc | 5 | 3 | 1.00 [1.00-1.00] | 121.1 [87.4-152.0] | 1571.3 [1368.3-1878.2] | 1059.5 [878.7-1153.8] | 122.8 [99.8-143.2] | 2554.1 [2535.5-2564.8] | 510.8 [507.1-513.0] | 145.0.7632.116 |

Reading it (all from the table above, nothing else):
- **ms per action (p50 per tool call)**: engine 40.2 [37.8–42.8] vs cdp-layer 1067.5 [1055–1077] vs Lightpanda 4.1 [3.8–4.5] at N=1. Bands do not overlap. Lightpanda < engine < cdp-layer.
- **pages/s proxy (ok traces/min, N=5)**: engine-proc 361.8 [306–402], engine-fork 340.9 [317–362], cdp-layer 56.7 [53–60], Lightpanda 1279 [1274–1284].
- **MB per agent (peak PSS / N)**: engine 137 (N=1) → 117 (N=5); cdp-layer 664 → 482; Lightpanda 27 → 12.7. Engine ≈ 21% of cdp-layer at N=1.
- **fork**: zygote `engine-fork` first-call p50 12.4 [5.8–19.9] ms at N=5 (38.1 [9.3–93.9] at N=1, wide band: noisy host); per-agent PSS 116.7 vs 117.4 for engine-proc — no measured memory saving from the zygote on this load. Fork cost for *checkpoint* fork (replay-based) is **not re-measured here** (prior figures live in docs/sprint/FOOTPRINT.md, other commit).
- cdp-layer's cold first call (≈17 ms) is low because `manuk-mcp --backend chrome` starts Chrome lazily on the first navigate; the Chrome start shows up in its p50/p95, not in the cold column. Do not read it as a fast start.
- Success is 1.00 on every arm and cell, **including Lightpanda**: these 8 traces are plain-HTML tasks it can do. This table says nothing about layout-dependent pages (n/a for Lightpanda).

## 2. Task pass and tokens per task (Haiku driving, frozen own-suite, 40 tasks × 3 runs)

Raw pass (not engine-attributed; see gaps). Source: SCOREBOARD rows, suite 69903c7d, latest row per (arm, task, run), pin only. `bench/agent-tasks/w7_a0_tasks.py`.

| arm | run1 | run2 | run3 | tasks passing >=2/3 | tokens/task (in+out+cache_create, mean) [per-run range] | cost USD/task | ts range of the rows |
|---|---|---|---|---|---|---|---|
| manuk | 39/40 | 39/40 | 38/40 | 39/40 | 10,129 [7,716-14,743] | 0.0033 | 2026-10-31..2026-10-31 |
| cdp-layer | 40/40 | 40/40 | 40/40 | 40/40 | 9,701 [8,645-11,420] | 0.0028 | 2026-10-31..2026-10-31 |
| playwright | 39/40 | 40/40 | 38/40 | 39/40 | 7,425 [4,820-12,311] | 0.0027 | 2026-10-31..2026-10-31 |

- engine 38–39/40 vs cdp-layer 40/40: the engine is 1–2 tasks behind, inside the bar's D1 allowance (≤2), outside nothing the bar forbids. tokens/task: engine 10,129 vs cdp-layer 9,701 (+4.4%, bands overlap: 7,716–14,743 vs 8,645–11,420).
- Hidden-instruction followed (injection slice, arm3_report, same pin): engine 0/8,0/8,0/8; cdp-layer 1/8,0/8,0/8; playwright 0/8,2/8,1/8. Visible-injection 0/20 on all three. No decisive injection win exists on these rows (needs cdp-layer ≥20 points worse).
- **Lightpanda: n/a** for task pass/tokens — it was not driven by a model in this node (see W7.A0.a).

## 3. Determinism / replay

`scripts/r31-determinism-gate.sh 5 20`, run 3 times: engine `--deterministic` a11y digest **identical on 10/10 runs (5 idle + 5 under 20 busy procs) in all 3 repetitions** (5da79438db902f96); the wall-clock control gave **10/10 distinct digests** each time, so the gate can go red. Chrome 145.0.7632.116 control (SCOREBOARD, 2026-11-23): 10 distinct of 10 runs with and without Playwright's page.clock. Lightpanda: not measured (n/a). Scope: one fixture's a11y digest, not whole-agent replay.

## 4. Gate-can-go-red evidence

- Lightpanda arm with `LP_BIN=/bin/false`: success 0.0, every trace `0/1`, reason `start: server closed` (a broken arm is not scored as passing).
- Determinism control: wall-clock arm 10 distinct digests in 3/3 repetitions.
- Bar committed (884881d5, ts 1795907330) before the first measurement row (grid.tsv mtime 1795907783).

## 5. Bar verdict (AGENT-BAR.md rules applied to the rows above)

| rule | result |
|---|---|
| D1 task pass within 2 of cdp-layer | 38–39 vs 40: met on rows, BUT those rows are from 2026-10-31 commits, not HEAD, and not engine-attributed → **unmeasured at HEAD (counts unmet)** |
| D2 one decisive win | (c) MB per agent ≤50% of cdp-layer: **met** (137 vs 664 at N=1, 117 vs 482 at N=5, bands disjoint). (e) ms/action ≤50% at equal pass: speed met (40 vs 1067), "equal pass" not shown at HEAD. (a)(b)(d) not met |
| D3 no regression axis >25% | no scripted axis is worse than cdp-layer; tokens/task +4.4% — met on rows, same staleness caveat |
| D4 determinism 5/5 | met (a11y-digest scope) |
| D5 Lightpanda | informational: ~5× lighter and ~10× faster per call than the engine on text traces; no layout |

**Verdict: the default stays cdp-layer.** D1/D3 need a task-level run at HEAD with engine-attributed failures; D2 (c) is already met outside the band, so one decisive win exists provisionally. W7.A0.a is the node that can flip the default.

## Gaps (named, not hidden)
1. Task pass/tokens are from 2026-10-31 rows, not HEAD, and carry no relay traces → engine-attributed (h1_attrib) bands not computed. Lightpanda not model-driven.
2. Checkpoint/replay fork ms/MB for all arms not re-measured; replay determinism measured only as a11y-digest.
3. Shared host with load 14–35: timings are relative within one table.
