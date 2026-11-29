# HUMAN-SCORECARD (track H, W7.H0)

Re-run from one command: `scripts/human-scorecard.py` (3 runs, writes `target/human-scorecard/{rows.json,summary.txt}`).
Corpus: `docs/sprint/w7/human-corpus.tsv` (52 sites, 10 categories). Reference renderer: headless Chrome at
`$MANUK_CHROME_PIN` (`docs/sprint/CHROME_PIN`), same 1280x720 viewport, no --no-sandbox.

## Rubric (FROZEN before the first run — never tuned to results)

First viewport (1280x720) of the manuk engine (`manuk render`) vs the Chrome reference, both reduced to 64x36 gray.
- **broken**: engine exits non-zero or times out (60 s); or engine image is blank (>=99.5% one colour); or mean-abs-gray diff D > 60.
- **degraded**: not broken and not usable (25 < D <= 60, or ink ratio outside [0.5, 2.0]).
- **usable**: D <= 25 AND engine/Chrome ink-fraction ratio in [0.5, 2.0].
- **noref**: Chrome produced no usable reference (error or blank, e.g. a bot wall). Excluded from the usable % denominator and
  reported as its own count; engine failures on noref sites still count as broken only for error/blank.
Limits to state plainly: this is a visual-similarity proxy for "usable"; it does not test interaction, login, or below-the-fold.
Login pages (mail, banking) are scored as pages, not as completed logins.

Other rows (per site per run, then the median site per run, band = min-max over the 3 runs):
- scroll frame p95: `manuk frame-bench` — 60 viewport paints at evenly spaced scroll offsets (CPU raster `paint_scrolled`).
- cold start: wall seconds, process launch -> PNG written (fetch + layout + paint, includes network).
- MB per tab: resident MB reported by `manuk render`.

## Human view default
`manuk view-frame` / the shell human view default is the engine (`shell/tests/w6d1b_human_view.rs`; Chrome is opt-in
`--chrome-view` / `MANUK_HUMAN_VIEW=chrome`). `manuk browse` (the GUI) already runs the engine pipeline only.

Gate can go red: with a stub engine emitting white PNGs the harness reports broken 100% (checked 2026-11-28).

## Baseline result (2026-11-28, 3 runs, chrome_ver=145.0.7632.116, engine = target/release/manuk at this commit)
```
chrome_ver=145.0.7632.116 runs=3 sites=52

overall usable%: 26.7-28.9
overall degraded%: 33.3-33.3
overall broken%: 37.8-40.0
scored sites per run: [45, 45, 45]; no-reference sites: [7, 7, 7]

category usable% (min-max over runs) | n
banking-login  0-0 | 1
dev            33-33 | 6
docs-wiki      83-83 | 6
gov            0-0 | 5
mail-login     0-0 | 4
news           33-33 | 6
search         60-60 | 5
shopping       0-0 | 3
social         0-20 | 5
video          0-0 | 4

metric bands (min-max over runs of the per-run statistic)
scroll frame p95 ms (median site): 1.795-1.88
cold start s, process->PNG (median site): 1.085-1.3900000000000001
MB per tab (median site): 95.35-96.0
scroll frame p95 ms (worst site, all runs): 71.23
```
Reading: the engine is usable on a minority of this corpus today (overall usable 26.7-28.9%, broken 37.8-40.0%); docs/wiki and search are the only categories with a usable majority. No claim of parity is made; these are the baseline rows W7 Track H nodes must move. Per-site rows: target/human-scorecard/rows.json (not committed).

## W7.H1 (2026-11-28): measure the GUI load path; DOMContentLoaded/load now fire in the window
Finding: the baseline scored `manuk render` (streaming path: no deferred/async/module scripts, no lifecycle events), which is
NOT what the window runs. The window (`gui.rs`: prefetch -> blocking scripts -> paint -> deferred scripts) also never fired
`DOMContentLoaded`/`load` (every other load path does), so apps booted from those events stayed an empty root (Mastodon).
Changes: `manuk render --gui-path` mirrors the window pipeline (+ bounded settle); gui.rs fires both events after the deferred
pass; `scripts/human-scorecard.py` now measures `--gui-path` (`HUMAN_SCORECARD_LEGACY_RENDER=1` restores the old path).
Reduced-case gate: `shell/tests/w7h1_lifecycle_render.rs` (gui path 444px, default path is the red control).
Re-baseline on the GUI path, 3 runs, chrome_ver=145.0.7632.116 (docs/sprint/w7/HUMAN-SCORECARD-H1.txt): usable 25.0-26.1%,
degraded 27.1-30.4%, broken 43.5-47.9%. **This is NOT an improvement over the legacy-path band (usable 26.7-28.9, broken 37.8-40.0)
and the two numbers are different measurements.** Per-site diff vs the legacy run 1: gov.uk broken->usable, wellsfargo noref->usable,
mastodon now mounts (text 421 chars; Chrome reference was blank that run so it scores noref); 4 sites (duckduckgo, bbc, walmart,
h50) now exceed the 60 s timeout because a deferred-script pass spins CPU (duckduckgo: no `deferred done` in 90 s) and
yahoo/dailymotion/crates.io stay blank with no boot error. Follow-ups: W7.H1.a, W7.H1.b.
