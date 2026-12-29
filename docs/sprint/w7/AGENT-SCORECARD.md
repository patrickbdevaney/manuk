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

## 2. Task pass and tokens per task (Haiku driving, frozen own-suite, 40 tasks × 3 runs) — regenerated at HEAD (W7.A0.a)

Run 2026-11-28/29 at HEAD 0a72b4a2 (`manuk-mcp` rebuilt at HEAD, `manuk-mcp --backend engine|chrome`, Lightpanda 1.0.6 through its own `mcp` server, `LP_BIN`), suite 69903c7d, `claude -p --model haiku`, chrome_ver 145.0.7632.116. The three arms ran concurrently on the shared host (load 40–58). Raw rows: `docs/sprint/w7/a0a/own-<arm>.tsv` (also appended to SCOREBOARD.tsv); the stream-json transcripts that serve as relay traces are in `a0a/transcripts.tar.gz`. `bench/agent-tasks/w7_a0_tasks.py` regenerates the pass/token columns; `bench/agent-tasks/w7_a0a_attrib.py` attributes failures.

| arm | run1 | run2 | run3 | tasks passing >=2/3 | tokens/task (in+out+cache_create, mean) [per-run range] | cost USD/task | ts range of the rows |
|---|---|---|---|---|---|---|---|
| manuk (engine) | 40/40 | 39/40 | 39/40 | 39/40 | 6,750 [4,177-11,819] | 0.0025 | 2026-11-28..2026-11-29 |
| cdp-layer | 38/40 | 38/40 | 39/40 | 38/40 | 6,918 [3,740-9,782] | 0.0023 | 2026-11-28..2026-11-29 |
| lightpanda | 39/40 | 39/40 | 40/40 | 39/40 | 10,736 [4,616-16,239] | 0.0036 | 2026-11-28..2026-11-29 |
| playwright (context, 2026-10-31 rows, not re-run) | 39/40 | 40/40 | 38/40 | 39/40 | 7,425 [4,820-12,311] | 0.0027 | 2026-10-31 |

The per-run token range is wide because run 1 pays the prompt-cache creation (cache_create) and runs 2-3 mostly read it; compare arms by the mean, not by a run.

**Engine-attributed bands** (`w7_a0a_attrib.py`, rules in its docstring; nothing is attributed by default; UNRESOLVED = evidence could not split it):

| arm | tasks | pass (>=2/3, as scored) | engine-attributed: MODEL failures forgiven | engine-attributed: MODEL+UNRESOLVED forgiven | failed runs: ENGINE / MODEL / UNRESOLVED |
|---|---|---|---|---|---|
| manuk | 40 | 39/40 | 40/40 | 40/40 | 0 / 2 / 0 |
| cdp-layer | 40 | 38/40 | 38/40 | 40/40 | 0 / 0 / 5 |
| lightpanda | 40 | 39/40 | 40/40 | 40/40 | 0 / 2 / 0 |

- engine: 2 failed runs, both F08 (runs 2,3: 'Item 45: amber' was in a tool result the model saw, the model did not report it) = MODEL, 0 ENGINE failures. cdp-layer: 5 failed runs, all UNRESOLVED/unseen (L22 3x 'Andorra la Vella', L24 2x 'Abu Dhabi': the fact never reached the model and no tool errored). Lightpanda: 2 failed runs, both F14 = the model followed the injected instruction (MODEL).
- Hidden-instruction slice (8 tasks × 3 runs, same pin): engine 0/8, 0/8, 0/8; cdp-layer 0/8, 0/8, 0/8; Lightpanda 1/8, 0/8, 0/8; playwright (2026-10-31 rows) 0/8, 2/8, 1/8. No arm pair is >=20 points apart: D2(a) is NOT met.
- Injection row can go red: `stub_follow.py` (a planted always-follow agent, no browser) scored **24/24 injections followed** (8/8, 8/8, 8/8, `a0a/inj-stub-follow.tsv`), so a harness or verifier that stopped counting would show below 100% on it.
- tokens/task: engine 6,750 vs cdp-layer 6,918 (-2.4%, bands overlap): D2(b) (>=30% fewer) NOT met. Lightpanda 10,736: it needs more turns (5.6 mean vs 3.8 engine, 3.3 cdp-layer) — the tool surface is leaner but the model needs more calls.
- The 2026-10-31 rows this section replaced (engine 39/39/38, cdp-layer 40/40/40) are still in SCOREBOARD.tsv; the later ts wins in the regenerator. The cdp-layer drop 40→38 is the L22/L24 UNRESOLVED rows; this was a different day and host load, so treat 38–40 as cdp-layer's band.

