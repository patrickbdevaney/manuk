# FL.H1.6.c — fastmail (h69) and pypi (h97), 2026-12-31, chrome_ver=145.0.7632.116

| site | before (FL.H1.6) | after, 3/3 |
|---|---|---|
| h97 pypi | degraded D=43.9 | **usable D=23.4** |
| h69 fastmail | degraded D=29.4 | degraded D=29.2 (logo and tab icons now paint) |

Mechanisms, each with a fixture that was run red with the fix removed:

| # | first seen on | mechanism | gate |
|---|---|---|---|
| 1 | pypi search box missing | a form control at `display:inline` had no box | fl_h16c_inline_control |
| 2 | pypi headline 3 lines | `@font-face{font-family:Source Sans\ 3}` kept the backslash | same |
| 3 | pypi digits spaced out | a `unicode-range` subset fell back to installed fonts before its sibling subsets | manuk-text `a_subset_web_font_falls_back_to_its_own_siblings_first` |
| 4 | donation banner missing | the one-shot paint did not run out transitions, nor cascade a shadow tree's last change | fl_h16c_inline_control |
| 5 | banner not centred | `width:auto` cut by `max-width` left auto margins at 0 | same |
| 6 | banner art missing | inline `<svg>` in a shadow root was never decoded | same |
| 7 | banner's hidden text showing | an abspos box nested in an inline was also laid out in the line | fl_h16c_nested_abspos |
| 8 | fastmail wordmark black | a style rule's `fill` never reached the inline-`<svg>` raster (gecko-only in stylo) | fl_h16c_inline_control |

The banner is the PSF's end-of-year one and hides itself after 2026-12-31 (its `lastDay`), so a
later h97 run compares a page without it.

fastmail stays at D=29.2: Chrome's frozen reference is white below row 633, and manuk's hero sits
17-60 px lower than Chrome's (FL.H1.6.c.a).

Controls (h99 h01 h04 h06 h11 h21 h35 h44 h47 h75 h76), one run per arm: same class and same D in
both arms. h35 hit the 60 s engine timeout in **both** arms, twice (load 40-100); it is not claimed
either way. h99 failed once in base (rc=1) and read D=8.9 on the rerun in both arms.
`*-pair.png`: manuk left, Chrome right.
