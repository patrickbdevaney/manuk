# A layout whose inputs equal the previous slow layout is that layout (restyle_and_layout memo)

> Landed PERF.1.3.a. Numbers: docs/sprint/PERF.md "PERF.1.3.a results".

## Mechanism (engine/page/src/lib.rs `restyle_and_layout`)

- comix.to runs ~13 whole cascade+layout passes of ~440 ms. A swiper carousel toggles `class` on its slides every script round, so
  the DOM, the dirty bits and `mutation_seq` all move - but the computed styles and everything else layout reads come out equal.
- After the cascade, `restyle_and_layout` compares the post-cascade `StyleMap` (whole, `PartialEq`) and a `layout_key` hash
  (tree shape, tags, text, attributes **except `class`/`style`**, shadow roots, sheet source hashes, viewport/ICB, font-set
  fingerprint, decoded-image sizes, hover/focus/active) with the last *slow* (>= 50 ms, >= 1000-node) layout. Equal -> clone the stored
  `(styles, root_box)` instead of calling `layout_document` again. The cascade still runs every time.
- Layout reads no `class`/`style` attribute (they act through the cascade, compared whole), so leaving them out of the key is what makes
  the carousel's churn a hit. Anything else layout reads must stay in the key.
- `layout_document` leaves thread-local side outputs (grid tracks, relative offsets, used end margins). A hit is valid only if
  `manuk_layout::layouts_run()` is unchanged since the stored layout, i.e. no other layout overwrote them.
