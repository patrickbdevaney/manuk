# The window scale factor is layout zoom times device pixel ratio

*W7.H6.2. The shell ignored winit's `scale_factor`: on a 2x monitor each CSS px was 1 physical px, so pages drew at half size, and `window.devicePixelRatio` answered 1.*

## The rule

The shell lays out at `effective_zoom(user_zoom, dpr)` (clamped to the engine's zoom range) through the existing `Page::relayout_zoomed` path, so a 50 CSS px box becomes 100 physical px at dpr 2. The ratio is published with `manuk_css::values::set_device_pixel_ratio`. `__viewportSize()` returns `"W,H,DPR"` and `window.devicePixelRatio` is a live getter over it, so a monitor change after load is seen. The shell reads `window.scale_factor()` at window creation and handles `WindowEvent::ScaleFactorChanged`.

## Pinned by

`engine/page/tests/g_hidpi.rs` (a single test, since the ratio is a process global): the red box measures 50 px at 1x and 100 px at 2x, the surface is 800x600 for a 400x300 CSS viewport, JS reads `dpr=2`. Breaking either the zoom or the getter turns it red.

## Not done (follow-ups)

The viewport published to CSS (`vw`, `innerWidth`, `@media (width)`) is still the physical width, same as under user zoom today. The browser chrome (toolbar, omnibox) is drawn in physical px and is not scaled.
