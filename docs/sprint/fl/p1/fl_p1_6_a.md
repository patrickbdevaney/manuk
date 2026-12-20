# FL.P1.6.a — cap the SpiderMonkey JS Helper threads per agent (chrome_ver=145.0.7632.116)

Verdict: **BLOCKED, null result.** Capping the helper pool (8 stock "JS Helper" threads -> 1 embedder thread,
MANUK_JS_HELPERS=1, engine/js/src/sm/forkpool.rs) does not lower an agent's memory by anything near the 1.5 MB bar.

## Gate run (2026-12-19, same release binary for both arms, interleaved, R=3 -> 6 reps)
`systemd-run --user --scope python3 -I bench/conc/fl_d1_2_ab.py 3 50` (the fl_p1_6-style A/B; arm on = 1 helper,
off = stock pool). Bar: N=5 /heavy PSS bands disjoint with gap (off.min - on.max) >= 1.5 MB.

| arm | PSS/agent N=5 /heavy, MB | threads | navigate p50 tiny, ms |
|---|---|---|---|
| on (1 helper) | 73.469 [73.407-73.511] | 6 | 1.043 [0.999-1.064] |
| off (stock 8) | 73.600 [73.511-73.641] | 13 | 1.060 [1.022-1.084] |

gap = 73.511 - 73.511 = 0.00 MB (means differ by 0.13 MB) -> **FAIL** (bar 1.5). Bands touch, not disjoint.

Mutant (`--mutate`, on arm forced to stock pool): on(mutant) 13 threads, 73.513 [73.294-73.633] MB vs off
73.617 [73.527-73.655]; threads_on_le_8 FAIL -> the gate goes red when the cap is removed.

## Attribution (previous invocation, /proc/PID/smaps)
Stack-like anonymous mappings: 76 KB PSS total at 14 threads (8 helpers) vs 92 KB at 7 threads (1 helper):
helper stacks are ~0.1 MB; helper-owned arenas are not separable from the shared JS heap. Consistent with FL.D1.2
(gap 0.07 MB) and this run (0.13 MB mean).

## Side observation (not this node's bar)
The same script measured 43.4 MB/agent under FL.D1.2 and FL.P1.6; with target/release/manuk-mcp of 19:25 today it
measures 73.5 MB/agent (+30 MB). Both arms moved together, so the A/B is valid, but the absolute rise needs a
rebuild-at-HEAD re-measure and, if it persists, a bisect: FL.P1.6.a.a.

