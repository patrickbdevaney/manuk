# A removed style source restyles before paint

BlueConic injects `<style>html>body{opacity:0}</style>` (anti-flicker) and removes it from a timer. If the
removal lands after the page's last stylesheet pass, the tree has not grown, so `Page::relayout_zoomed`'s
"tree grew" check never fired and the stale cascade (body opacity 0) was painted: apnews.com intermittently
blank (1 colour).

`relayout_zoomed` now also restyles when a node is dirty (a removal dirties the parent) and the cascade
fingerprint of style sources + tree shape no longer equals `last_cascade`. Gate:
`engine/page/tests/usable_1baaadbaaaa_removal_restyles_before_paint.rs`.

## The same hole for attribute writes (FL.H1.3)

`relayout_zoomed` asked the cascade fingerprint about sources and node count only, then `clear_all_dirty()`. A class
added by an `<img>` load handler changes neither, so it was dropped for good: every Leaflet tile stayed
`visibility:hidden` and openstreetmap.org painted no map, while `naturalWidth` and the box geometry were all correct.
The dirty nodes are now part of the fingerprint there, and `fire_lifecycle` relayouts when it had no fresh layout to
adopt and the tree is dirty. **Rule: whoever clears dirty bits must first have restyled for them.** Test:
`engine/page/tests/fl_h13_attr_restyle.rs`; red control `MANUK_NO_ATTR_RESTYLE=1`.
