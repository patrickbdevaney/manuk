# A finished box tree keeps its `Vec` growth slack for as long as the page lives

`Vec`'s first `push` reserves 4 slots (for elements up to 1 KiB). `LayoutBox` is ~0.5 KB, so a box with one child held ~1.6 KB of empty slots, and a page of table rows or
list items has thousands of them. `layout_document` now trims the tree once, on the way out (`trim_box_tree`; `MANUK_BOX_TRIM=0` keeps the slack).

- Measured (1,500-row table, W7.P2.a.a.a): live heap -5.2 MB, process PSS only -3 MB: shrinking after the fact leaves ~1 KB holes that are reused later, not returned.
- Anything that appends to a box after layout just regrows that one `Vec`.
