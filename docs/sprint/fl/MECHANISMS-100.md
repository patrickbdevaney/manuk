# FL.H1.2 — mechanism census of the 100-site human corpus at HEAD (2026-12-28)

Band: `scripts/human-scorecard.py --runs 3 --ref-retry` at `295351b71` (release `manuk`, chrome_ver=145.0.7632.116). Per-site rows: `docs/sprint/fl/h1-census/rows.json`; band summary: `summary.txt`; logs: `band-run1.log`, `band-run2-tail.log`. Rubric is frozen (`docs/sprint/w7/HUMAN-SCORECARD.md`); nothing here edits it.

**Load caveat (read first):** the band ran while host load averaged 50–230 on 24 cores (other projects). Run 1 was killed by its background limit after site h92 r3; sites h93–h100 were scored in a second invocation over the same cached references. Timeouts and flips below are load-dependent and are labelled `F`, not counted as stable mechanisms.

## Band (3 runs, 100 sites)

| metric | run band |
|---|---|
| usable % | 39.0–40.7 |
| degraded % | 34.6–37.0 |
| broken % | 22.2–25.9 |
| noref sites per run | 18, 19, 19 |
| scored per run | 82, 81, 81 |

For comparison the last full band (12-20, ~1,100 commits ago) read usable 33.3–34.9 / broken 17.9–19.8 on 100 sites. This band is not a like-for-like regression or improvement claim: the load differs and the classes moved within the band.

## Mechanism legend

