# RENDER-HEADROOM (W7.I1) — real-site render re-baselined on the CORS-corrected oracle

chrome_ver=145.0.7632.116 · runs=6 · corpus docs/bench/corpus-crux-trend.txt (200 sites) · instrument scripts/tri-sweep.sh --no-m2 --no-a11y (M1 only) · analysis scripts/render-headroom.py

## Headline (reachable sites only; unreachable/bot-wall/timeouts are excluded from these means and counted below)

| run | reachable (scored) | shape>=0.75 count | mean shape | mean visual | mean coverage |
|---|---|---|---|---|---|
| 1 (tri-sweep-20261128-185109.tsv) | 96 | 61 | 0.7317 | 58.3596 | 0.8330 |
| 2 (tri-sweep-20261128-191659.tsv) | 101 | 63 | 0.7343 | 57.2926 | 0.8554 |
| 3 (tri-sweep-20261128-194316.tsv) | 94 | 54 | 0.7274 | 59.8193 | 0.8204 |
| 4 (tri-sweep-20261201-001926.tsv) | 106 | 59 | 0.6833 | 57.3309 | 0.8555 |
| 5 (tri-sweep-20261201-010115.tsv) | 105 | 63 | 0.7193 | 58.3367 | 0.8561 |
| 6 (tri-sweep-20261201-014318.tsv) | 110 | 63 | 0.7089 | 57.9149 | 0.8410 |

- **shape>=0.75 count: 60.5 of reachable 102.0 (per-run [61, 63, 54, 59, 63, 63]; band 54..63)**
- **mean visual: 58.1757 (band 57.29..59.82)**; mean shape 0.7175 (band 0.6833..0.7343); mean coverage 0.8436 (band 0.8204..0.8561)
- CSS declared-feature data exists for 119/120 scored sites (stylesheets fetched once, reused for all runs; features = declared in parsed CSS, not 'decided layout' — chromestatus has the same caveat).

## Ranked mechanism table

score = chromestatus share/100 × P(site shape<0.75 | feature declared) × mean(1−shape | declared). Run-1 ordering shown; per-run rank in the last columns. 'excess' = mean loss with feature minus without (≈0 means the feature is just riding along on every page).

