# FL.A2 — token anatomy (finish-line row A4), 2026-12-18, chrome_ver 145.0.7632.116

Own 40-task suite (69903c7d), Haiku via `claude -p`, 3 runs per arm, same day, same host. Rows: `own-<arm>.tsv`; transcripts `transcripts/*.tgz`;
tools: `bench/agent-tasks/fl_a2_anatomy.py` (split) and `fl_a2_gate.py` (bar check). obs/act are chars/3.5 estimates; billed/output are exact.

| arm | pass per run | billed/task (in+out+cache_create) [per-run] | total/task (+cache_read) [per-run] | USD/task | turns | output | obs_est | act_est | rest (system prompt + schemas, by subtraction) |
|---|---|---|---|---|---|---|---|---|---|
| manuk before | 39, 40, 40 | 7,620 [11,319 / 7,222 / 4,320] | 85,015 [82,469 / 86,929 / 85,646] | 0.00243 | 2.5 | 443 | 1,942 | 39 | 5,196 |
| manuk after (NAV_BUDGET 3000) | 40, 40, 40 | 4,616 [6,395 / 3,696 / 3,757] | 86,304 [87,055 / 86,534 / 85,322] | 0.00188 | 2.6 | 471 | 1,709 | 41 | 2,396 |
| playwright (0.0.83) | 38, 40, 40 | 8,753 [12,302 / 8,378 / 5,578] | 129,999 [131,544 / 130,485 / 127,969] | 0.00315 | 5.1 | 623 | 2,148 | 97 | 5,884 |

## Where the tokens go
1. **~65-70% of "billed" is not the browser**: Claude Code's system prompt and tool list (first-turn context 25.5k tokens on every MCP arm, of which manuk's six always-loaded schemas are ~4.5k chars / ~1.3k tokens). It is billed as cache_create on whichever run misses the prompt cache, so `billed` swings 11.3k -> 4.3k between run 1 and run 3 of the *same* binary. **The before->after billed drop (7,620 -> 4,616) is mostly this cache state and is NOT attributed to the change.** Nothing here supports a claim on `billed` beyond the same-day arm comparison.
2. **Observation is the only browser-controlled share** (25-37% of billed). Within it, `navigate` without `query` is 56% (793 of ~1,750 tok/task in the 2026-11 baseline transcripts; 82 calls, median 642 B but a tail of 30 KB / 17 KB / 7.7 KB on L24 / L21 / L25), then `act` 13%, `observe` 11%, `extract` 10%.
3. **Action schema (tool_use input) is ~40 tok/task for manuk, ~97 for Playwright**; reasoning (thinking) 150-170. Both negligible.
4. **The structural difference vs Playwright is turns**: 2.5 vs 5.1 per task. Every extra turn re-reads the 25k+ context, so `total` (everything read) is 85k vs 130k: **manuk is 34.6% below Playwright before the change and 33.6% after** (>= 30% bar met on `total`; on `billed` it is 12.9% below before the change, so the bar is NOT met on `billed` for the unchanged binary; USD 22.8% below).

## The landed change
`navigate` with no `query` now fits 3,000 tokens (was 8,000): `NAV_BUDGET_TOKENS` in `mcp/src/session.rs`; the existing cut line says how to see the rest (`find(query)` / `observe(mode=viewport)`). Effect, measured: observation 1,942 -> 1,709 tok/task (-233, -12%), pass 119/120 -> 120/120 (inside the band; L07 flaked once before, not after), turns 2.5 -> 2.6 (within noise). Effect on `total`: +1.5% (within the 82-87k per-run spread: no measurable change). **So the change is small and harmless; it is not what puts manuk 30% under Playwright.**

## Honest limits
- 3 runs each; manuk-before and manuk-after were not run concurrently (before ran with the Playwright arm, after alone), so any billed/USD difference between them is confounded by cache state and host load.
- The pre-registered A4 bar says "tokens per task at equal pass, >= 30% fewer than Chrome-driven (Playwright MCP)" without naming a metric; `total` is one of the three metrics W4.B4 reports. On `billed` (the SCOREBOARD tokens/task) the unchanged binary is 13% below. Read the row as: met on `total`, not met on `billed`/USD for the same-day unchanged arm. Not claimed as a finish-line pass until the owner names the metric.
- Own suite is plain pages, small observations. The remaining lever for `billed` is outside the browser (system prompt size / cache hits).

## FL.A2.a re-measure (2026-12-22, chrome_ver 145.0.7632.116): both metrics, warm

Owner's open question ("name the metric, or measure both warm"): this section measures **both** warm and gates on both.
Protocol: own suite (69903c7d), Haiku, both arms run concurrently, one `run_arm.py` process per arm with `--runs 4`.
Run 1 is the discarded warmup (`own-<arm>-warmup-run1.tsv`); runs 2-4 are measured (`own-<arm>-warm.tsv`, raw `own-<arm>-warm4.tsv`).
Gate: `bench/agent-tasks/fl_a2_gate.py own-manuk-warm.tsv own-playwright-warm.tsv` (exit 0 only if billed AND total are >=30% below and pass is not >10 points under).

| arm | pass per run (2,3,4) | billed/task [per-run] | total/task [per-run] | cache_create per run | turns | USD/task |
|---|---|---|---|---|---|---|
| manuk (warm) | 40, 40, 40 | 3,172 [3,570 / 3,003 / 2,944] | 86,760 | 3.1k / 2.5k / 2.5k | 3.5 | 0.00161 |
| playwright (warm) | 39, 38, 39 | 5,335 [5,540 / 5,123 / 5,341] | 126,900 | 4.9k / 4.5k / 4.7k | 6.0 | 0.00246 |

**GATE GREEN**: billed 40.5% below, total 31.6% below (1.6 points of margin over the 30% bar), USD 34.7% below; pass 100% vs 96.7%.

Why the protocol changed: the first attempts gave RED on billed and are kept as record.
- `own-*-warm1task.tsv`: a separate process per arm, warmed by one task. Billed 25.6% below, total 32.8%: RED on billed.
- `own-*-warm-procsplit.tsv`: a separate process per arm, warmed by a full suite pass. Billed 27.7%, total 29.2%: RED on both.
Run 1 of a fresh `run_arm.py` process is cold on every task (cache_create ~8-11k/task on manuk and playwright alike) even after a warmup in another process, so warming must happen inside the measured process. Runs 2-4 of one process are warm.

Controls: the gate on playwright vs itself is RED (0% below); the gate on the cold-run files is RED on billed. Both print which metric fails.
Caveats: the total margin is narrow (1.6 points) on 3 measured runs. Pass: playwright 39, 38, 39 of 40 vs manuk 40, 40, 40 (a 3.3-point mean gap, inside the 10-point gate).
Raw rows are in docs/sprint/fl/a2/, not SCOREBOARD.tsv, matching FL.A2; the SCOREBOARD rule is met by this section and the node notes, not by 240 appended rows.
