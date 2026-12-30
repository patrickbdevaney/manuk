# A one-shot render keeps pumping after `load`, and a detached image is still a fetch

`render --gui-path` mirrors the window, and the window keeps running timers and requests after `load`. The one-shot
path settled only *before* `load`, so everything a `load` handler started was queued and never performed. bing.com
starts its ~40 deferred scripts that way (8 visible words; 329 with a second settle). An unrun queue throws nothing:
the only signs are XHRs that never reach the server.

`new Image().src = url` is a request even though the element is never attached. The image worklist walked the tree,
so it saw none of them. The arena now keeps the `<img>`s scripts created (`Dom::detached_script_images`), the settle
rounds fetch them, a failure fires `error` (detached only), and `decode()` waits instead of rejecting on the spot.
`createElement`/`new Image` only: parser-built inert documents and `<template>` content must not fetch.

Gates: `engine/page/tests/fl_h110d_post_load.rs`, `shell/tests/fl_h110d_post_load_render.rs`.
Still open: the agent's `navigate` does not settle after `load` (FL.H1.10.d.b).
