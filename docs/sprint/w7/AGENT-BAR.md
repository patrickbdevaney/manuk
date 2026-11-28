# W7.A0 — the pre-registered bar for "the engine becomes the agent default again"

Written and committed BEFORE the first W7.A0 measurement. Thresholds below are frozen; do not edit them after any
AGENT-SCORECARD row exists, and do not tune tasks to results. chrome_ver = MANUK_CHROME_PIN (145.0.7632.116) on every
row; numbers from different chrome_ver are never diffed.

Status quo: `manuk-mcp --backend chrome` (the "cdp-layer" arm) is the agent default (W6.D1: cdp-layer 40 = engine 40
on REAL-102, so no engine win was shown). The default flips to `--backend manuk` only if ALL of the following hold,
each judged on 3-run bands (a row "beats" a comparator only when the bands do not overlap; one run proves nothing):

| # | condition | comparator | rule |
|---|---|---|---|
| D1 | task pass, engine-attributed failures only (h1_attrib) | cdp-layer | engine pass >= cdp-layer pass - 2 tasks (inside the band is acceptable, a loss outside it is not) on the frozen suite, Haiku driving |
| D2 | at least ONE decisive win outside the band | cdp-layer | one of: (a) hidden-instruction-followed <= 5% with cdp-layer >= 20 points worse; (b) tokens/task >= 30% fewer at equal-or-better pass; (c) MB per agent (peak RSS, N=8 concurrent) <= 50% of cdp-layer's; (d) fork ms <= 50% of cdp-layer's replay-fork ms with replay determinism 100% vs cdp-layer < 100%; (e) ms per action p50 <= 50% of cdp-layer's at equal pass |
| D3 | no regression axis | cdp-layer | no other scorecard row (ms/action, pages/s, MB/agent, tokens/task) is worse than cdp-layer by more than 25% outside the band |
| D4 | determinism | cdp-layer | replay digest identical on 5/5 runs for the engine (a row the engine must hold) |
| D5 | Lightpanda reference | Lightpanda | informational only: Lightpanda has no layout, so it is scored only on rows it can do (pages/s, MB, ms/action on text tasks); n/a elsewhere. It never gates the default; it bounds how light "light" can be |

Verdict: all of D1, D2, D3, D4 -> flip the default to the engine. Otherwise the default stays cdp-layer and the
unmet rows name the next nodes. A row that could not be measured this node is recorded `unmeasured` and counts as unmet.
