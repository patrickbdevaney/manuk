# A box's own text is clipped by its own overflow

*W7.H5.2. Every `overflow: hidden` box clipped its children's boxes and none of its own text.*

## The gap

`Page::clip_map` gives every DOM node the intersection of its `overflow`-clipping ancestors' padding
boxes, and `DisplayList::layered_groups` paints each layout box as one group under the clip found for
the box's node. That is right for the box's background and border: they are clipped by its ancestors,
not by the box itself.

It was wrong for the box's **own inline content**. The text runs a block box lays out
(`BoxContent::Inline`) rode in that same group, so they took the box's *ancestor* clip and never its
own. Text whose nearest block box was the clipper painted in full:

```text
  <div style="width:100px;overflow:hidden;white-space:nowrap">a long title…</div>   whole tail painted
  .sr-only { position:absolute; width:1px; height:1px; overflow:hidden }          label painted on the page
```

The second is the screen-reader-only idiom (Bootstrap `.sr-only`, USWDS `.usa-sr-only`, Drupal
`.visually-hidden`, `element-invisible`), so labels meant for assistive technology were printed on
real pages: "Main navigation" over irs.gov's menu, "Read the announcement" ghosted over gitlab.com's
hero, "Search video" over vimeo's search field. A run in a block *child* of the clipper (`<p>` inside)
was already clipped, because the child box's node has its own `clip_map` entry; that is why the
defect hid for so long.

## The mechanism

A `TextFragment` names the text node it came from (`origin`), and `clip_map` already holds an entry
for every DOM descendant of a clipper, text nodes included. So each run takes
`clip_map[origin]` (falling back to the box's clip for a synthetic run with no origin). When that
differs from the group's clip the group is split at that point, with the same z, filters,
clip-path shapes and blend, so paint order is unchanged. An `outline` after the runs goes back to the
box's own clip.

`MANUK_NO_TEXT_OVERFLOW_CLIP=1` restores the old path; it exists for the same-binary A/B price and
nothing in the product sets it.

## Gate

`engine/page/tests/w7h52_text_overflow_clip.rs`: a 100x24 `overflow:hidden` nowrap box shows its text
inside (vacuity guard) and 0 ink right of the box; a 1x1 sr-only span paints 0 ink; an unclipped
control still overflows. With the fix off: 938 ink pixels past the box, 1361 from the sr-only label.

## Not covered

`clip: rect()` (the legacy half of `.sr-only`) is still not applied; the overflow half alone hides
the common idioms because they set both. `overflow` keeps one axis (the more clipping of x/y), as
before.