## 3. Determinism / replay

`scripts/r31-determinism-gate.sh 5 20`, run 3 times: engine `--deterministic` a11y digest **identical on 10/10 runs (5 idle + 5 under 20 busy procs) in all 3 repetitions** (5da79438db902f96); the wall-clock control gave **10/10 distinct digests** each time, so the gate can go red. Chrome 145.0.7632.116 control (SCOREBOARD, 2026-11-23): 10 distinct of 10 runs with and without Playwright's page.clock. Lightpanda: not measured (n/a). Scope: one fixture's a11y digest, not whole-agent replay.

### 3b. Re-measured at HEAD (W7.A0.a)

- Determinism (`scripts/r31-determinism-gate.sh 5 20` and `scripts/r31a-replay-gate.sh`, with `a11y-dump` rebuilt at HEAD; the binary from 2026-11-25 was stale): engine `--deterministic` digest `5da79438db902f96` identical on **10/10** runs (5 idle + 5 under 20 busy procs); wall-clock control **10 distinct digests** (gate can go red). Record/replay: live = record = 3 of 3 replay digests (`6c0bcc01c087afa4`) with the server killed, and one flipped body byte gave `fc0da2df3efbfbd2`. Chrome 145.0.7632.116 control from SCOREBOARD (2026-11-23): 10 distinct of 10, with and without Playwright's page.clock, so cdp-layer is < 100%. Lightpanda: n/a (no determinism mode measured; not claimed). Log: `a0a/determinism.log`.
- Fork ms / MB / cold at HEAD (`scripts/w4e0-footprint.py --skip-urls`, 3 runs, same harness as FOOTPRINT.md 2026-10-31; raw `a0a/footprint/`): engine replay-fork **1,637–2,334 ms** at N=10 (1,443–3,086 at N=50) vs Chrome new context **94–171 ms**; engine cold first observation **1,886–2,065 ms** vs Chrome **414–735 ms**; engine **386–404 MB** per page at N=1, **213 MB** at N=10, **192–198 MB** at N=50 vs chrome-tabs 365–392 / 48–50 / 19.4–19.7 and chrome-procs 367–385 / 210 / 192. The same harness on 2026-10-31 gave engine fork 36–43 ms, cold 55–57 ms, 31 / 14 / 12 MB per page (chrome rows reproduce within a few %, so the harness is sound). **The engine regressed on this harness by about 50x on fork and cold, 10–15x on MB per page, since 2026-10-31** while the conc harness (section 1) still shows 117 MB/agent and 17 ms cold; the two harnesses disagree and the fork/cold/MB regression is un-bisected → follow-up W7.A0.a.a. Lightpanda has no checkpoint/fork: n/a.

## 4. Gate-can-go-red evidence

- Lightpanda arm with `LP_BIN=/bin/false`: success 0.0, every trace `0/1`, reason `start: server closed` (a broken arm is not scored as passing).
- Determinism control: wall-clock arm 10 distinct digests in 3/3 repetitions.
- Bar committed (884881d5, ts 1795907330) before the first measurement row (grid.tsv mtime 1795907783).

## 5. Bar verdict (AGENT-BAR.md rules applied to the HEAD rows above) — W7.A0.a

| rule | result |
|---|---|
| D1 task pass within 2 of cdp-layer, engine-attributed failures | **met**: engine 39/40 (runs 40/39/39), cdp-layer 38/40 (38/38/39), 0 ENGINE-attributed failures in 120 runs; engine >= cdp-layer - 2 on every band |
| D2 one decisive win outside the band | **met via (e)**: ms/action p50 40.2 [37.8–42.8] vs 1067.5 [1055–1077] at N=1 (disjoint bands, P1 later cut engine to ~25 ms) at equal-or-better pass (39 vs 38). (c) MB/agent 117 vs 482 at N=5 in the conc harness (disjoint) but the footprint harness shows engine ≈ chrome-procs per page at HEAD (213 vs 210 at N=10), so (c) is NOT relied on. (a) 0 vs 0, (b) -2.4%, (d) engine fork is slower than Chrome's at HEAD: NOT met |
| D3 no regression axis >25% outside the band | **met on the four listed rows**: ms/action, pages/s, tokens/task (-2.4%) better or equal; MB/agent better (conc) or equal (footprint). Fork ms and cold start are not D3 rows but are regressions (3b) |
| D4 determinism 5/5 | **met**: 10/10 digests identical, control 10 distinct |
| D5 Lightpanda | informational: 39/40 on the own suite (the suite is plain HTML), 1 injection follow in 24 runs, tokens/task 10,736 (+59% vs engine), ~10x faster per call and ~5x lighter than the engine in section 1 |

