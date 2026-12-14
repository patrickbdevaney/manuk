# DRIVE.2: agent-drive ratchet closed (2026-12-14)

Stop rule (node DRIVE.2): manuk >= 0.90x Chrome+Playwright on every slice AND no cause costs manuk a task.
All numbers are copied from the DRIVE.0.a / DRIVE.1 reports (chrome_ver=145.0.7632.116); nothing was re-run, and
`drive0_report.py --check` was re-run on both DRIVE.0.a slices and exits 0.

| slice | manuk/Chrome ratio (3-run band) | source |
|---|---|---|
| own (40 tasks, after DRIVE.1) | 1.000-1.026 | docs/bench/drive1-parity.md |
| held-out (30 live) | 1.000-1.000 | docs/bench/drive0a-parity.md |
| external (14) | 1.083-1.300 | docs/bench/drive0a-parity.md |

Every slice is >= 0.90. No slice ratio regressed against its DRIVE.0 / DRIVE.0.a value.

## Largest remaining manuk failure causes (none is a manuk-only navigation or engine miss)

1. External X04, manuk 2/3, Playwright also misses: the answer says "27 March 2023", the verifier needs the literal
   "27 Mar 2023". Verifier format sensitivity, hits both arms. SUCCESS.md forbids tuning tasks to results, so it is left.
2. External X08 run 3 (manuk): "9,675 days" against needle "9675". Same formatting class, one run.
3. Own suite L09/L12 (DRIVE.1 failed rows): live quotes.toscrape.com answer drift in single runs, recorded in
   drive1-parity.md as not from that change; they did not recur at the ratio level (band 1.000-1.026).

Parked (cosmetic/verifier-format only, no engine fix to make): DRIVE.park.1 = answer-format normalisation in the
verifier (needs a SUCCESS.md-compatible, pre-registered change, so not done here).
No successor DRIVE.3 is appended: the ratchet has no cause left that costs manuk a task relative to Chrome.
