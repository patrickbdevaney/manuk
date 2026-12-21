# FL.H3.3 paired scorecard A/B (chrome_ver=145.0.7632.116)

Arms: `base` = release `manuk` built 2026-12-20 20:39 (before FL.H3.3; it also predates the ownjs-only commits
FL.D1.1.a.*, which the render path does not use); `new` = release `manuk` at ee04a9d1a (FL.H3.3 landed).
Interleaved per run (base r1, new r1, base r2, ...), one Chrome reference per site shared by every arm/run, frozen
rubric from scripts/human-scorecard.py. Driver: scripts/h33-scorecard-ab.sh. Corpus: docs/sprint/fl/h33/ab-corpus.tsv =
the 4 target sites + every 10th corpus site (h10..h100) as controls, picked before the run. Raw lines: ab-lines.txt.

| site | base r1-r3 | new r1-r3 |
|---|---|---|
| h15 dailymotion | degraded x3 | degraded x3 |
| h19 proton | degraded x3 | degraded x3 |
| h34 mastodon | degraded x3 | **usable x3** |
| h45 irs | degraded x3 | degraded x3 |
| 10 controls | identical class per site in all 6 arm-runs (usable 2, degraded 2, broken 3, noref 3) | same |

**Verdict against the pre-registered bar (>=2 of 4 out of degraded in >=2 of 3 runs): NOT MET (1 of 4).**
Other sites not worse: met (0 of 10 controls changed class).

Why h19/h45/h15 did not move (console, one render each arm, same day):
- h19 proton: base logs `e.headers.set is not a function` x5 and 8 unhandled rejections; new logs neither.
  Only React error #418 (hydration text mismatch) remains; D=37.7 unchanged, so the census mechanism (missing API)
  was real but was not what made the page degraded.
- h45 irs: base logs `relList is undefined`; new logs no script error at all; D=30.3 unchanged, so the
  degradation is layout/paint, not script.
- h15 dailymotion: `json()` on a non-JSON body already rejected with SyntaxError before the change (fixture
  g_h33_fetch_json_nonjson green on both sides); the live page varies run to run (one diagnostic render hit the
  fetch load budget with a 24 px content height), so its cause is unattributed.