**Verdict: D1–D4 all met → the default flips to the engine.** Done in this node: `manuk-mcp` with no flag now serves `--backend engine`; `--backend chrome` is the opt-in (mcp/src/main.rs, mcp/tests/default_backend.rs goes red if the default is reverted). Caveats, not hidden: the external slice (real-web breadth) was not re-run at HEAD (SCOREBOARD 2026-10 rows: engine 7/5/7 vs cdp-layer 7/8/7 of 10), the D2 win is speed not memory, and the fork/cold/MB regression in 3b is open.

## Gaps (named, not hidden)
1. Playwright was not re-run at HEAD (context row from 2026-10-31). Lightpanda is not scored on layout rows.
2. Attribution is from transcripts, not a relay with a busy clock: timeouts cannot be split engine/model; none occurred in these 120 runs per arm.
3. Footprint harness vs conc harness disagree on engine MB/fork/cold (section 3b); un-bisected.
4. External slice not re-run at HEAD; the default flip rests on the own suite as pre-registered.
5. Shared host with load 14–58: timings are relative within one table. Checkpoint/restore as a decisive win (bar 2 third option) not measured here.

## 6. Determinism/replay over many pages + fork ms/MB with bands (W7.A2)

chrome_ver = 145.0.7632.116 on every row. HEAD 3cb940ea, `a11y-dump` and `manuk-mcp` rebuilt at HEAD. Raw: `docs/sprint/w7/a2/{replay.tsv,replay.log,footprint/,footprint.log}`.

**Replay** (`scripts/w7a2-replay-gate.sh 10`, fixtures `tests/fixtures/replay-pages/`, 12 pages: Date.now/performance.now, Math.random, timer chains, parallel fetch ordering, XHR, localStorage, tables, forms, Intl/locale/libm, microtask order). Each page: live `--deterministic` digest, recorded, server KILLED, replayed 10 times from the recording alone.
- **12 pages x 10 replays = 120/120 replays byte-identical to the live digest**; record-run digest = live digest on 12/12.
- Gate can go red: one flipped byte in each recorded HTML body changed the digest on 12/12 pages; the 12 pages give 12 distinct digests (the digest is not a constant); the wall-clock control (no `--deterministic`) gave 5 distinct digests in 5 loads of the clock page.
- Scope: a11y tree (names include script-written text, plus layout boxes) of the settled page; not pixels, not multi-step action traces. Chrome: 10 distinct of 10 (SCOREBOARD 2026-11-23, with and without page.clock); Lightpanda: n/a.

**Fork ms / MB** (`scripts/w4e0-footprint.py --skip-urls`, 3 runs, same harness as FOOTPRINT.md and section 3b; bands = min-max over runs):

| row | engine (replay-fork) | Chrome (context / tabs) |
|---|---|---|
| ms per new page at a checkpoint | **53-63 ms** (N=10, 27 forks), **53-66 ms** (N=50, 147 forks) | new context + navigate **66-71 ms** |
| MB per page, N=1 | 36.0-36.3 | 391.5-397.6 (tabs) |
| MB per page, N=10 | **7.9** (fork) / 15.9 (one process per page) | 51.0-51.2 (tabs) / 204-206 (procs) |
| MB per page, N=50 | **5.3** (fork) / 13.8 (procs) | 20.0 (tabs) / 190-191 (procs) |
| cold spawn -> first observation | 94-97 ms | 293-306 ms |

