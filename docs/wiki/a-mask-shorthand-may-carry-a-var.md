# A `mask` shorthand may carry a `var()`

unocss/tailwind icon sets (crates.io's `i-mdi:*`, ~160 rules) write `--un-icon:url("data:image/svg+xml…"); mask:var(--un-icon) no-repeat`. MinimalCascade (which recovers `mask-image` because Stylo's servo build hides it) has no custom properties, so `first_css_url` found no `url(` and the mask was dropped: every icon painted as a solid `background-color` square.

Mechanism: MinimalCascade keeps the raw value in `ComputedStyle::mask_image_var` when it contains `var(`; the Stylo recovery step (`resolve_mask_var` in stylo_engine.rs) substitutes it from the element's computed `custom_properties` (also for ::before/::after) and takes the first url. An undefined var yields no mask.

Gate: engine/page/tests/w7h53aa_mask_var.rs (red with the substitution removed). crates.io h39: D 52.4 -> 51.5, chrome_ver=145.0.7632.116; header, stat-tile, Install Cargo and list icons now paint glyphs.

Limits: the substitution exists only in the Stylo recovery step, so the gate is `cfg(feature = "stylo")` and runs as `cargo test -p manuk-page --features stylo,spidermonkey --test w7h53aa_mask_var`; a featureless build still drops a `var()` mask. A `var(--x, fallback)` uses `--x` when it is defined, but the fallback is not used when `--x` is undefined: the element gets no mask.
