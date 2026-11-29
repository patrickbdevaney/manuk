# RENDER-HEADROOM (W7.I1) — real-site render re-baselined on the CORS-corrected oracle

chrome_ver=145.0.7632.116 · runs=3 · corpus docs/bench/corpus-crux-trend.txt (200 sites) · instrument scripts/tri-sweep.sh --no-m2 --no-a11y (M1 only) · analysis scripts/render-headroom.py

## Headline (reachable sites only; unreachable/bot-wall/timeouts are excluded from these means and counted below)

| run | reachable (scored) | shape>=0.75 count | mean shape | mean visual | mean coverage |
|---|---|---|---|---|---|
| 1 (tri-sweep-20261128-185109.tsv) | 96 | 61 | 0.7317 | 58.3596 | 0.8330 |
| 2 (tri-sweep-20261128-191659.tsv) | 101 | 63 | 0.7343 | 57.2926 | 0.8554 |
| 3 (tri-sweep-20261128-194316.tsv) | 94 | 54 | 0.7274 | 59.8193 | 0.8204 |

- **shape>=0.75 count: 59.3 of reachable 97.0 (per-run [61, 63, 54]; band 54..63)**
- **mean visual: 58.4905 (band 57.29..59.82)**; mean shape 0.7311 (band 0.7274..0.7343); mean coverage 0.8362 (band 0.8204..0.8554)
- CSS declared-feature data exists for 112/112 scored sites (stylesheets fetched once, reused for all runs; features = declared in parsed CSS, not 'decided layout' — chromestatus has the same caveat).

## Ranked mechanism table

score = chromestatus share/100 × P(site shape<0.75 | feature declared) × mean(1−shape | declared). Run-1 ordering shown; per-run rank in the last columns. 'excess' = mean loss with feature minus without (≈0 means the feature is just riding along on every page).