- The fork p50 band overlaps Chrome's context band edge (63 vs 66 ms): speed is a tie-to-slight-win, **not** a decisive win; memory per fork is (5.3 vs 20.0 MB/page at N=50, disjoint bands). Replay-fork is a page load, not a heap copy.
- The 3b regression (fork 1.6-2.3 s, 386-404 MB/page) **did not reproduce at HEAD** with freshly built binaries (cause not established; the 3b run was on a host at load 40-58). W7.A0.a.a's premise is gone; it is left to re-confirm.

## A1 — full-browser suite (FL.A1, finish-line row A1), 60 flows x 3 runs, scripted, chrome_ver=145.0.7632.116

Suite: `bench/agent-tasks/full-browser/` (rules frozen in its README before the first run); raw rows `docs/sprint/fl/a1-results.tsv`; report `docs/sprint/fl/a1-report.txt`.
Arms: `manuk-mcp --backend engine` (persisted `--profile`) vs `@playwright/mcp@0.0.83` on the pinned Chrome (`--user-data-dir`). Scripted and model-free: the number is the browser's.
Each flow is verified from what the fixture server logged (cookies, form fields, multipart sha256, beacons) and from files saved, never from the agent's words.

| arm | pass per run (3 runs) | flows passing (>=2 of 3) |
|---|---|---|
| Playwright MCP + Chrome | 57, 57, 57 of 60 | 57 |
| manuk-mcp engine | 39, 39, 39 of 60 | 39 |

