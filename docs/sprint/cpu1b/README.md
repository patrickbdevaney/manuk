# CPU.1.b — navigate cost of table fixtures (chrome_ver=145.0.7632.116) — DONE by measurement, no engine change landed

Re-run on main ccb3b5c72 (host load1 ~3-4), `docs/sprint/cpu1/bench.py` (fresh `manuk-mcp --deterministic --backend engine`, cpu-s of process tree), 3 runs each (`after-main-ccb3b5c72.txt`):
* t1500 nav 0.30-0.32 cpu-s (bar <= 0.5: met; earlier BLOCKED run saw 0.67-0.75 at host load ~20 — host noise inflated it)
* t3000 nav 0.61, t6000 nav 1.33-1.41 => 6000/3000 = 2.25x (bar <= 2.3x: met, 2.0-2.25 across runs; was 2.7x in CPU.1)
* Candidate change tried: `note_cascade_current` at end of `from_dom` for all-inline-`<style>` pages (skips the identical 3rd cascade+layout).
  Interleaved 10-pair A/B (mutant env MANUK_NO_LOAD_CASCADE_NOTE=1 vs change; `nav1500-paired.txt`): median nav 0.31 vs 0.31, delta 0.00 cpu-s.
  Not landed: no measured benefit (CPU.1.b.a's >=0.08 cpu-s bar is not reachable). Reverted; worktree removed.
* Gate's byte-identity / mutant clauses are N/A: no engine change.
