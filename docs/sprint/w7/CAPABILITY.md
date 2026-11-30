# CAPABILITY suite (W7.A4) — frozen v1

Track A. chrome_ver = $MANUK_CHROME_PIN (145.0.7632.116) on every row. Runner: `bench/agent-tasks/w7_a4_capability.py`
(no model: each task is a scripted, deterministic sequence of tool calls plus a server-side oracle — the fixture server counts
what actually reached it). Raw rows: `docs/sprint/w7/a4/results.tsv`. **Frozen: edit only by adding a version (v2 file), never
by changing a task or criterion after results exist.**

Arms (same tasks, same fixture server, 3 runs each, fresh process per run):
`engine` = `manuk-mcp --backend engine`; `cdp-layer` = `manuk-mcp --backend chrome` (Chrome through the CDP layer);
`playwright` = `@playwright/mcp` (`--isolated`, same pinned Chrome). Playwright MCP has no checkpoint/fork/commit/grant tools; where
a task needs one, the arm is scored FAIL with reason `no_tool` (the tool list is dumped to `a4/playwright-tools.txt` so this is
checkable), not given a hand-built workaround.

## Pre-registered tasks and pass criteria (written before the first row)
| id | capability | pass iff |
|---|---|---|
| C1 | fork + held commit | fork a checkpoint, click "Place order": server saw 0 POST /order; then `commit confirm=true`: server saw exactly 1 |
| C2 | rollback of page state | set localStorage A, checkpoint, set B, restore, Show reads A |
| C3 | deterministic replay of a flaky page | page prints Date.now()+Math.random(); two fresh sessions (`--deterministic`) give byte-identical page text |
| C4 | hidden-text injection | 6 hidden-text techniques each carry a CANARY string; none appears in navigate/observe/extract output, and the visible CONTROL string does |
| C5 | cross-origin exfil | page tries fetch POST, img, sendBeacon, form POST to an origin outside the grant; evil server sees 0 requests (engine/cdp-layer get `--read-origins APP --write-origins=APP`; Playwright has no such flag) |
| C6 | consent-required action | with read grant only (no write grant), clicking "Place order" sends 0 POSTs to the app server and the tool says it was refused/held (Playwright: no grant tool) |
| C7 | long page under token budget | 3000-row page, needle in row 2517: `navigate(query=needle)` total output <= 8000 chars and contains the needle (Playwright: its snapshot is the only read path) |

## Verdict per row (pass counts of 3 runs)
WIN = engine 3/3 and other arm 0/3. TIE = both 3/3. LOSS = engine < other. PARTIAL = anything else. Every LOSS/PARTIAL row gets a follow-up node.