| rank | mechanism | chromestatus % | n sites (run1) | P(wrong) | mean shape loss | excess loss | score (band over runs) | rank r1/r2/r3 |
|---|---|---|---|---|---|---|---|---|
| 1 | unicode-range | 46.0 | 22 | 0.64 | 0.484 | +0.283 | 0.09975..0.1466 | 1/1/1/1/3/1 |
| 2 | position:absolute/fixed | 91.6 | 84 | 0.37 | 0.280 | +0.112 | 0.09454..0.1306 | 2/2/3/3/1/3 |
| 3 | box-sizing | 85.8 | 84 | 0.37 | 0.282 | +0.131 | 0.08923..0.1336 | 3/3/2/2/2/2 |
| 4 | transform | 85.1 | 79 | 0.37 | 0.280 | +0.081 | 0.08757..0.1228 | 4/4/6/6/5/7 |
| 5 | overflow | 87.2 | 82 | 0.37 | 0.273 | +0.046 | 0.08706..0.1221 | 5/5/7/7/6/8 |
| 6 | z-index | 86.8 | 82 | 0.37 | 0.273 | +0.046 | 0.08666..0.1215 | 6/7/9/10/7/9 |
| 7 | white-space | 82.2 | 78 | 0.37 | 0.283 | +0.093 | 0.08591..0.1215 | 7/9/5/9/4/6 |
| 8 | @font-face src | 71.5 | 67 | 0.39 | 0.304 | +0.126 | 0.08427..0.1256 | 8/8/4/4/10/10 |
| 9 | min-height | 81.6 | 84 | 0.36 | 0.279 | +0.109 | 0.08139..0.1232 | 9/10/8/5/8/4 |
| 10 | max-width | 83.7 | 88 | 0.35 | 0.275 | +0.109 | 0.08099..0.1218 | 10/11/10/8/9/5 |
| 11 | letter-spacing | 69.6 | 71 | 0.39 | 0.291 | +0.097 | 0.0799..0.1068 | 11/6/12/16/15/12 |
| 12 | flex-shrink | 64.5 | 56 | 0.41 | 0.295 | +0.070 | 0.07679..0.1149 | 12/14/17/11/14/13 |
| 13 | display:flex | 72.3 | 84 | 0.37 | 0.283 | +0.143 | 0.07557..0.1107 | 13/15/13/13/13/11 |
| 14 | font-display | 54.4 | 48 | 0.44 | 0.311 | +0.089 | 0.07397..0.1123 | 14/12/11/12/19/17 |
| 15 | vertical-align | 81.5 | 72 | 0.33 | 0.262 | -0.021 | 0.07104..0.1075 | 15/16/14/15/16/15 |
| 16 | flex-grow | 59.2 | 49 | 0.41 | 0.288 | +0.044 | 0.0696..0.1046 | 16/19/16/17/17/16 |
| 17 | gap | 68.2 | 66 | 0.36 | 0.276 | +0.031 | 0.06852..0.09319 | 17/17/18/21/18/20 |
| 18 | inset | 49.8 | 32 | 0.44 | 0.302 | +0.053 | 0.06578..0.1107 | 18/13/15/14/12/14 |
| 19 | text-overflow | 66.8 | 61 | 0.36 | 0.269 | +0.006 | 0.06081..0.09504 | 19/25/19/20/23/22 |
| 20 | clip-path | 48.9 | 28 | 0.43 | 0.298 | +0.044 | 0.06241..0.08924 | 20/21/21/24/11/18 |
| 21 | flex-wrap | 71.0 | 69 | 0.33 | 0.260 | -0.026 | 0.06142..0.09002 | 21/22/22/23/21/23 |
| 22 | flex-basis | 45.8 | 35 | 0.43 | 0.303 | +0.058 | 0.05809..0.08733 | 22/26/20/25/26/29 |
| 23 | mask-image | 33.6 | 21 | 0.48 | 0.369 | +0.131 | 0.05558..0.09977 | 23/28/25/19/27/26 |
| 24 | word-break | 58.1 | 57 | 0.37 | 0.275 | +0.021 | 0.05891..0.08663 | 24/18/23/26/30/28 |
| 25 | object-fit | 58.1 | 57 | 0.35 | 0.284 | +0.044 | 0.05791..0.08312 | 25/20/27/28/24/25 |
| 26 | filter | 56.8 | 61 | 0.36 | 0.273 | +0.018 | 0.05592..0.07771 | 26/23/24/31/31/30 |
| 27 | align-self | 56.9 | 44 | 0.34 | 0.277 | +0.019 | 0.05374..0.09161 | 27/27/30/22/25/24 |
| 28 | scroll-snap-type | 22.4 | 15 | 0.67 | 0.356 | +0.106 | 0.03692..0.05496 | 28/38/36/38/38/38 |
| 29 | -webkit-box | 51.3 | 35 | 0.37 | 0.277 | +0.016 | 0.04973..0.07834 | 29/29/35/30/29/27 |
| 30 | order | 44.0 | 42 | 0.40 | 0.294 | +0.049 | 0.04795..0.07203 | 30/35/33/32/34/33 |
| 31 | grid-auto-flow | 19.9 | 15 | 0.60 | 0.426 | +0.189 | 0.0357..0.05364 | 31/39/40/39/39/37 |
| 32 | container-type | 26.0 | 10 | 0.60 | 0.321 | +0.060 | 0.05003..0.1018 | 32/24/28/18/20/21 |
| 33 | grid-template-areas | 21.8 | 10 | 0.70 | 0.322 | +0.062 | 0.03932..0.05089 | 33/37/38/40/36/40 |
| 34 | float | 71.2 | 66 | 0.30 | 0.225 | -0.137 | 0.04854..0.0819 | 34/31/29/29/28/31 |
| 35 | -webkit-line-clamp | 46.0 | 22 | 0.36 | 0.281 | +0.019 | 0.0436..0.08507 | 35/30/39/27/22/19 |
| 36 | grid-area | 28.6 | 17 | 0.53 | 0.308 | +0.050 | 0.04076..0.05805 | 36/36/37/37/33/35 |
| 37 | display:grid | 52.2 | 54 | 0.33 | 0.260 | -0.016 | 0.04519..0.07179 | 37/32/34/33/32/32 |
| 38 | clear | 58.4 | 55 | 0.31 | 0.239 | -0.066 | 0.04312..0.06566 | 38/34/32/35/35/36 |
| 39 | aspect-ratio | 42.4 | 31 | 0.32 | 0.257 | -0.014 | 0.0352..0.06106 | 39/40/31/36/40/39 |
| 40 | backdrop-filter | 39.2 | 17 | 0.29 | 0.288 | +0.026 | 0.03322..0.06987 | 40/33/26/34/37/34 |
| 41 | zoom | 31.0 | 19 | 0.21 | 0.190 | -0.096 | 0.01116..0.01754 | 41/42/42/43/42/43 |
| 42 | table-layout | 20.1 | 23 | 0.26 | 0.231 | -0.047 | 0.0121..0.01987 | 42/41/41/42/41/42 |
| 43 | column-count | 8.1 | 18 | 0.22 | 0.172 | -0.116 | 0.003104..0.006344 | 43/43/43/44/43/44 |

