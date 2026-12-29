# FL.A5.e — B04 starts logged out; replay is identical on the shared profile

chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Binary: `manuk-mcp` built in release from a clean worktree at 64f424155
(sha256 df879d47…9b64). The same copy served every run below. The runs ran in parallel, each with its own manuk-mcp process
tree, profile and fixture server.

Change: B04 now starts with `goto logout` (`flows.PRECONDITION`). Its verify condition is unchanged.

| run (1,000 flows, one shared-profile process tree) | replay identical | crashes | hangs | replay gate |
|---|---|---|---|---|
| 1 | 1000/1000 | 0 | 0 | PASS |
| 2 | 1000/1000 | 0 | 0 | PASS |
| 3 | 1000/1000 | 0 | 0 | PASS |
| mutant `--drop-precondition` | 982/1000 (18 mismatches, all B04) | 0 | 0 | RED |

Other controls: `soak.py --selftest` exits 0. `--flows 120 --mutate-random B01` gives 1 mismatch that the server log does not
explain: replay gate RED, exit 1. `run.py --only B04 --runs 1` (fresh profile): manuk PASS, Playwright+Chrome PASS.

Also observed, not part of the gate: functional pass 96.3% and RSS slope +0.96 / +0.87 / +0.85 MB per 100 flows in runs 1-3.

Data: `a5e-run{1,2,3}-{flows.tsv,summary.json}`, `a5e-mutant-{flows.tsv,summary.json}`.
