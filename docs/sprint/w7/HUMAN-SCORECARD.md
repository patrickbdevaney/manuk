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
