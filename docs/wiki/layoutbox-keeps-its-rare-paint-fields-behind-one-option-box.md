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

## FL.P1.5.a — the second cut (chrome_ver=145.0.7632.116)

`radius` and `generated` (the `::before/::after` owner) also moved into `BoxExt` (reads still go through `Deref`; a box
with a non-zero radius or a generated owner allocates the extension), and `LayoutBox::border` became
`Option<Box<Border>>`. Gate `bench/conc/fl_p1_5_ab.py 3`, two runs of the same binary: on 73.83 [73.76-73.85] vs off
76.36 [76.26-76.45] MB (gap 2.41), and on 73.75 [73.61-73.84] vs off 76.32 [76.19-76.41] MB (gap 2.35). Both FAIL the 2.5 MB
bar (it was 2.26 before); `--mutate` gap -0.13 MB FAIL (can go red). The bar is NOT met; the remaining per-box cost is
rect, node, content and the Vec headers (follow-up FL.P1.5.a.a). 206 manuk-layout tests unchanged.

## FL.P1.16 — do not split BoxExt for `/heavy` (chrome_ver=145.0.7632.116)

No box on `/heavy` allocates a `BoxExt` (6003 boxes, 0 ext, 1500 with a background, 1500 with a border; a11f4993a, probe
over `Page::load`). A background colour is inline in `LayoutBox` and a border is its own `Box<Border>` (36 B), so neither
pays for the extension. With `td{border-radius:4px}` or `td{box-shadow:…}` the same probe counts 3000 ext boxes.
The "448 B ext chunk for 3,000 bg/border boxes" line in `docs/sprint/fl/RESTRUCTURE-2026-12-28.md` is wrong. What holds
the box bytes there: `TextFragment` 176 B x 6001 and `LayoutBox` 96 B x 6002 (FL.P1.16.a).
