# A removed style source restyles before paint

BlueConic injects `<style>html>body{opacity:0}</style>` (anti-flicker) and removes it from a timer. If the
removal lands after the page's last stylesheet pass, the tree has not grown, so `Page::relayout_zoomed`'s
"tree grew" check never fired and the stale cascade (body opacity 0) was painted: apnews.com intermittently
blank (1 colour).

`relayout_zoomed` now also restyles when a node is dirty (a removal dirties the parent) and the cascade
fingerprint of style sources + tree shape no longer equals `last_cascade`. Gate:
`engine/page/tests/usable_1baaadbaaaa_removal_restyles_before_paint.rs`.
