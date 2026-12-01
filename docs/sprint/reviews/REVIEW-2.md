# REVIEW-2 — audit of f8f039b9..6b74eab0 (review only, no engine change, no wall run)

Checks: (1) test seams reachable in shipped builds, (2) security regressions, (3) claims without band/chrome_ver/scorecard row, (4) promised follow-ups missing from GRAPH.tsv, (5) stray files, (6) owner constraints.

Verdicts (one per landed node):
- W7.A1: ok (A1.a/A1.b present)
- W7.A2: ok (chrome_ver, 10-run bands, fork ms/MB vs Chrome named)
- W7.A3: follow-up REVIEW.2.a (adds a new `MANUK_CDP_MUTATE=no-sign` branch to the env-read `mutated()` in shipped manuk-mcp; see finding 1)
- W7.A4: ok (pre-registered before rows; C4 not-won stated, A4.a present)
- W7.H2: ok (H2.a present; fixtures stated as synthetic)
- W7.H4: ok (no engine score stated plainly; H4.a/b present; chrome_ver present)
- W7.H9: ok (gesture gate + egress + redact; H9.a-d present; vault fails closed on a locked keyring)
- W7.I1.a: ok (6 runs, top-5 identity red stated explicitly, chrome_ver present)
- W7.J0: ok (chrome_ver present; mutant checks)
- W7.O1: ok (forbid(unsafe_code); O1.a present)
- W7.P3: ok (bar-not-met stated; bands not separated stated; P3.a/b present; chrome_ver present)
- W7.R2: ok (no layout change made; chrome_ver, 3 runs)
- W7.S2.a: ok (tick wall green)
- W7.S2.b: ok (local release path; no publish)
- W7.S4: ok (JIT mode env only read when no binary called set_mode; all shipping binaries set it; measured, no secrets)
- W7.S6: follow-up REVIEW.2.b (see finding 2; S6.a/S6.b present)
- W7.T0: ok (criteria checked unchanged by script)
- W7.T1: ok (3-run bands, win bars pre-registered)
- W7.T2: ok (loses perf rows stated plainly; T2.a/b present)
- W7.W1: ok (single wpt.fyi revision, W1.a present; 44.4% stated against three browsers)
Also in range, not in the request list, spot-checked: W7.H3/H7/H8/J1/R3 (BLOCKED nodes carry follow-ups H3.a, H7.a-d, H8.a-f, J1.a/b, R3.a/b, all present), REVIEW.1.a (feature gate-mutation).

Findings:
1. SECURITY (check 1): `mutated()` at mcp/src/cdp.rs:1670 reads `MANUK_CDP_MUTATE` in every build. Values `no-sign`, `no-taint`, `no-revalidate`, `no-remount`, `webmcp-no-taint`, `webmcp-no-bridge` switch off Web Bot Auth signing, the hidden-text taint discipline and revalidation in a shipped manuk-mcp, for anyone who controls its environment. Same class as REVIEW.1.a, which fixed only the net/session seams. -> REVIEW.2.a.
2. SECURITY (check 2, latent): `manuk-renderer --no-sandbox` and the `enter_partial` probe arguments (isolation/src/bin/manuk-renderer.rs:88) exist in the shipped renderer. Not reachable now: the broker never passes them and the renderer is not wired into the shell or agent. They become a sandbox-off switch once wired. -> REVIEW.2.b (deps W7.S6.a).
3. Clean: no secrets/tokens in the range diff (the `bearer`/`sk-` grep hits are EasyList domains and a CSS selector); no `--no-sandbox` in product launch paths; SUCCESS.md untouched; working tree has only the three sprint ledger files modified, nothing untracked; no owner workloads touched.
4. Acceptable diagnostics: MANUK_A11Y_DUMP (writes the sent tree to a path), MANUK_ISO_OUT (test), MANUK_IMG_LOG, MANUK_LEAN_SVG_PROBE=0, MANUK_CONTENT_BLOCK=0 (user opt-out of ad blocking, privacy-only), MANUK_STATE (vault dir), MANUK_JIT_MODE (see S4 verdict).
