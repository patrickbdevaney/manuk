# W7.A1.a: REAL gocalendar-6 x3, manuk engine arm, Haiku driver

Run: `python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 3 --tasks gocalendar-6 --judge --jobs 1`
(judge `openai/gpt-oss-120b`, suite `real-judge-gptoss120b`, TZ America/Los_Angeles, release `manuk-mcp` rebuilt at HEAD b4c7d60f).
chrome_ver=145.0.7632.116 (= $MANUK_CHROME_PIN). Raw rows: `W7A1A-gocalendar6-manuk.tsv`.

| run | pass | llm_boolean evals | state_ok | turns |
|-----|------|-------------------|----------|-------|
| 1   | 0    | 1/2               | 1        | 14    |
| 2   | 1    | 2/2               | 1        | 15    |
| 3   | 1    | 2/2               | 1        | 14    |

Pass count 2/3 (task pass = all evals pass; same rule as w6f1aa). Gate: >=2/3, baseline w6f1aa manuk 0/3, Playwright 2/3 (w6f1aa-playwright.tsv: 1,1,0).
Gate met. Result is a pass count on n=3 only; the band is not established.

Caveat: all three agent answers say Work was already Peacock before the run. The judge graded run 1's Work eval as false
while passing runs 2 and 3 on the same state, so one run's verdict is judge-sensitive. Run 1 is kept as a fail; not re-judged.

Red-capability: the same harness, judge and suite recorded 0/3 for this task at w6f1aa (pre-fix), so the pass rule can go red.
