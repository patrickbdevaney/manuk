# W7.R1 — Taffy 0.12.1 -> 0.15.1, A/B on the W7.I1 corpus

chrome_ver=145.0.7632.116. Instrument: scripts/tri-sweep.sh --no-m2 --no-a11y (M1 only), same Chrome pin, binaries built from the same tree with/without the bump (old = git stash, new = bump).
The 200-site run was load-contaminated (another project's builds held the box at load 15: only 41 reachable vs ~96 in W7.I1), so the headline comparison is a paired A/B, 2 runs per side, on the 81 sites that scored in all three W7.I1 runs (76 scored in all four A/B runs), same load for both sides (interleaved old,new,old,new; --jobs 2 --m1-timeout 60).

| run | side | scored | mean shape | mean visual | shape>=75 (76 common sites) |
|---|---|---|---|---|---|
| 1 | old 0.12.1 | 78 | 74.72 | 61.88 | 48 |
| 2 | new 0.15.1 | 78 | 73.80 | 60.73 | 46 |
| 3 | old 0.12.1 | 77 | 75.50 | 62.57 | 49 |
| 4 | new 0.15.1 | 78 | 75.01 | 60.96 | 47 |

Old run-to-run spread 0.58 shape; new run-to-run 1.21. Mean new - old on the common 76 sites: -0.4 shape (within the old spread plus the flake below).
Site-level movers (|delta| > 1, mean of 2 runs): up probidas.lt +3.4, smecel.com.br +6.1, restaurantguru +2.6, swiftspinus +2.3, kroftools +3.8; down merchant.upi9.pro -6.4 (deterministic: 80.9 -> 74.5 in both new runs), marktplaats.nl (one new run scored 0.0 = load flake, other 95.0), agoda.com (old 51.2/86.8 flaps itself).

**Verdict: no measurable shape GAIN outside the W7.I1 band; no loss outside noise either.** One deterministic regression (merchant.upi9.pro, -6.4) is filed as W7.R1.a. The bump is kept: it is the dependency upgrade (API ports: Dimension->LengthPercentageAuto min/max, justify_content NORMAL, Baselines, LayoutContainingBlock/RoundTree hoisting hooks, grid track sizes from positions) with all layout gates green.

## W7.R1.a — the merchant.upi9.pro regression, explained and fixed

chrome_ver=145.0.7632.116. Cause: `TaffyDom::build` zeroes the flex/grid root's padding and border (Manuk applies the container's own frame around the solve) but left `box-sizing:border-box` and the border-box `min-height` length untouched. Taffy 0.15 reads that min as the root's whole outer box, so the CONTENT height was floored at 480 and Manuk added the 96px frame back: the login card (`min-height:30rem; padding:3rem 0`) came out 576 tall instead of 480 and every child sat 48px low (the PLACEMENT diag median dy=48). Reduced case (`body > div{display:flex;min-height:480px;padding:48px 0;box-sizing:border-box}`): Chrome 480, ours 576 before, 480 after. Fix: shrink the root's px `min-`/`max-` lengths by its own frame when border-box. Measured: merchant.upi9.pro SHAPE 74.5 -> 83.0 on two runs (>= the 80.9 pre-bump score). Gate: `taffy_tree::tests::border_box_flex_root_min_height_excludes_its_own_frame` (red, 480 vs 384, with the fix disabled).