Raw rows:
```
chrome_ver	rep	metric	arm	value
145.0.7632.116	1	threads	on	6 (JS Helper 1)
145.0.7632.116	1	threads	off	13 (JS Helper 8)
145.0.7632.116	1	mb_per_agent_n5_heavy	on	73.41
145.0.7632.116	1	mb_per_agent_n5_heavy	off	73.63
145.0.7632.116	1	navigate_p50_ms_n50	on	1.057
145.0.7632.116	1	navigate_p50_ms_n50	off	1.075
145.0.7632.116	2	threads	off	13 (JS Helper 8)
145.0.7632.116	2	threads	on	6 (JS Helper 1)
145.0.7632.116	2	mb_per_agent_n5_heavy	off	73.64
145.0.7632.116	2	mb_per_agent_n5_heavy	on	73.48
145.0.7632.116	2	navigate_p50_ms_n50	off	1.084
145.0.7632.116	2	navigate_p50_ms_n50	on	0.999
145.0.7632.116	3	threads	on	6 (JS Helper 1)
145.0.7632.116	3	threads	off	13 (JS Helper 8)
145.0.7632.116	3	mb_per_agent_n5_heavy	on	73.45
145.0.7632.116	3	mb_per_agent_n5_heavy	off	73.64
145.0.7632.116	3	navigate_p50_ms_n50	on	1.021
145.0.7632.116	3	navigate_p50_ms_n50	off	1.056
145.0.7632.116	4	threads	off	13 (JS Helper 8)
145.0.7632.116	4	threads	on	6 (JS Helper 1)
145.0.7632.116	4	mb_per_agent_n5_heavy	off	73.51
145.0.7632.116	4	mb_per_agent_n5_heavy	on	73.51
145.0.7632.116	4	navigate_p50_ms_n50	off	1.062
145.0.7632.116	4	navigate_p50_ms_n50	on	1.058
145.0.7632.116	5	threads	on	6 (JS Helper 1)
145.0.7632.116	5	threads	off	13 (JS Helper 8)
145.0.7632.116	5	mb_per_agent_n5_heavy	on	73.48
145.0.7632.116	5	mb_per_agent_n5_heavy	off	73.63
145.0.7632.116	5	navigate_p50_ms_n50	on	1.059
145.0.7632.116	5	navigate_p50_ms_n50	off	1.022
145.0.7632.116	6	threads	off	13 (JS Helper 8)
145.0.7632.116	6	threads	on	6 (JS Helper 1)
145.0.7632.116	6	mb_per_agent_n5_heavy	off	73.55
145.0.7632.116	6	mb_per_agent_n5_heavy	on	73.48
145.0.7632.116	6	navigate_p50_ms_n50	off	1.060
145.0.7632.116	6	navigate_p50_ms_n50	on	1.064
145.0.7632.116	summary	mb_per_agent_n5_heavy	on	73.469 [73.407-73.511] MB
145.0.7632.116	summary	navigate_p50_ms_n50	on	1.043 [0.999-1.064] ms
145.0.7632.116	summary	threads_total	on	6 max, 6 min
145.0.7632.116	summary	mb_per_agent_n5_heavy	off	73.600 [73.511-73.641] MB
145.0.7632.116	summary	navigate_p50_ms_n50	off	1.060 [1.022-1.084] ms
145.0.7632.116	summary	threads_total	off	13 max, 13 min
145.0.7632.116	check	threads_on_le_8	PASS
145.0.7632.116	check	threads_off_stock	FAIL
145.0.7632.116	check	mb_disjoint_lower	FAIL
145.0.7632.116	check	p50_not_worse	PASS
145.0.7632.116	verdict	FL.D1.2	FAIL
--- mutate ---
chrome_ver	rep	metric	arm	value
145.0.7632.116	1	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	1	threads	off	13 (JS Helper 8)
145.0.7632.116	1	mb_per_agent_n5_heavy	on(mutant)	73.53
145.0.7632.116	1	mb_per_agent_n5_heavy	off	73.64
145.0.7632.116	1	navigate_p50_ms_n50	on(mutant)	1.103
145.0.7632.116	1	navigate_p50_ms_n50	off	1.058
145.0.7632.116	2	threads	off	13 (JS Helper 8)
145.0.7632.116	2	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	2	mb_per_agent_n5_heavy	off	73.65
145.0.7632.116	2	mb_per_agent_n5_heavy	on(mutant)	73.29
145.0.7632.116	2	navigate_p50_ms_n50	off	1.047
145.0.7632.116	2	navigate_p50_ms_n50	on(mutant)	1.086
145.0.7632.116	3	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	3	threads	off	13 (JS Helper 8)
145.0.7632.116	3	mb_per_agent_n5_heavy	on(mutant)	73.59
145.0.7632.116	3	mb_per_agent_n5_heavy	off	73.65
145.0.7632.116	3	navigate_p50_ms_n50	on(mutant)	1.089
145.0.7632.116	3	navigate_p50_ms_n50	off	1.163
145.0.7632.116	4	threads	off	13 (JS Helper 8)
145.0.7632.116	4	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	4	mb_per_agent_n5_heavy	off	73.62
145.0.7632.116	4	mb_per_agent_n5_heavy	on(mutant)	73.56
145.0.7632.116	4	navigate_p50_ms_n50	off	1.062
145.0.7632.116	4	navigate_p50_ms_n50	on(mutant)	1.072
145.0.7632.116	5	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	5	threads	off	13 (JS Helper 8)
145.0.7632.116	5	mb_per_agent_n5_heavy	on(mutant)	73.63
145.0.7632.116	5	mb_per_agent_n5_heavy	off	73.61
145.0.7632.116	5	navigate_p50_ms_n50	on(mutant)	1.086
145.0.7632.116	5	navigate_p50_ms_n50	off	1.086
145.0.7632.116	6	threads	off	13 (JS Helper 8)
145.0.7632.116	6	threads	on(mutant)	13 (JS Helper 8)
145.0.7632.116	6	mb_per_agent_n5_heavy	off	73.53
145.0.7632.116	6	mb_per_agent_n5_heavy	on(mutant)	73.47
145.0.7632.116	6	navigate_p50_ms_n50	off	1.023
145.0.7632.116	6	navigate_p50_ms_n50	on(mutant)	1.057
145.0.7632.116	summary	mb_per_agent_n5_heavy	on(mutant)	73.513 [73.294-73.633] MB
145.0.7632.116	summary	navigate_p50_ms_n50	on(mutant)	1.082 [1.057-1.103] ms
145.0.7632.116	summary	threads_total	on(mutant)	13 max, 13 min
145.0.7632.116	summary	mb_per_agent_n5_heavy	off	73.617 [73.527-73.655] MB
145.0.7632.116	summary	navigate_p50_ms_n50	off	1.073 [1.023-1.163] ms
145.0.7632.116	summary	threads_total	off	13 max, 13 min
145.0.7632.116	check	threads_on_le_8	FAIL
145.0.7632.116	check	threads_off_stock	FAIL
145.0.7632.116	check	mb_disjoint_lower	FAIL
145.0.7632.116	check	p50_not_worse	PASS
145.0.7632.116	verdict	FL.D1.2	FAIL
```
