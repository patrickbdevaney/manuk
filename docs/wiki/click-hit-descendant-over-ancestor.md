# Click hit-test: a descendant paints over its ancestor

`document.elementFromPoint` / `elementsFromPoint` pick the topmost box at a point: higher stacking layer first; within a layer a descendant beats its ancestor whatever the areas; unrelated boxes fall back to smaller area, then later document order (`pick_topmost` in `engine/js/src/sm/dom_bindings.rs`).

Why: a padded `inline-block` `<a>` inside a `display:inline` `<li>` has a larger border box than the `<li>`; "smallest area wins" gave the click to the `<li>` and the link never fired (pypi.org nav, FL.H2.a). Gate: `engine/page/tests/g_h2a_inline_li_hit.rs` (needs `--features spidermonkey`).