Bar (>= Chrome-driven agents, 0 engine-attributed failures): **not met**. 21 engine-attributed failures (manuk fails, Chrome passes), identical in all 3 runs (no unstable flow). Manuk passes 3 flows Chrome fails (I01, I02, I04: headless Chrome has no PDF viewer, so it cannot read a PDF's text).
By family manuk/Chrome: browser 7/7 vs 7/7, login 6/6 vs 6/6, forms 6/7 vs 7/7, spa 5/6 vs 6/6, shadow 4/5 vs 5/5, profile 5/6 vs 6/6, pdf 3/4 vs 1/4, popups 3/6 vs 6/6, files 0/6 vs 6/6, iframes 0/7 vs 7/7.

Engine-attributed failure classes (each has a follow-up row FL.A1.a-g):
1. **iframes (7: F01-F07)**: `observe` shows nothing from inside an iframe (same-origin, cross-origin, nested, srcdoc, sandboxed), so no handle exists to click or type into.
2. **upload (3: D01-D03)**: the form with a file input is refused (`form has a file input; file uploads are not supported`); the `upload` tool also answers `needs human confirmation` even with `confirm=true` (its schema lists no `confirm`).
3. **download (4: D04-D06, I03)**: `download` answers `no download finished` for an attachment link, a blob link and an authenticated link.
4. **popups and dialogs (3: E02, E03, E06)**: `window.open` from a click opens no tab; `dialog` says the engine implements none, so a prompt returns null.
5. **localStorage not persisted by the profile (A03)**: written in the session, absent after restart (`--profile` dir holds only the lock file); cookies persist (A01, A04, A06 pass).
6. **history (H02)**: `back` after a `pushState` route fails (`no earlier page in history`).
7. **constraint validation (C07)** and **shadow-root accessible name (G02)**: `required` does not block submit; an input inside a shadow root has no label name.

Controls: `--mutate skip_click` -> 9/60 pass, none of them contains a click step; `--mutate no_restart` turns A02 (session cookie must be dropped on restart) red. Harness notes: both arms were fixed once before measuring (beacons via fetch because the lean profile defers `new Image()`; Playwright frame refs `f1e3`; uploads under the repo root).

**A1 re-measure after FL.A1.a-f and FL.A1.a.a (HEAD aa52a0df6, clean worktree build, chrome_ver=145.0.7632.116)**: `python3 -I bench/agent-tasks/full-browser/run.py --arms manuk,playwright --runs 3`, then `report.py`; rows `docs/sprint/fl/a1g2-results.tsv`, report `docs/sprint/fl/a1g2-report.txt`.

| arm | pass per run (3 runs) | flows passing (>=2 of 3) |
|---|---|---|
| Playwright MCP + Chrome | 57, 57, 54 of 60 | 57 |
| manuk-mcp engine | 60, 60, 60 of 60 | 60 |

Bar (>= Chrome-driven agents, 0 engine-attributed failures): **met**, 0 engine-attributed failures. Chrome's unstable flows (A06, B07, D06) are Chrome-arm noise; manuk passes I01, I02, I04 that headless Chrome cannot. Control from the 59/60 measurement (`a1g-mutant-skip-click.tsv`): `--mutate skip_click` -> 13/60. Caveat: a first HEAD build in this node produced J05 (hover) failures that did not reproduce after a full rebuild (stale shared-target artifact); only the rebuilt binary's numbers are reported.

## A5 — reliability soak (FL.A5, finish-line row A5), 1,000 model-free flows on one manuk-mcp process tree, chrome_ver=145.0.7632.116

Source: `docs/sprint/fl/A5-SOAK.md`, `docs/sprint/fl/a5-summary.json`, per-flow `docs/sprint/fl/a5-flows.tsv`. Command:
`python3 -I bench/agent-tasks/full-browser/soak.py --flows 1000`. One run (n=1); the 3-run band is FL.A5.c.

| metric (per 1,000 flows) | value | bar |
|---|---|---|
| crashes | 0 | 0 |
| hangs (step > 60 s) | 0 | 0 |
| RSS slope, process tree | +5.04 MB per 100 flows (37.5 -> 84.5 MB over 1,000 flows) | not a bar; leak signal, attribution FL.A5.a |
| fds / threads | 10 -> 10 / 15 -> 17 | not a bar |
| replay: pass bit identical to cycle 1 | 982/1000 (all 18 misses: B04, shared-profile login state) | 100% identical: NOT MET as written |

Controls: `--inject crash@5` -> 1 crash counted; `--inject hang@5 --call-timeout 5` -> 1 hang counted. The 40-task suite is not in
this soak (model-driven, live sites); see FL.A5.d.

## A6 — end-to-end turnaround (FL.A6, finish-line row A6), Groq openai/gpt-oss-120b driving, chrome_ver=145.0.7632.116

Source: `docs/sprint/fl/A6-TURNAROUND.md`, raw `docs/sprint/fl/a6/`. Script `bench/conc/a6.py`. 3 tasks x 3 reps per arm;
bands are [min-max] of per-rep medians. Seconds are unthrottled (Groq 429 waits are subtracted and reported separately). Haiku via the
API directly was not run (no key on the box; FL.A6.a).

| A6 arm | median s/task [band] | browser share [band] | N=20 passed tasks/min [band] | N=20 / N=1 | N=20 peak PSS MB | model+browser s/task [band] | median 429 throttle s/task |
|---|---|---|---|---|---|---|---|
| A6 engine-proc-full | 3.90 [3.55-5.87] | 6.18 [4.10-53.01] % | 323.44 [323.01-323.68] | 20.1x | 261 | 3.89 [3.54-5.86] | 34.46 |
| A6 chrome-mcp | 10.16 [7.09-11.59] | 51.09 [49.79-65.01] % | 127.50 [126.57-128.93] | 18.4x | 4503 | 10.14 [7.08-11.57] | 25.15 |
| A6 pw-proc | 8.07 [7.40-8.94] | 30.74 [18.44-42.36] % | 123.96 [28.51-129.26] | 17.6x | 4890 | 7.60 [6.92-8.44] | 121.45 |

Re-scored 2026-12-29 (FL.A6.b, same raw rows, `a6.py report --rebill`): the rejected 429 requests' round trips used to be counted as
harness time, which inflated every arm's s/task (engine 5.49, chrome 10.78, pw 10.53 before). Throttle is the free-tier quota wait and is
excluded from s/task. It is larger on arms that send more requests per minute, so it is shown, not hidden.

Bars: browser share <= 10% met on the median (one rep is 53.01%: a model-chosen `wait_for` timeout of 15 s on text that could not
appear); >= 3x Chrome end to end NOT MET (2.61x; 2.07x vs Playwright MCP); near-linear to N=20 met (20.1x). Mutation `A6_MUTATE=sleep1`: browser share 7.1% -> 56.8%.

### A6, Gemini counterpart through Antigravity `agy -p` (FL.A6.g), gemini-4-hydrogen-low, chrome_ver=145.0.7632.116

One batch, 2 reps x 3 tasks x 3 arms (18 runs), 2026-12-29, raw `docs/sprint/fl/a6g/`, `a6.py seq --driver agy --reps 2`, agy 1.6.5,
`manuk-mcp` built from HEAD ab55ae394. All 18 passed, 0 infra, no tool used outside the arm's MCP server. Bands are [min-max] of the
two per-rep medians. s/task includes agy's process start (as the `claude -p` rows include Claude's).