| rank | mechanism | chromestatus % | n sites (run1) | P(wrong) | mean shape loss | excess loss | score (band over runs) | rank r1/r2/r3 |
|---|---|---|---|---|---|---|---|---|
| 1 | unicode-range | 46.0 | 24 | 0.58 | 0.457 | +0.251 | 0.1095..0.1347 | 1/1/1 |
| 2 | position:absolute/fixed | 91.6 | 88 | 0.36 | 0.277 | +0.105 | 0.09227..0.1086 | 2/2/2 |
| 3 | box-sizing | 85.8 | 85 | 0.38 | 0.283 | +0.132 | 0.09156..0.1079 | 3/3/3 |
| 4 | transform | 85.1 | 83 | 0.36 | 0.277 | +0.068 | 0.08535..0.1014 | 4/5/5 |
| 5 | overflow | 87.2 | 86 | 0.36 | 0.270 | +0.021 | 0.08502..0.1005 | 5/6/7 |
| 6 | z-index | 86.8 | 86 | 0.36 | 0.270 | +0.021 | 0.08463..0.1 | 6/7/8 |
| 7 | white-space | 82.2 | 82 | 0.37 | 0.280 | +0.082 | 0.08427..0.1018 | 7/12/4 |
| 8 | min-height | 81.6 | 85 | 0.36 | 0.281 | +0.111 | 0.08363..0.09888 | 8/9/9 |
| 9 | max-width | 83.7 | 89 | 0.36 | 0.276 | +0.111 | 0.08318..0.09783 | 9/10/10 |
| 10 | @font-face src | 71.5 | 71 | 0.38 | 0.299 | +0.118 | 0.08131..0.1005 | 10/11/6 |
| 11 | flex-shrink | 64.5 | 58 | 0.41 | 0.296 | +0.070 | 0.07902..0.08468 | 11/13/16 |
| 12 | display:flex | 72.3 | 84 | 0.38 | 0.286 | +0.144 | 0.07887..0.09039 | 12/15/12 |
| 13 | letter-spacing | 69.6 | 75 | 0.39 | 0.287 | +0.087 | 0.07733..0.08865 | 13/8/14 |
| 14 | inset | 49.8 | 31 | 0.48 | 0.315 | +0.069 | 0.07595..0.09575 | 14/4/11 |
| 15 | font-display | 54.4 | 51 | 0.43 | 0.307 | +0.082 | 0.07197..0.09025 | 15/14/13 |
| 16 | flex-grow | 59.2 | 51 | 0.41 | 0.288 | +0.043 | 0.07032..0.08044 | 16/19/19 |
| 17 | gap | 68.2 | 68 | 0.37 | 0.277 | +0.031 | 0.06956..0.08205 | 17/17/18 |
| 18 | vertical-align | 81.5 | 76 | 0.33 | 0.259 | -0.043 | 0.06954..0.08681 | 18/18/15 |
| 19 | clip-path | 48.9 | 29 | 0.45 | 0.305 | +0.053 | 0.06685..0.08373 | 19/16/17 |
| 20 | grid-auto-flow | 19.9 | 14 | 0.71 | 0.464 | +0.229 | 0.04368..0.06592 | 20/37/40 |
| 21 | mask-image | 33.6 | 20 | 0.50 | 0.383 | +0.145 | 0.05886..0.07556 | 21/29/22 |
| 22 | text-overflow | 66.8 | 65 | 0.35 | 0.265 | -0.009 | 0.06028..0.0775 | 22/26/21 |
| 23 | flex-basis | 45.8 | 36 | 0.44 | 0.307 | +0.061 | 0.06026..0.07815 | 23/27/20 |
| 24 | flex-wrap | 71.0 | 72 | 0.33 | 0.259 | -0.038 | 0.06124..0.07271 | 24/22/23 |
| 25 | object-fit | 58.1 | 59 | 0.36 | 0.285 | +0.042 | 0.05885..0.07408 | 25/20/25 |
| 26 | -webkit-box | 51.3 | 35 | 0.40 | 0.286 | +0.028 | 0.05876..0.06128 | 26/28/30 |
| 27 | word-break | 58.1 | 60 | 0.37 | 0.274 | +0.016 | 0.0584..0.07366 | 27/21/24 |
| 28 | align-self | 56.9 | 45 | 0.36 | 0.282 | +0.026 | 0.05707..0.06569 | 28/25/28 |
| 29 | -webkit-line-clamp | 46.0 | 22 | 0.41 | 0.296 | +0.036 | 0.05578..0.06133 | 29/24/33 |
| 30 | grid-area | 28.6 | 17 | 0.59 | 0.327 | +0.071 | 0.0481..0.05506 | 30/36/37 |
| 31 | filter | 56.8 | 65 | 0.35 | 0.269 | +0.003 | 0.05412..0.06925 | 31/23/26 |
| 32 | scroll-snap-type | 22.4 | 15 | 0.67 | 0.361 | +0.110 | 0.04044..0.05504 | 32/39/38 |
| 33 | grid-template-areas | 21.8 | 11 | 0.73 | 0.331 | +0.071 | 0.04264..0.05255 | 33/38/39 |
| 34 | order | 44.0 | 45 | 0.40 | 0.291 | +0.042 | 0.04828..0.05703 | 34/35/35 |
| 35 | float | 71.2 | 70 | 0.30 | 0.225 | -0.161 | 0.04801..0.06023 | 35/32/31 |
| 36 | display:grid | 52.2 | 55 | 0.35 | 0.262 | -0.014 | 0.04732..0.05869 | 36/31/34 |
| 37 | container-type | 26.0 | 9 | 0.56 | 0.312 | +0.048 | 0.04505..0.06919 | 37/30/27 |
| 38 | clear | 58.4 | 59 | 0.31 | 0.237 | -0.081 | 0.04225..0.0563 | 38/34/36 |
| 39 | aspect-ratio | 42.4 | 32 | 0.34 | 0.265 | -0.005 | 0.03864..0.06362 | 39/40/29 |
| 40 | backdrop-filter | 39.2 | 16 | 0.31 | 0.300 | +0.038 | 0.03677..0.05977 | 40/33/32 |
| 41 | zoom | 31.0 | 22 | 0.23 | 0.199 | -0.091 | 0.01331..0.0146 | 41/42/42 |
| 42 | table-layout | 20.1 | 27 | 0.26 | 0.228 | -0.056 | 0.01189..0.01641 | 42/41/41 |
| 43 | column-count | 8.1 | 18 | 0.22 | 0.172 | -0.118 | 0.003104..0.003615 | 43/43/43 |

## Top-5 repeatability

top-5 set identical in all 3 runs: **False**
- run 1: box-sizing, overflow, position:absolute/fixed, transform, unicode-range
- run 2: box-sizing, inset, position:absolute/fixed, transform, unicode-range
- run 3: box-sizing, position:absolute/fixed, transform, unicode-range, white-space

## Secondary ranking: excess score (added after seeing that the primary ranking is dominated by near-universal features)

xscore = chromestatus/100 × P(wrong | declared) × max(excess loss, 0). Excess loss removes the loss every page carries regardless of the feature. This ranking was defined AFTER run 1 was read; it is reported beside the primary one and does not replace it.