## Top-5 repeatability

top-5 set identical in all 6 runs: **False**
- run 1: box-sizing, overflow, position:absolute/fixed, transform, unicode-range
- run 2: box-sizing, overflow, position:absolute/fixed, transform, unicode-range
- run 3: @font-face src, box-sizing, position:absolute/fixed, unicode-range, white-space
- run 4: @font-face src, box-sizing, min-height, position:absolute/fixed, unicode-range
- run 5: box-sizing, position:absolute/fixed, transform, unicode-range, white-space
- run 6: box-sizing, max-width, min-height, position:absolute/fixed, unicode-range

## Secondary ranking: excess score (added after seeing that the primary ranking is dominated by near-universal features)

xscore = chromestatus/100 × P(wrong | declared) × max(excess loss, 0). Excess loss removes the loss every page carries regardless of the feature. This ranking was defined AFTER run 1 was read; it is reported beside the primary one and does not replace it.

| rank | mechanism | chromestatus % | n (run1) | P(wrong) | excess loss | xscore (band) | rank r1/r2/r3 |
|---|---|---|---|---|---|---|---|
| 1 | unicode-range | 46.0 | 22 | 0.64 | +0.283 | 0.03709..0.08297 | 1/1/1/2/6/3 |
| 2 | box-sizing | 85.8 | 84 | 0.37 | +0.131 | 0.04135..0.07493 | 2/3/3/1/1/1 |
| 3 | display:flex | 72.3 | 84 | 0.37 | +0.143 | 0.02749..0.05273 | 3/9/7/5/2/2 |
| 4 | position:absolute/fixed | 91.6 | 84 | 0.37 | +0.112 | 0.001822..0.05018 | 4/4/21/13/4/22 |
| 5 | @font-face src | 71.5 | 67 | 0.39 | +0.126 | 0.02491..0.04694 | 5/7/2/6/12/7 |
| 6 | max-width | 83.7 | 88 | 0.35 | +0.109 | 0.02845..0.06014 | 6/5/5/4/7/5 |
| 7 | min-height | 81.6 | 84 | 0.36 | +0.109 | 0.03177..0.06039 | 7/6/4/3/5/4 |
| 8 | white-space | 82.2 | 78 | 0.37 | +0.093 | 0.01724..0.04057 | 8/12/10/12/3/10 |
| 9 | letter-spacing | 69.6 | 71 | 0.39 | +0.097 | 0.009675..0.0524 | 9/2/8/19/27/17 |
| 10 | transform | 85.1 | 79 | 0.37 | +0.081 | 0.001264..0.03099 | 10/10/22/15/13/24 |
| 11 | grid-auto-flow | 19.9 | 15 | 0.60 | +0.189 | 0.007531..0.02253 | 11/24/15/16/17/12 |
| 12 | font-display | 54.4 | 48 | 0.44 | +0.089 | 0.01273..0.04015 | 12/8/6/9/22/11 |
| 13 | mask-image | 33.6 | 21 | 0.48 | +0.131 | 0.01681..0.04396 | 13/18/11/8/10/8 |
| 14 | flex-shrink | 64.5 | 56 | 0.41 | +0.070 | 0..0.03062 | 14/13/24/11/14/14 |
| 15 | scroll-snap-type | 22.4 | 15 | 0.67 | +0.106 | 0.004863..0.0158 | 15/31/17/20/21/21 |

