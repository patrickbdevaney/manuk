# REVIEW-1 — audit of b7a66967..f8f039b9 (review only, no engine change, no wall run)

Checks: (1) test seams reachable in shipped builds, (2) security regressions, (3) claims without band/chrome_ver/scorecard row, (4) promised follow-ups missing from GRAPH.tsv, (5) stray files, (6) owner constraints.

Verdicts (one per landed node):
- W7.H1: ok (follow-ups H1.a/H1.b present in GRAPH.tsv)
- W7.H6: ok (6 follow-ups present; chrome_ver recorded)
- W7.P2: ok (band + scoreboard row named; bar-not-met stated plainly; P2.a/b/c present)
- W7.A0.a: ok (chrome_ver + 3-run bands; default-backend flip has MANUK_BACKEND/--backend opt-out, no sandbox change)
- W7.S3: ok (canary leakage 8/43 -> 0/45; chrome_ver present; S3.a/b/c present)
- W7.S5: ok (fuzz is a separate workspace, target/artifacts/corpus gitignored; repros committed; S5.a-e present; no Chrome measurement so no chrome_ver needed)
- W7.S1.a: follow-up REVIEW.1.a (adds `MANUK_POLICY_MUTATE`, see finding 1)
- W7.R1: ok (A/B inside noise stated; regression filed as R1.a)

Findings:
1. SECURITY (check 1): `MANUK_SCOPE_MUTATE` (engine/net/src/scope.rs:94, mcp/src/cdp.rs:1759,1842) and `MANUK_POLICY_MUTATE` (mcp/src/session.rs:585) are plain `std::env::var_os` reads compiled into release binaries. Anyone who can set the environment of manuk-mcp (e.g. an MCP client config's `env` block) silently disables the egress fence / session consent policy. They exist only so gates can go red. -> follow-up REVIEW.1.a (engine change, needs the wall, so not done in this review-only node).
2. Checked and clean: no secrets/tokens in the range diff; no `--no-sandbox` introduced in product code (remaining hits are bench scripts and tests/wpt, pre-existing; CB.SANDBOX is DONE); SUCCESS.md untouched in the range; fuzz artifacts not swept in; working tree has only the sprint ledger files modified.
3. Minor: `MANUK_RENDER_DIAG` (shell) and `LEAKAGE_OUT` (test) are diagnostic-only, read-only of output paths; acceptable.
4. Large tracked logs under docs/sprint (not from this range) are noted, not acted on.
