# LayoutBox keeps its rare paint fields behind one Option<Box<BoxExt>>

> FL.P1.5. Gate: `bench/conc/fl_p1_5_ab.py 3` (engine-proc-full, N=5, `/heavy`, PSS per agent, `MANUK_BOX_EXT` on vs `=0`,
> same release `manuk-mcp`, interleaved, chrome_ver=145.0.7632.116): on 73.06 [72.95-73.17] MB vs off 75.48 [75.44-75.52] MB.
> Bands disjoint, gap 2.26 MB against the pre-registered 2.5 MB: the memory bar is NOT met (node BLOCKED, follow-up FL.P1.5.a).
> `--mutate` (arm "on" run with `MANUK_BOX_EXT=0`) gives gap -0.11 MB: the gate can go red.

`LayoutBox` was 544 B. 14 paint fields that are default on nearly every box (shadows, filters, clip_path, blend, backdrop,
mask_image, background_images/size/position/repeat, object_fit/position, outline, marker) moved into `BoxExt`, held as
`LayoutBox::ext: Option<Box<BoxExt>>`. `BoxExt::pack` returns `None` when everything is default. `LayoutBox` derefs to
`BoxExt` (read of an absent ext yields a shared default; a write allocates it), so `b.shadows` / `b.marker` read the same
in paint, a11y and page. `MANUK_BOX_EXT=0` makes `pack` always allocate: the old footprint, used as the gate's "off" arm.

Layout values are unchanged (206 manuk-layout tests plus the full wall). Boxing `border` as well was tried and measured:
no change in the "on" arm, so it was reverted. What remains per box (rect, border, radius, node, generated, content) is the
FL.P1.5.a target.
