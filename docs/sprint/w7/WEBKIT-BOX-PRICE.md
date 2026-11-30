# W7.R2 — legacy `-webkit-box` / `-webkit-line-clamp`: priced on the W7.I1 corpus (verdict: no lever worth landing)

chrome_ver=145.0.7632.116 (the W7.I1 pin; shape numbers are the three W7.I1 runs, docs/bench/tri-sweep-20261128-{185109,191659,194316}.tsv). Instrument: `scripts/render-webkit-box-price.py` (CSS fetched once from the 200-site corpus; per-rule-block classification).

What is ALREADY shipped (engine/css/src/lib.rs ~7303, stylo_engine.rs ~5254): `display:-webkit-box|-webkit-inline-box` is block/inline-block level, and `-webkit-line-clamp:N` caps lines with a trailing ellipsis (reduced-case tests in engine/layout/src/lib.rs `line_clamp_caps_lines_and_appends_ellipsis`, stylo_engine.rs `-webkit-box` test with a recorded RED). The only unimplemented half is the legacy flex row (`-webkit-box-orient:horizontal`, `-webkit-box-flex/-pack/-align`), recorded as deliberately skipped in CONSTELLATION.tsv.

Measured (sites declaring the feature in a rule block that also declares display:-webkit-box; shape in percent, "<75" = below the 0.75 shape bar):

| class | run1 n / mean / <75 | run2 | run3 |
|---|---|---|---|
| all scored | 97 / 73.11 | 102 / 73.54 | 94 / 72.74 |
| row-box (unimplemented half) | 12 / 72.49 / 5 | 14 / 74.04 / 5 | 12 / 75.25 / 5 |
| clamp / orient:vertical (implemented) | 23 / 76.92 / 6 | 27 / 76.45 / 9 | 23 / 78.00 / 6 |
| neither | 68 / 72.33 / 26 | 69 / 73.04 / 25 | 65 / 70.81 / 30 |

Reading: the 22 corpus sites using the row idiom score no worse than sites that do not use it (72.5-75.3 vs 70.8-73.0); 5 of 12-14 are under 0.75, the same base rate as the rest (~37%), so the failures there are not attributable to the row box. The W7.I1 band on the shape>=0.75 count is 54..63 (width 9 sites); the row idiom touches at most 5 sub-bar sites, each with other dominant causes, so no fix to it can move the count outside the band. Chromestatus weight (51%/46%) overstates the lever because in this corpus the *implemented* clamp half is the dominant use and those sites are above average (77-78).

Verdict: no `-webkit-box` row-layout implementation is justified by this pricing; the node closes as priced-and-refuted, no engine change. Re-open if a later corpus shows row-box sites below the non-user mean by more than the run-to-run spread (~2 points).

Gate able to go red: mutating the row regex (`horizontal|inline-axis`, `flex|pack|align|ordinal-group` -> unmatched) turns `row-box: 22` into `row-box: 0`; an empty CSS dir crashes the script (no silent pass).