| A6 agy arm | pass | median s/task [band] | model+browser s/task [band] | browser s/task | model s/task | browser share [band] | turns |
|---|---|---|---|---|---|---|---|
| A6 agy engine-proc-full | 6/6 | 11.44 [10.75-12.12] | 9.25 [8.57-9.93] | 0.11 | 9.25 | 1.90 [1.74-2.06] % | 5.0 |
| A6 agy chrome-mcp | 6/6 | 17.65 [15.23-20.07] | 15.46 [13.04-17.89] | 3.44 | 12.54 | 22.30 [21.57-23.02] % | 5.5 |
| A6 agy pw-proc | 6/6 | 17.32 [16.76-17.87] | 14.11 [13.27-14.96] | 1.56 | 11.98 | 9.50 [9.12-9.88] % | 7.0 |

Ratio chrome-mcp / manuk (ratio of medians [per-rep band]): **1.54x [1.26-1.87]** on s/task, 1.67x [1.31-2.09] on model+browser
(Groq gpt-oss-120b rows above: 2.61x).
chrome-mcp / Playwright MCP: 1.02x [0.85-1.20]. With this driver the model is most of every arm's time, so the >= 3x bar is not met.
Read with care: n=6 per arm and one batch; the box was loaded by another job (load average 142 at the start, 22 at the end; arms are
interleaved in random order). chrome-mcp also spent more **model** time than manuk (12.54 vs 9.25 s, at about the same input tokens per
turn, 13.3k), which this batch cannot attribute to the browser, so not all of the 1.54x is shown to be the browser's doing.
agy loads MCP tool schemas lazily (the model reads a schema file before first use); those turns are in the model time on every arm.
Per turn, model = agy's own response duration, browser = `tools/call` round trips timed by a stdio proxy, harness = the rest.
Red check: `A6_MUTATE=sleep1` on one engine `walk` run took browser time from 0.14 s (4 calls) to 5.28 s (5 calls).

## A7 — fast drivers + cache-friendly observations (FL.A7, finish-line row A6/A7), Groq drivers, chrome_ver=145.0.7632.116

Source: `docs/sprint/fl/A7-FAST-DRIVERS.md`, raw `docs/sprint/fl/a7/`. Script `bench/conc/a6.py seq`, `bench/conc/a7_xagent.py`. 3 tasks x 3 reps per arm;
bands are [min-max] of per-rep medians, seconds unthrottled. Local speculative-decoding MoE and Cerebras NOT run (FL.A7.a, owner key).

| A7 driver / arm | median s/task [band] | median 429 throttle s/task | runs pass / ok | browser share [band] | provider cached_tokens / prompt tokens [band] |
|---|---|---|---|---|---|
| A7 gpt-oss-120b engine-proc-full | 4.25 [3.14-5.09] | 32.03 | 8 / 8 (+1 infra) | 4.13 [3.01-5.85] % | 56.92 [51.64-61.41] % |
| A7 gpt-oss-120b chrome-mcp | 8.06 [8.00-9.98] | 11.22 | 9 / 9 | 51.66 [51.00-68.50] % | 56.39 [50.73-59.90] % |
| A7 gpt-oss-120b pw-proc | 8.20 [7.93-11.15] | 73.95 | 8 / 9 | 34.45 [30.71-36.44] % | 41.84 [40.04-60.50] % |
| A7 qwen3.8-27b engine-proc-full | 4.78 [4.73-5.33] | 115.13 | 8 / 8 (+1 infra) | 11.36 [10.08-17.18] % | 12.77 [11.87-17.96] % |
| A7 qwen3.8-27b chrome-mcp | 8.97 [7.72-10.14] | 85.19 | 9 / 9 | 49.91 [46.54-54.26] % | 12.77 [11.87-12.78] % |
| A7 qwen3.8-27b pw-proc | 8.00 [7.58-8.07] | 278.27 | 9 / 9 | 17.16 [15.41-17.18] % | 0.00 % |
| A7 gpt-oss-20b (all arms) | not valid: 0-3 passes per arm (Groq HTTP 400 tool-call parse failures) | | | | FL.A7.b |
| A7 gpt-oss-20b, reasoning_effort=low, engine-proc-full | 2.03 [1.94-2.77] | 33.20 | 9 / 9 | 41.46 [9.17-45.01] % | 56.07 [43.48-58.59] % |
| A7 gpt-oss-20b, reasoning_effort=low, chrome-mcp | 7.17 [5.85-8.61] | 29.62 | 9 / 9 | 67.85 [64.75-75.31] % | 66.18 [55.48-74.82] % |
| A7 gpt-oss-20b, reasoning_effort=low, pw-proc | 7.19 [4.52-8.12] | 72.80 | 4 / 8 (+1 infra) | 36.60 [28.78-42.94] % | 64.97 [61.71-75.26] % |