| code | mechanism | owner |
|---|---|---|
| W | origin hard wall (403/429/WAF/Cloudflare challenge) -> manuk interstitial by design | origin |
| R | reference artifact: Chrome PNG carries a donation/ad banner or error page | reference |
| S | CSS var()/currentColor inside SVG paint not resolved (usvg falls back to black/no stroke) | engine |
| I | CSS @import rule not loaded ("no way to trigger the load") | engine |
| P | Stylo cascade panic -> MinimalCascade fallback (generated properties.rs) | engine |
| J | page script aborts on a JS/API gap (ReferenceError, TypeError, missing API, hydration #418/#423) | engine |
| B | budget cap or event loop not converging: page truncated or slow past the 60 s harness timeout | engine |
| N | dependency fetch fails or connection error; dependent scripts never run | engine/origin |
| L | layout/paint divergence with no script or console evidence (sub-cause unknown) | engine |
| K | classifier only: visual match (low D) but ink ratio outside [0.5,2] | harness |
| C | canvas/WebGL-drawn content (map tiles) not drawn | engine |
| F | run-to-run flip under host load; not a stable mechanism | load |

## Non-usable sites (broken or degraded in >=1 run): one mechanism each

Evidence: `h1-census/<id>.err` (one fresh stderr capture per site, keyring noise removed when read), band `rows.json`. PNG pair (engine left, Chrome right, 640 px) is in `h1-census/png/` for every site with D>60 in some run or ink ratio <0.5 in some run. PNG pairs were viewed for h25 and h97 only; other mechanism calls are stderr/title evidence and are hypotheses until a shape-dump confirms them.

| site | cat | band runs (cls D ink) | code | evidence (key stderr / title) |
|---|---|---|---|---|
| h02 | search | degraded D=37.2 ink 0.47; degraded D=37.2 ink 0.47; degraded D=37.2 ink 0.47 | J | see `h1-census/h02.err` |
| h04 | search | degraded D=8.5 ink 0.33; degraded D=8.5 ink 0.33; degraded D=8.5 ink 0.33 | L | see `h1-census/h04.err` |
| h05 | search | broken engine:rc=1; usable D=3.3 ink 1.23; usable D=3.3 ink 1.23 | F | see `h1-census/h05.err` |
| h07 | news | broken D=72.3 ink 1.22; broken D=72.3 ink 1.22; broken D=72.3 ink 1.22 | R | see `h1-census/h07.err` |
| h09 | news | broken D=96.8 ink 0.64; broken D=96.8 ink 0.64; broken D=96.8 ink 0.64 | S | see `h1-census/h09.err` |
| h10 | news | degraded D=55.7 ink 8.16; broken D=70.1 ink 13.99; degraded D=55.7 ink 8.16 | B | see `h1-census/h10.err` |
| h12 | video | degraded D=6.5 ink 8.41; degraded D=6.5 ink 8.41; degraded D=6.5 ink 8.41 | K | see `h1-census/h12.err` |
| h13 | video | degraded D=27.7 ink 1.24; degraded D=27.7 ink 1.24; degraded D=27.7 ink 1.24 | S | see `h1-census/h13.err` |
| h14 | video | broken D=61.7 ink 0.30; broken D=61.7 ink 0.30; degraded D=38.0 ink 0.71 | W | see `h1-census/h14.err` |
| h15 | video | broken engine-blank; broken engine-blank; broken engine-blank | B | see `h1-census/h15.err` |
| h17 | mail-login | degraded D=9.1 ink 0.48; degraded D=9.1 ink 0.48; degraded D=9.1 ink 0.48 | L | see `h1-census/h17.err` |
| h19 | mail-login | degraded D=29.8 ink 0.39; degraded D=47.1 ink 1.73; degraded D=29.8 ink 0.39 | J | see `h1-census/h19.err` |
| h20 | shopping | broken D=87.1 ink 0.05; broken D=87.1 ink 0.05; broken D=87.1 ink 0.05 | W | see `h1-census/h20.err` |
| h23 | shopping | broken engine-blank; broken engine-blank; broken engine-blank | B | see `h1-census/h23.err` |
| h24 | shopping | degraded D=54.6 ink 1.91; degraded D=54.6 ink 1.91; degraded D=54.6 ink 1.91 | R | see `h1-census/h24.err` |
| h25 | docs-wiki | broken D=77.4 ink 0.32; broken D=77.4 ink 0.32; broken D=77.4 ink 0.32 | R | see `h1-census/h25.err` |
| h26 | docs-wiki | degraded D=31.6 ink 0.75; degraded D=27.5 ink 0.66; degraded D=27.5 ink 0.66 | L | see `h1-census/h26.err` |
| h31 | social | degraded D=21.8 ink 11.25; degraded D=21.8 ink 11.25; degraded D=21.8 ink 11.25 | N | see `h1-census/h31.err` |
| h32 | social | usable D=6.0 ink 1.01; degraded D=28.9 ink 1.20; usable D=6.0 ink 1.01 | F | see `h1-census/h32.err` |
| h34 | social | usable D=9.0 ink 1.11; degraded D=25.8 ink 0.48; degraded D=25.8 ink 0.48 | J | see `h1-census/h34.err` |
| h37 | dev | broken D=179.6 ink 0.20; broken engine:timeout; broken D=179.6 ink 0.20 | B | see `h1-census/h37.err` |
| h39 | dev | broken D=92.7 ink 0.09; broken D=92.7 ink 0.09; broken D=92.7 ink 0.09 | L | see `h1-census/h39.err` |
| h41 | banking-login | degraded D=1.4 ink 0.29; degraded D=1.4 ink 0.29; degraded D=1.4 ink 0.29 | K | see `h1-census/h41.err` |
| h43 | banking-login | broken engine-blank; noref no usable Chrome reference; noref no usable Chrome reference | W | see `h1-census/h43.err` |
| h46 | gov | degraded D=34.9 ink 0.94; usable D=24.5 ink 1.01; usable D=24.5 ink 1.01 | N | see `h1-census/h46.err` |
| h48 | gov | degraded D=54.0 ink 1.11; degraded D=54.0 ink 1.11; degraded D=54.0 ink 1.11 | L | see `h1-census/h48.err` |
| h49 | docs-wiki | broken D=77.1 ink 0.59; broken D=77.1 ink 0.59; broken D=77.1 ink 0.59 | R | see `h1-census/h49.err` |
| h53 | social | degraded D=11.3 ink 0.04; degraded D=11.3 ink 0.04; degraded D=11.3 ink 0.04 | N | see `h1-census/h53.err` |
| h54 | social | broken engine-blank; broken engine-blank; broken engine-blank | J | see `h1-census/h54.err` |
| h55 | social | usable D=4.2 ink 1.04; usable D=4.2 ink 1.04; broken engine:rc=-11 | P | see `h1-census/h55.err` |
| h56 | social | degraded D=41.2 ink 1.23; degraded D=41.3 ink 1.22; degraded D=41.3 ink 1.22 | S | see `h1-census/h56.err` |
| h59 | video | broken D=177.9 ink 0.00; broken D=177.9 ink 0.00; broken D=177.9 ink 0.00 | J | see `h1-census/h59.err` |
| h61 | video | broken D=206.8 ink 7.53; broken D=202.2 ink 8.17; usable D=0.0 ink 1.00 | W | see `h1-census/h61.err` |
| h62 | video | degraded D=37.4 ink 1.03; degraded D=37.4 ink 1.03; degraded D=37.4 ink 1.03 | J | see `h1-census/h62.err` |
| h69 | mail-login | broken D=157.9 ink 0.83; broken D=157.9 ink 0.83; broken D=157.9 ink 0.83 | L | see `h1-census/h69.err` |
| h71 | docs-wiki | degraded D=25.2 ink 1.20; degraded D=25.3 ink 1.19; degraded D=25.2 ink 1.20 | L | see `h1-census/h71.err` |
| h72 | docs-wiki | degraded D=43.6 ink 1.88; degraded D=43.6 ink 1.88; degraded D=43.6 ink 1.88 | P | see `h1-census/h72.err` |
| h73 | docs-wiki | degraded D=26.8 ink 0.44; degraded D=28.5 ink 0.45; degraded D=28.5 ink 0.45 | I | see `h1-census/h73.err` |
| h74 | maps | degraded D=20.4 ink 0.02; degraded D=20.4 ink 0.02; degraded D=20.4 ink 0.02 | C | see `h1-census/h74.err` |
| h75 | maps | degraded D=18.0 ink 0.10; degraded D=18.0 ink 0.10; degraded D=18.0 ink 0.10 | S | see `h1-census/h75.err` |
| h76 | maps | degraded D=2.0 ink 0.25; degraded D=2.0 ink 0.25; degraded D=2.0 ink 0.25 | K | see `h1-census/h76.err` |
| h78 | maps | broken engine-blank; broken engine-blank; broken engine-blank | J | see `h1-census/h78.err` |
| h80 | maps | degraded D=5.4 ink 2.43; degraded D=5.4 ink 2.44; degraded D=5.4 ink 2.43 | L | see `h1-census/h80.err` |
| h82 | maps | degraded D=7.9 ink 0.48; degraded D=7.9 ink 0.48; degraded D=7.9 ink 0.48 | I | see `h1-census/h82.err` |
| h83 | maps | degraded D=52.9 ink 1.08; degraded D=52.9 ink 1.08; degraded D=52.9 ink 1.08 | L | see `h1-census/h83.err` |
| h84 | shopping | degraded D=42.3 ink 0.88; broken D=118.2 ink 0.09; broken D=118.2 ink 0.09 | B | see `h1-census/h84.err` |
| h87 | shopping | degraded D=29.1 ink 1.20; degraded D=29.1 ink 1.20; degraded D=29.1 ink 1.20 | L | see `h1-census/h87.err` |
| h88 | news | broken engine:timeout; broken engine:timeout; broken engine:timeout | B | see `h1-census/h88.err` |
| h89 | news | degraded D=11.4 ink 4.03; degraded D=11.4 ink 4.03; degraded D=11.4 ink 4.03 | S | see `h1-census/h89.err` |
| h92 | search | degraded D=18.2 ink 0.12; degraded D=18.2 ink 0.12; degraded D=18.2 ink 0.12 | L | see `h1-census/h92.err` |
| h94 | search | degraded D=11.4 ink 5.86; broken engine:rc=1; degraded D=11.4 ink 5.87 | N | see `h1-census/h94.err` |
| h97 | dev | broken D=108.9 ink 1.03; broken D=108.9 ink 1.03; broken D=108.9 ink 1.03 | R | see `h1-census/h97.err` |
| h99 | dev | broken D=168.0 ink 2.67; broken D=168.0 ink 2.67; broken D=168.0 ink 2.67 | B | see `h1-census/h99.err` |

Counts by code: W=4, R=5, S=5, I=2, P=2, J=7, B=7, N=4, L=11, K=3, C=1, F=2 (total 53).

By owner: engine 39, origin/hard-wall 4, reference 5, harness (classifier) 3, load flip 2.

## Not scored: no usable Chrome reference in 3 of 3 runs (noref)

Excluded from the usable denominator by the frozen rubric. Owner: reference (Chrome headless walled or blank). Not engine-scored.

| site | cat | band |
|---|---|---|
| h22 | shopping | noref x3 |
| h29 | docs-wiki | noref x3 |
| h36 | dev | noref x3 |
| h38 | dev | noref x3 |
| h40 | banking-login | noref x3 |
| h50 | news | noref x3 |
| h52 | shopping | noref x3 |
| h60 | video | noref x3 |
| h63 | video | noref x3 |
| h68 | mail-login | noref x3 |
| h77 | maps | noref x3 |
| h81 | maps | noref x3 |
| h85 | shopping | noref x3 |
| h86 | shopping | noref x3 |
| h90 | news | noref x3 |
| h91 | search | noref x3 |
| h93 | search | noref x3 |
| h95 | search | noref x3 |
