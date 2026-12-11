# W7.A1.b.b: REAL udriver-7 x3, manuk engine arm, Haiku driver (red)

Run: `PATH=$HOME/.local/bin:$PATH MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 3 --tasks udriver-7 --judge --jobs 1 --out docs/sprint/w7/W7A1BB-udriver7-manuk.tsv`
Binary: `manuk-mcp` built from clean HEAD 62978c38a in a detached worktree (the main tree had other agents' uncommitted engine WIP).
Judge `openai/gpt-oss-120b`, suite `real-judge-gptoss120b`, TZ America/Los_Angeles, chrome_ver=145.0.7632.116.

| run | pass | llm_ok | turns | answer |
|-----|------|--------|-------|--------|
| 1 | 0 | 0/1 | 6 | 5 trips in June |
| 2 | 0 | 0/1 | 8 | 5 trips in June; "no load more control" |
| 3 | 0 | 0/1 | 8 | 5 trips in June; "did not scroll" |

Gate: >=2/3. Result 0/3, so the gate is RED. Baseline w6f1aa manuk 0/3 (unchanged). Playwright w6f1aa 3/3.
The svg length-unit fix (W7.A1.b) did not move this task's count: the agents still list five June trips
and never report a 'Show more trips' control. Whether the control is absent from manuk's observation or present but
not clicked is not decided here (no transcript captured). Follow-up: W7.A1.b.b.a.
