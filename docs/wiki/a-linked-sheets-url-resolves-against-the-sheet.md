# A linked sheet's `url()` resolves against the sheet (FL.H1.10.c, 2026-12-30)

maps.apple.com painted no logo. `/static/maps-app-web-client/_common.css` says
`url(images/apple-maps-en-US.svg)`, and the cascade parses every sheet with the DOCUMENT as its base,
so manuk asked for `/images/apple-maps-en-US.svg`: a 404, silent. `getComputedStyle` showed the rule
matching, which is why it looked like an image-pass timing bug.

`@font-face` already resolved against the sheet; backgrounds, masks and generated content did not.
`engine/page/src/css_urls.rs` now rebases the text of every linked and imported sheet before it is
parsed, at the three places external CSS reaches the cascade. The CSSOM keeps the text as written.

Not covered: `<link>` sheets inside shadow roots, `image-set()` with a bare string, a sheet that was
redirected (its requested URL is the base), and a URL written with a backslash escape.