| rank | mechanism | chromestatus % | n (run1) | P(wrong) | excess loss | xscore (band) | rank r1/r2/r3 |
|---|---|---|---|---|---|---|---|
| 1 | unicode-range | 46.0 | 24 | 0.58 | +0.251 | 0.0548..0.06733 | 1/1/1 |
| 2 | box-sizing | 85.8 | 85 | 0.38 | +0.132 | 0.04273..0.05207 | 2/2/2 |
| 3 | display:flex | 72.3 | 84 | 0.38 | +0.144 | 0.0301..0.03979 | 3/8/7 |
| 4 | position:absolute/fixed | 91.6 | 88 | 0.36 | +0.105 | 0.03148..0.05019 | 4/4/6 |
| 5 | max-width | 83.7 | 89 | 0.36 | +0.111 | 0.0295..0.04981 | 5/5/8 |
| 6 | min-height | 81.6 | 85 | 0.36 | +0.111 | 0.03295..0.04247 | 6/6/5 |
| 7 | grid-auto-flow | 19.9 | 14 | 0.71 | +0.229 | 0.01252..0.03253 | 7/19/18 |
| 8 | @font-face src | 71.5 | 71 | 0.38 | +0.118 | 0.0321..0.04204 | 8/7/3 |
| 9 | white-space | 82.2 | 82 | 0.37 | +0.082 | 0.02385..0.03613 | 9/14/4 |
| 10 | mask-image | 33.6 | 20 | 0.50 | +0.145 | 0.02041..0.02616 | 10/16/11 |
| 11 | letter-spacing | 69.6 | 75 | 0.39 | +0.087 | 0.02168..0.05162 | 11/3/13 |
| 12 | transform | 85.1 | 83 | 0.36 | +0.068 | 0.01852..0.02809 | 12/11/15 |
| 13 | font-display | 54.4 | 51 | 0.43 | +0.082 | 0.01921..0.03313 | 13/10/10 |
| 14 | flex-shrink | 64.5 | 58 | 0.41 | +0.070 | 0.007291..0.02647 | 14/12/21 |
| 15 | inset | 49.8 | 31 | 0.48 | +0.069 | 0.01668..0.03353 | 15/9/9 |

top-5 set identical in all 3 runs (excess ranking): **False**
- run 1: box-sizing, display:flex, max-width, position:absolute/fixed, unicode-range
- run 2: box-sizing, letter-spacing, max-width, position:absolute/fixed, unicode-range
- run 3: @font-face src, box-sizing, min-height, unicode-range, white-space

## Findings and caveats (read before using the table)

- **Gate status, stated plainly: the "top 5 repeat across runs" part is only partly met.** Primary ranking: 4 of the top 5 (box-sizing, position:absolute/fixed, transform, unicode-range) are identical in all 3 runs; the 5th slot moves (overflow / inset / white-space), because near-universal declarations (overflow, z-index, white-space, min-height, max-width ≈ 82–87% of pages) score within noise of each other. Excess ranking: only unicode-range, box-sizing and (rank ≤8) position/max-width repeat. The strict set-equality check (`--check`) is RED on both rankings; the instrument can go red (selftest: identical runs → stable, shuffled shapes → unstable).
- **Only the declared-in-CSS signal is measured**, not whether the feature decided a wrong box. Ubiquitous features (box-sizing, overflow, z-index, flex) are largely proxies for "a modern, CSS-heavy page", which is why `excess loss` is printed. The one feature that is both low-ubiquity (24 of 112 scored sites) and has a large excess loss (+0.25, rank 1 in all 3 runs on both rankings) is **`unicode-range`** (subsetted webfaces — Google-Fonts-style pages). That is the strongest actionable lead; `grid-auto-flow` (+0.23, n=14) and `mask-image` (+0.15) are next but with n<25 their ranks flip between runs.
- **Reachability is the bigger problem than any mechanism.** Only 94–101 of 200 sites were scored per run (OK); the rest: TIMEOUT 36–44, BOTWALL 27–30, EMPTY 24–28, NAVFAIL 4, CRASH 3–4, BLANK 2–3. The host ran at load average ~45 during the sweep with `--m1-timeout 60 --jobs 4`, so some of the TIMEOUTs are contention, not engine. Headline numbers are over reachable sites only (a site that never scores is not averaged in); the 3–4 CRASH rows per run are engine-side and unexcused.
- Headline: shape>=0.75 on 54–63 of ~97 scored sites (mean 59.3, band 54..63); mean visual 58.49 (band 57.29..59.82); mean shape 0.7311; mean coverage 0.8362. All three runs: chrome_ver=145.0.7632.116, corpus docs/bench/corpus-crux-trend.txt, binary target/release/manuk-wpt built Nov 26 (no engine change since).
- Feature declarations come from one fetch of each site's stylesheets (render-headroom-css.py, ≤12 sheets, run-1 HTML) reused for all 3 runs, so presence is identical across runs and only shape varies.
- Raw per-site rows: docs/bench/tri-sweep-20261128-{185109,191659,194316}.tsv. Reproduce: `scripts/tri-sweep.sh --corpus docs/bench/corpus-crux-trend.txt --no-m2 --no-a11y --jobs 4 --m1-timeout 60` ×3, `scripts/render-headroom-css.py ISO_DIR CSS_DIR`, `scripts/render-headroom.py --runs … --css CSS_DIR --out docs/sprint/w7/RENDER-HEADROOM.md`.
