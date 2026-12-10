# The window scale factor is layout zoom times device pixel ratio

*W7.H6.2. The shell ignored winit's `scale_factor`: on a 2x monitor each CSS px was 1 physical px, so pages drew at half size, and `window.devicePixelRatio` answered 1.*

## The rule

The shell lays out at `effective_zoom(user_zoom, dpr)` (clamped to the engine's zoom range) through the existing `Page::relayout_zoomed` path, so a 50 CSS px box becomes 100 physical px at dpr 2. The ratio is published with `manuk_css::values::set_device_pixel_ratio`. `__viewportSize()` returns `"W,H,DPR"` and `window.devicePixelRatio` is a live getter over it, so a monitor change after load is seen. The shell reads `window.scale_factor()` at window creation and handles `WindowEvent::ScaleFactorChanged`.

## Pinned by

`engine/page/tests/g_hidpi.rs` (a single test, since the ratio is a process global): the red box measures 50 px at 1x and 100 px at 2x, the surface is 800x600 for a 400x300 CSS viewport, JS reads `dpr=2`. Breaking either the zoom or the getter turns it red.

## The viewport is in CSS px (W7.H6.2.b)

The layout width handed to `cascade_styles`/`relayout_zoomed` is physical; the viewport the page sees is that divided by `manuk_css::values::view_scale()` (= `user_zoom * dpr`, set by `set_device_pixel_ratio` and by every `relayout_zoomed`). `cascade_styles_inner` publishes `viewport_width / view_scale()`, so `innerWidth`, `vw` and `@media (width)` are CSS px (400 on an 800 physical surface at dpr 2) and user zoom shrinks them too, as in Chrome. The shell's `publish_viewport` divides likewise. `g_hidpi` pins innerWidth==400, a 100vw bar of 800 physical px, and a `min-width:600px` media rule not matching.

## Not done (follow-ups)

None known for the viewport; the chrome was handled in W7.H6.2.a.
