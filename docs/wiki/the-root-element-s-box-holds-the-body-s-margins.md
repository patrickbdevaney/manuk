# The root element's containing block is the viewport wide and holds the body's margins

Layout starts at `<body>`; `<html>` has no box of its own, so an absolutely positioned child of a positioned `<html>` was placed against the body's BORDER box (`node_rects` union). Chrome's `<html>` box is viewport-wide, starts at 0, ends at the body's margin-bottom edge (it is a BFC root, nothing escapes) and honours `min-height:100%`.

The sticky-footer idiom (`html{position:relative;min-height:100%}` `.footer{position:absolute;bottom:0;height:6em}` `body{margin-bottom:60px}`) therefore sat 60px too high and painted over the last content.
`abs_containing_block` now builds the html rect that way (`MANUK_ROOT_CB_MUTATE=1` keeps the old one).

- Seen on quotes.toscrape.com/scroll: the footer covered the 10th quote's author line, the shield withheld it as `covered`, the agent miscounted (L12 1/3 in DRIVE.1).
- Measured on a minimal page against Chrome 145.0.7632.116: footer top 912 before, 972 after (Chrome 972).
- Gate: `agent/tests/g_footer_does_not_cover_content.rs` (red under the mutation, a really covered line is still withheld).
