# Inline `<svg>` is rasterised without the cascade, so resolve CSS into the markup first

**What.** `decode_inline_svgs` serialises one `<svg>` and hands the string to usvg. usvg sees none of the
page's CSS, so `fill="var(--x, currentColor)"`, `style="fill:var(--x)"` and `style="color:currentColor"`
were parse failures that painted black or nothing (census FL.H1.2: 3772 warning lines on tumblr, a black
masthead logo on the Guardian). `engine/page/src/svg_style.rs` now substitutes each element's computed
custom properties and states its computed `color`, only for markup that mentions `var(` or `currentcolor`.

**Two traps.** usvg accepts only the exact spelling `currentColor`: a `var(--x, currentcolor)` fallback
resolves to the lowercase keyword and still fails, so it is normalised. And the raster is cached per node,
while external stylesheets can arrive after the first decode: cascade-dependent svgs keep a hash of their
resolved markup and are decoded again when it changes.

**Not covered.** Page-stylesheet `fill`/`stroke` rules, `url(#id)` references into another `<svg>`, and
CSS transform syntax (`rotate(90deg)`) still do not reach usvg. SVGs loaded through `<img>` have no page
cascade by specification.

**Test gotcha.** usvg warns through `log`, not `tracing`; a `tracing` subscriber captures nothing.
Gate: `engine/page/tests/g_svg_css_paint.rs` (needs `--features spidermonkey,stylo`).

## A style rule's `fill`, and shadow trees (FL.H1.6.c)

`fill` is `engine = "gecko"` in stylo 0.19, so no computed value exists for it. The minimal cascade
records the declared value per element (`ComputedStyle::svg_fill`, not inherited) and `svg_style`
writes it first in that element's `style`, so it beats a presentation attribute and loses to an
authored `style`. An `<svg>` inside a shadow root is decoded like any other.