- `MANUK_NO_PASS_MEMO=1` turns it off (the gate's mutant).

## Limits

Cascade (not skipped) and the per-pass sheet re-parse remain. A page whose script changes a layout-relevant style every round still
pays every pass; making min/max-content reusable across such passes is the unlanded half of the node.

## A flex/grid item's content height depends on its resolved WIDTH, not on the probe that asked (RG.S1.a.a.a.b.a)

zilloft `/homes` (4.7k nodes): one layout cost ~1.18 s, ~98% inside one taffy solve whose subtree
(2740 descendants, 186 flex + 361 grid containers) was measured ~15k times per layout. `measure_cache`
keys on `(node, avail, mode)`; taffy probes the same item at several avails/modes that
shrink-to-fit to the SAME width, and each re-laid-out the subtree. `Ctx::measure_by_width`
(`(node, width bits) -> (height, baseline)`) serves those. Measured with
`docs/sprint/rg/S1aaab-drain.py 3` (chrome_ver=145.0.7632.116): Beds & Baths click 9.9-10.0 s -> 7.3-7.4 s,
Start search 7.9-8.2 s -> 6.4-6.6 s. NOT enough for the 5 s gate; the rest is real nested solves
(widths in one node differ by the 16 px padding) and 2-9 relayouts per click whose styles differ
(overflow-y toggles, opacity steps), so the whole-layout memo above misses them.
`MANUK_NO_MEASURE_BY_WIDTH=1` turns it off (the fixture's mutant).

## An opacity-only restyle reuses the memoed fragment tree (RG.S1.a.a.a.b.a.a)
zilloft's panel fades elements in/out: forced reflows at equal `layout_key` whose styles differ only in effective `opacity` (and nothing else) used to miss the memo and pay a ~1 s relayout. `restyle_and_layout` now calls `manuk_layout::reuse_for_opacity_only(styles_in, styles, root_box)`: every style pair must be equal after masking `opacity`, then the cached tree is cloned with each box's `opacity` set from the new style (anonymous boxes take their nearest named ancestor's, or the reuse bails). Only when the `@container` re-pass changed nothing. Any other differing property (e.g. `overflow-y`) still lays out. `MANUK_NO_OPACITY_PATCH=1` disables it (the fixture's mutant).

## font-family resolution is memoed per list (RG.S1.a.a.a.b.a.b)
A gdb-sampled profile (1200 samples, symbols built into a side target dir) of the zilloft /homes clicks put ~78% of every 4.7k-node layout inside `text_style` -> `FontContext::resolve_family` / `first_non_generic_family` -> `fontdb::Database::query`, a linear scan of every installed face by string compare, repeated per text node per taffy probe. Both answers are pure in (the font-family list, the registered fonts), so `FontContext::family_memo` keys them by the exact list and drops itself whenever `FontContext::fingerprint` moves (a webfont registered/declared). Per-layout `total_ms` of the 4.7k-node page 820 -> 165 (median of 56 layouts), Beds & Baths click 7.4 s -> 2.9 s. Fixture `family_memo_agrees_with_uncached_and_sees_new_webfonts` goes red if the fingerprint sync is removed.

## Literal-1.0 boxes under an opacity-0 ancestor (RG.S1.a.a.a.b.a.a.a)
`reuse_for_opacity_only` rejected a restyle when an anonymous box (e.g. the inline-run wrapper in a block with mixed text/block children) carried `opacity: 1.0` under an ancestor whose old opacity was 0: layout builds those boxes with a literal 1.0, not the folded value, so "equal to the ancestor's" is the wrong test. They now keep 1.0 (a fresh layout builds the same). Measured on the zilloft Beds & Baths click (chrome_ver=145.0.7632.116, 3 runs): 8 -> 7 SLOW RESTYLE+LAYOUT. The other misses are real: DOM growth, body scroll-lock overflow-y, a baked transform-origin, and attr/text mutations (cascade-only hover/focus/active state is in `layout_key` although layout never reads it, but a direct-path memo without it still missed on the attr/text changes).

`reuse_for_opacity_only` also tolerates a `transform-origin` difference on a node whose effective transform is empty (the origin only positions a transform); with a transform it still lays out for real.

## `relayout` reuses the previous layout too (RG.S1.a.a.a.b.a.a.a.a.a)
`Page::relayout_zoomed` (image settle, focus change, load-phase relayouts) used to lay out unconditionally. At zoom 1 it now consults the same `LAST_LAYOUT` memo: reuse when `layout_key`'s image-free half matches, no other layout ran since, and the held styles equal the memo's `styles_out` (the styles carry every decoded size; `layout_document` takes no images, so a re-decoded identical image is not a change). `layout_key` returns `(full, without_images)`. `MANUK_MEMO_WHY=1` logs `MEMO MISS` (which of key / epoch / styles moved, first differing node and fields) and `LAYOUT KEY`. Measured on the Beds & Baths click (chrome_ver=145.0.7632.116, 3 runs): SLOW RESTYLE+LAYOUT 7 -> 6. Remaining misses from the log: body overflow-y scroll lock, an opacity fade whose patch is refused (31 nodes), DOM growth (+14 nodes), and a focus-change relayout where `recascade_all_sources` yields different natural_width/aspect_ratio on 53 nodes than the image-settle path set (two paths disagreeing on the same styles).

RG.S1.a.a.a.b.a.a.a.a.a.a: `Page::apply_images` receives only the NEW images (an inline-svg-only pass hands it an empty map) and used to *assign* it to `self.images`, dropping every earlier decoded bitmap (zilloft Beds & Baths: 232 -> 182). The next `recascade_all_sources` then lost the natural sizes of 53 nodes, so a focus relayout could never equal the settled layout. It now merges (and drops dead nodes). Fixture `rg_s1_apply_images_keeps_previously_decoded_images`.

RG.S1.a.a.a.b.a.a.a.a.a.a: `layout_key` no longer hashes hover/focus/active (layout reads none; the cascade carries them and its styles are compared whole), so a focus change that restyles nothing reuses the layout. Beds & Baths SLOW layouts 6 -> 5 (3 runs, chrome_ver=145.0.7632.116). Fixture `rg_s1_layout_key_ignores_focus_state`.

- RG.S1.a.a.a.b.a.a.a.b.a.a: `reuse_for_restyle` compares styles after `propagate_body_overflow`, so a body scroll-lock toggle (overflow visible<->hidden/auto, html visible) reuses the memoed fragment tree instead of a slow layout.

## When the DOM grows, reuse the clean SUBTREES of the last layout (USABLE.1.b.a.a.a.a.a.a)
apnews (28.6k nodes) runs ~290 layouts per load, ~40 of them full ~380 ms passes. The DOM grows between them (comments, ads), so the
whole-layout memo above never hits. `engine/layout/src/solve_memo.rs` memoizes three pure-ish calls ACROSS passes, per node:
the taffy solve of a flex/grid container (`layout_flex_or_grid`), an intrinsic measure miss, and a placed item's `layout_block`.
- Each pass (`begin`) fingerprints every node's own inputs: id, parent, children/shadow root/slot-assigned nodes, tag/ns/attrs except
  `class`/`style`, text, counter values, and its computed style minus `custom_properties` (layout reads no custom property; they churn).
  A post-order pass marks subtree-clean nodes. An entry is reused only if its node's subtree AND its parent are clean and the env hash
  (viewport, ICB, font fingerprint, quirks, scrollbars, scripting) is unchanged. Vertical writing modes skip the memo.
- Keys carry the call's inputs (width/slot/avail bits, percent-height base, probe flag, fractional x/y). A hit translates the stored box
  by the integer position delta. Thread-local side outputs a call writes (static positions, relative offsets, tracks, used end margins,
  transforms...) are journaled at each write site (`Ctx::journal`) and replayed on a hit; entries that recorded absolute transforms/rects
  only hit at delta 0.
- Entries of still-clean subtrees are carried into the next pass, even if an ancestor's hit meant they were not consulted.
- Off below 1000 nodes. `MANUK_NO_SOLVE_MEMO=1` disables it (gate mutant); `MANUK_SOLVE_MEMO_VERIFY=1` recomputes every hit and logs
  `SOLVE MEMO MISMATCH`; `MANUK_SOLVE_MEMO_WHY=1` logs why passes missed. Navigation drops it (`forget_layout_memo`).
- **The memo keeps no style of its own** (FL.P1.12.a): `State.arcs` holds the cascade's `Arc<ComputedStyle>` per node and the next
  pass compares against that. It used to keep a stripped copy beside it, 12.9 of 47.7 MB private memory on a 1,500-row page, which
  style dedup could not share. Now 0.12 MB. Gate: `bench/conc/fl_p1_12/gate_memo.py`.
- Known cost: peak RSS on apnews is ~+500 MB above memo-off, a spike at the last full cascades (the memo's own data is ~70 MB); open
  follow-up. A COLD single layout pays the memo's prep and stores: `manuk-wpt bench` large layout 78.7 -> 90.1 ms (memo off/on).
  Remaining full passes are font-fingerprint changes (webfonts arriving) and an ad slot toggling `display`.
- The memo keys on CONTENT, so laying out an identical document again (a bench's `copies`, its median-of-runs) is served from it.
  `manuk-wpt bench` therefore calls `forget_solve_memo()` before every timed layout; without that, F2 read 12.3x (mid 17.4 -> 9.2 ms
  while large stayed ~110 ms) and F1 0.62 — the instrument measuring its own repetition, not superlinear scaling.

## Block flow too (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b)
The same memo now covers plain block-flow children (`Site::Block`), not only flex/grid. A block's layout also reads the
incoming float context and writes into it, which the key cannot carry, so the memo only serves a block when the context is
empty on entry and stays empty after (a block that placed a float is never stored). On the flex-free apnews-shaped fixture a
one-class toggle pass drops from ~93 ms to ~51 ms of layout, ~31 ms of which is the document fingerprint.

## The per-pass fingerprint prep is itself a cost (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b.a)

On the 31.7k-node apnews-shaped fixture a one-toggle pass spent ~31 ms in `solve_memo::begin`, ~25 of it in
the per-node `same_but_custom` comparison of ~100-field `ComputedStyle`s (measured with
`MANUK_SOLVE_MEMO_WHY=1`: compare_ms 18-25 vs fingerprint 5, walk 3-4). The incremental restyle hands back the
SAME `Arc<ComputedStyle>` for a node it did not restyle, so `State.arcs` remembers the Arc and `Arc::ptr_eq`
answers "unchanged" without the field walk (compare_ms 2.4-4.6). Holding the Arc is sound: it pins the address
and forces any `Arc::make_mut` writer to copy. `MANUK_NO_STYLE_PTR_EQ=1` is the A/B arm. The local fingerprints
use an Fx-style hasher instead of SipHash and the edge table is built by counting placement instead of a sort.
`memo_prep_ms` ~31-49 -> ~14-18 under the same CPU pressure. The fixture's PNG is bimodal even with the memo
off (two outputs ~50/50), so the probe accepts a memo-on PNG equal to any of four memo-off renders.
