# FL.H1.10.a — developer.mozilla.org (h26), 2026-12-30, chrome_ver=145.0.7632.116

## Found
- The node's symptom is in geometry, not pixels: a wrapped `<a><code style="padding">` left the `<a>`'s
  zero-width opening fragment on the previous line, so its rect spanned both lines and ~530 px
  (`manuk-wpt fidelity --shape-dump`). At this HEAD the paragraphs did not render as blocks.
- The grey blocks over MDN's table of contents: an outer `box-shadow` was painted under a transparent box.
- All bold text was regular: a variable webfont (`font-weight: 100 900`) never had `wght` set.

## Fixed (each fixture red with its fix disabled, green with it)
| fix | fixture |
|---|---|
| opening edges move down with their content at a line break | `engine/page/tests/fl_h110a_mdn_inline.rs` (9 of 40 links two-line without it) |
| outer box-shadow is clipped out of the border box | `engine/page/tests/fl_h110a_box_shadow.rs` |
| `wght` axis set in shaping and rasterizing; no synthetic bold on top | `engine/text/tests/fl_h110a_variable_weight.rs` (skips if Ubuntu's variable face is absent) |

## Paired A/B (`ab.py`, `ab.tsv`): h26, h71 and 10 controls, 3 runs, arms interleaved
- h26 usable 3/3 in BOTH arms against this run's reference.
- Controls: same class in both arms. h21 new run 1 was eBay's own error page ("Something went wrong on
  our end"); its other 5 renders are identical (D=0.3).

## h26's class is set by Chrome's ad, not by the engine (`multi-ref.tsv`)
The same two engine PNGs against 8 fresh references: 6 of 8 usable in both arms, 2 of 8 degraded in both
(D 30-32, the dark Otari banner). The human view blocks MDN's placement (content blocker on, as the
GUI ships), Chrome's frozen reference draws it, ~80 px above everything. The rubric and reference are
frozen, so **the gate "h26 degraded -> usable in a paired 3-run A/B" is not met** and cannot be shown by
an engine change. `MANUK_CONTENT_BLOCK=0` (diagnosis only) renders the banner and lines up with Chrome.

## Seen on h26, not fixed (FL.H1.10.a.b)
`<code>` has no grey background; nested sidebar lists are not indented; the "Filter sidebar" label shows;
"Log in" is text where Chrome has an icon and the search icon is missing.
