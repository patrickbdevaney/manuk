# A grid item is measured at the width its column gave it

taffy sizes grid rows by asking each item for its height with `known_dimensions.width` = the (stretched) column
width. The leaf measure in `engine/layout/src/lib.rs` must lay the content out at that width. It used to
shrink-to-fit instead, i.e. min(max-content, width). Text hides this (long text fills the width anyway), but a
child whose size comes FROM the width — `width:100%`, `width:50%`, a bare `aspect-ratio` — has max-content 0,
so the item was laid out 0px wide and the row came out 0px while the child still painted 182px (overflowing).

Symptom on a real page: every card of an explore/masonry grid at the same y, skeletons invisible, and an
infinite-scroll sentinel that never leaves the screen (tiktok.com: 28 list requests in one load).

A test for this must read the grid box's own rect height; `content_bottom()` includes the overflowing child and
stays green.
