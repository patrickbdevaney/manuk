# Paint order is a tree of stacking contexts, and a pseudo-element is a box

W7.H5.4. Two things the human view got wrong on most real pages, both invisible to every geometry and
conformance gate because **the boxes were in the right place; they were just buried or missing**.

## One page-wide layer number cannot express stacking

`manuk_css::stacking_layer` folds a single integer down the tree, and the painter stable-sorts by it. That
cannot say "behind my content, in front of my own background", which is what `z-index: -1` inside a stacking
context means; it sank behind the context instead (irs.gov's banner). It put every positioned box above its
in-flow siblings' backgrounds page-wide, so accounts.google.com's sign-in card, heading and Next button were
painted and then covered. `z-index` on an unpositioned flex item was ignored.

`engine/page/src/stacking.rs` builds the contexts as a tree and numbers them in Appendix E order, so the
painter's sort is unchanged. Three details that are easy to lose:

* **A context root has TWO layers** (`PaintLayers::backdrop_z`): its own background comes before its negative
  children, its text after. Only roots that have a negative child get the second one.
* **`z-index: auto` positioned boxes are buckets, not contexts**: their positioned descendants belong to the
  enclosing real context, in tree order.
* **`html`/`body` backgrounds belong to the canvas**, so they count as the root's backdrop; otherwise a
  page-level `z-index: -1` hero disappears behind a white body.

`opacity` on a style is already the EFFECTIVE value, so "this element sets opacity" reads as a drop from its
parent's. `MANUK_FLAT_Z=1` restores the old order (same-binary A/B).

⚠ Hit-testing (`z_index_map`, `elementFromPoint`, the a11y tree) still uses the flat layers, whose constants
many agent gates pin. Paint and hit-test therefore disagree where the flat rule was wrong.

## An out-of-flow `::before`/`::after` was never laid out

The out-of-flow pass is keyed by DOM node and a pseudo has none, so nothing placed it. The code said so in a
comment ("not painted either way") and no gate looked. `Ctx::position_abs_pseudos` places them now; the box
carries `LayoutBox::generated` and `paint_key()` gives it a layer, clip and bitmap without pretending to be a
node. **`pseudo_key` must never index a `Dom`**, which is why its bitmaps live outside `Page::images`.

In-flow decorated pseudos (W7.H5.4.a): an `inline-block` icon or a `display:block` bar with a background,
border, shadow or mask and an explicit height becomes an `InlineItem::Atomic` whose box comes from
`generated_ink_box` (the same builder the out-of-flow pseudo uses), so paint files it under the pseudo key.
A block-level one is bracketed by zero-height `Break`s. Anything undecorated or auto-sized keeps the
advance-only `Spacer`. Gate `w7h54a_inflow_pseudo_paint` (red under `MANUK_NO_ABS_PSEUDO=1`).

## Smaller causes on the same pages

* A border ignored `border-radius`; a `%` radius was dropped; a hard inset ring painted nothing.
* A text field's value sat at the top of the box and its placeholder was black.
* The `mask` shorthand was not parsed, and a mask with no bitmap painted a solid block. An undecoded mask is
  transparent black: paint nothing.

Gates: `w7h54_stacking_and_pseudo_paint`, `w7h54_rounded_corner_paint`.

**W7.H5.4.b — hit-testing reads the same layers.** `stacking` now lives in `manuk-layout` (pub) so `Page::z_index_map` (a11y tree hit-test) and JS `elementFromPoint`/`elementsFromPoint` use `stacking::paint_layers` rather than the flat `manuk_css::stacking_layer` fold; the flat rule remains only behind `MANUK_FLAT_Z=1` (same-binary A/B). Gate: `w7h54b_hit_follows_paint_layers` (a later z:1 sibling over an earlier z:1 parent's trapped z:100 child; red under MANUK_FLAT_Z=1).
