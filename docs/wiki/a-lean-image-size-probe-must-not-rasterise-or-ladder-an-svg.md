# A lean image-size probe must not rasterise, or ladder, an SVG

*W7.P3. Under the lean agent profile a page of 5 SVG + 4 JPEG images navigated in 1.5 s against 0.44 s for the full profile, while holding 30 MB less.*

## The gap

Lean reads only each `<img>`'s intrinsic size (so boxes land where the full profile puts them). The probe was a 2 KB range, a 32 KB range, then a whole fetch + full decode. An SVG's header never states a pixel
size, so every SVG paid all three requests serially and was then rasterised (a 480x480 RGBA pixmap) only to read its width and height.

## The rule

**Size from the cheapest thing that states it**: `.svg` URL -> one whole fetch and the parsed tree's size (`svg_dims`, the same media-fragment and decode-cap rules as `decode_svg`, so layout matches the full
profile); raster -> the container header; decode pixels only if neither says. `MANUK_LEAN_SVG_PROBE=0` restores the ladder.

## What not to do

Do not defer layout to save time in the agent path: `navigate` returns the accessibility tree, which is built from layout (boxless nodes and hidden text are excluded). Numbers: `docs/sprint/w7/p3/ATTRIBUTION.md`;
gate `bench/conc/w7_p3_check.py` (FAILs with `--mutate`).

## The probes must go through the origin gate (W7.P3.a)

The ranged probe (`fetch_prefix_until`) skipped the per-origin permit and `origin_probe`, so an image page's 11 size probes each opened their own TCP+TLS connection at once and all finished together at ~850 ms.
Now the first goes alone and the rest ride its h2 connection (and an h2 response widens the origin's stream cap). w3c lean navigate 1.05 s -> 0.31-0.36 s, at or below full (0.39-0.51 s); `MANUK_PREFIX_GATE=0`
is the old path (1.05-1.13 s). Raw: `docs/sprint/w7/p3/w3c-ab-p3a.txt`.