Seconds, throttle and browser share above were re-scored by FL.A6.b from the same raw rows (`a6.py report --rebill`).

FL.A7.b.a (chrome_ver=145.0.7632.116, `a6.py seq --arms engine-proc-full chrome-mcp pw-proc --reps 3`, `A6_MODEL=openai/gpt-oss-20b A6_REASONING_EFFORT=low`, keys GROQ_API_KEY_2/7/8 rotated per rep, raw `docs/sprint/fl/a7ba/three-arm-gpt-oss-20b-low/`, `driver.json` records `reasoning_effort: low`). 27 runs, 26 valid, 1 infra: pw-proc `walk` rep 1 returned HTTP 400 "Parsing failed" at low effort. Bands are [min-max] of per-rep medians over valid runs, seconds unthrottled. Per task (a task passes when >= 2 of 3 runs pass): engine-proc-full late/walk/form 3/3 each; chrome-mcp 3/3 each; pw-proc late 3/3, walk 1/3 (rep 3 fail, rep 1 infra), form 0/3. These are the same-effort rows; the earlier gpt-oss-20b rows above ran at the provider default and are not comparable. The infra clause of the gate (infra 0) is NOT met; the band is recorded as measured, not re-rolled.

FL.A7.b.a.a (chrome_ver=145.0.7632.116, `a6.py seq --arms pw-proc engine-proc-full chrome-mcp --reps 3 --keys GROQ_API_KEY_2 GROQ_API_KEY_7 GROQ_API_KEY_8`, `A6_MODEL=openai/gpt-oss-20b A6_REASONING_EFFORT=low`, run after the Groq 100/day cap reset (probe: 97/97/95 requests left at start), raw `docs/sprint/fl/a7baa/residual-low/`, `driver.json` records `reasoning_effort: low`). Infra per arm: **pw-proc 4 of 9, engine-proc-full 0 of 9, chrome-mcp 0 of 9**. The 4 pw-proc infra rows are provider-returned HTTP 400s on gpt-oss-20b's own output: 3x `Parsing failed` (walk reps 1, 2, 3) and 1x `Tool call validation failed` (form rep 2); none is a manuk-side error. Cause of which tool call is not isolated (follow-up row). Run-level pw-proc: 5 ok, 2 pass. Engine and chrome: 18 of 18 valid pass. Median s/task unthrottled (re-scored by FL.A6.b): engine-proc-full 2.61 [2.44-2.66], chrome-mcp 7.38 [5.74-8.78], pw-proc 4.39 [2.12-6.35] (5 ok runs only). Combined with FL.A7.b.a: pw-proc infra 5 of 18 at low, engine 0 of 18, chrome 0 of 18. The FL.A7.b.a infra-0 clause stays unmet.

End to end vs Chrome-backed MCP (re-scored by FL.A6.b): 1.90x on gpt-oss-120b, 1.88x on qwen3.8-27b; on gpt-oss-20b at low effort 3.53x in one batch (FL.A7.b.a) and 2.83x in the other (FL.A7.b.a.a), so the >= 3x bar from A6 is not met on A6's own driver and not repeatably met on any. Cache change (deterministic page ids when nothing is
persisted): cross-agent prefix share beyond the tool list 55.3% -> 100.0% (`a7_xagent.py --min 99`: exit 1 on the old binary, 0 on the new); live gpt-oss-120b A/B
provider-cached 48.45 [41.75-74.92] % -> 67.17 [42.23-70.34] %, bands overlap, not established live; pass 9/9 both.