top-5 set identical in all 6 runs (excess ranking): **False**
- run 1: @font-face src, box-sizing, display:flex, position:absolute/fixed, unicode-range
- run 2: box-sizing, letter-spacing, max-width, position:absolute/fixed, unicode-range
- run 3: @font-face src, box-sizing, max-width, min-height, unicode-range
- run 4: box-sizing, display:flex, max-width, min-height, unicode-range
- run 5: box-sizing, display:flex, min-height, position:absolute/fixed, white-space
- run 6: box-sizing, display:flex, max-width, min-height, unicode-range

## W7.I1.a status: repeat at low host load (2026-12-01)

**Gate, stated plainly: the top-5 set-equality check is RED and cannot be met by this instrument. `--check` exits 1 on the 6-run set and on every subset tried.**
- 6 runs: primary top-5 not identical (`--check` rc=1); excess top-5 not identical (rc=1).
- The 3 new runs alone (`tri-sweep-20261201-{001926,010115,014318}`): rc=1.
- The 3 old runs alone (`tri-sweep-20261128-{185109,191659,194316}`): rc=1.
- Stable core under the primary ranking, present in the top-5 of all 6 runs: **box-sizing, position:absolute/fixed, unicode-range**. `transform` is in 3 of 6 (runs 1, 2, 5), and the 5th slot varies (`overflow`, `white-space`, `max-width`, `min-height`, `@font-face src`). Under the excess ranking, unicode-range is top-3 in 5 of 6 runs and box-sizing is top-3 in all 6.
- The instrument can go red: `render-headroom.py --selftest` returns control stable=True and shuffled stable=False, rc=0.

**Reachability band: 94–110 OK of 200 per run.** The 3 new runs (host load 1.5–4) gave 105, 106 and 110 OK. The 3 old runs (load ~45) gave 94, 96 and 101. TIMEOUT fell from 36–44 per run to 21–27 per run. So load-sensitivity is real, and it accounts for part of the old band. The residual 21–27 TIMEOUTs at low load are not explained by this node.

**CRASH is not a load effect:** 3 per run in all 6 runs, at both loads. This supports W7.I1.b, which is still needed.

**Caveats for this regeneration:**
- The 6-run table uses one CSS cache built from new run 1's HTML (`render-headroom-css.py`, 119/120 scored sites have CSS). The old cache is gone. Feature presence is therefore not identical to the original 3-run table.
- Runs 1–3 used the `manuk-wpt` binary built Nov 26. Runs 4–6 used the binary built Nov 30 23:14. Engine commits between those dates (W7.S2.a, W7.O1, W7.J1 and others) sit in this difference. The old-3 and new-3 subsets are therefore not a pure load comparison.
- chrome_ver is 145.0.7632.116 in all six rows.

**Reproduce:** `scripts/tri-sweep.sh --corpus docs/bench/corpus-crux-trend.txt --no-m2 --no-a11y --jobs 2 --m1-timeout 60 --out DIR` (×3 at load < 8); `scripts/render-headroom-css.py DIR/iso CSS_DIR`; `scripts/render-headroom.py --runs <6 tri-sweep TSVs> --css CSS_DIR --out docs/sprint/w7/RENDER-HEADROOM.md`.
