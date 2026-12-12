# An image that arrives after the script passes still fires `load`

**What.** `<img>` `load` events are queued by `publish_source` and were drained only at the end of
`load_document` and `run_deferred_scripts`. Network images land after both, through `apply_images`, so
their events sat in the queue: the picture painted, `complete` stayed false, no handler ran.
`apply_images` now ends with `deliver_image_loads`: publish, dispatch, run the event loop, relayout if a
handler changed the document.

**Why it showed as grey boxes.** bbc.com/news (and any React image card) lays a placeholder over the
photo and removes it on `onLoad`, or in an effect if `complete` is already true. Neither happened.

**Still missing.** A `loading="lazy"` image judged far from the viewport is dropped from the queue by
`__fireImgLoad` (W7.H1.a.a.b.d).

## The other bbc fault: `height:%` on a ratio-only `<svg>` grid item

Taffy sizes an auto column and row while the percentage is cyclic, so `svg{width:auto;height:100%}` in
`h1{display:grid;height:26px}` filled the width (1248x324). Chrome 145 gives 100x26. `taffy_tree::add`
resolves the percentage against the container's px height, only for one item with no row template.
Chrome treats a natural-sized `<img>` differently (208x54 stays 208x54), so it is excluded
(W7.H1.a.a.b.b). See also [a ratio-only svg](a-ratio-only-svg-adds-nothing-to-max-content.md).
