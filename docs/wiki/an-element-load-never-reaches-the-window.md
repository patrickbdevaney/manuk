# An element's `load` stops at the document; it never reaches the window

**Rule (DOM "get the parent").** A Document's parent in an event path is null when the event's type is
`load`. So the `load` of an `<img>`, `<script>`, `<link>` or `<iframe>` runs `document` capture listeners and
stops; `window.addEventListener('load', f, true)` never sees it. Pinned Chrome 145.0.7632.116 agrees:
the reduced page in `engine/page/tests/g_load_event_stops_at_document.rs` prints
`win:0 doc:12 reg:0 winClick:2` there and in manuk.

**What we did.** `__dispatchEvent` hopped every node-targeted event to the window (`__winHop`), `load`
included, in the capture phase. It now skips the hop for `load`. Other events (`click`, `error`, ...)
still hop.

**Why it cost seconds.** web-vitals registers `addEventListener('load', () => whenReady(cb), true)` while
`readyState` is not `complete`, and every run registers a NEW closure. With the hop, each image or script
load doubled the set (W7.H1.a capped it at 4096 per type). At window `load` each closure queued a
`setTimeout(cb, 0)`: npr.org had about 3100 queued TTFB tasks, and the event-loop drain after the late
images (`deliver_image_loads`) ran them for its whole 5 s budget. `images_fetch_decode_apply` went from
6.9 s to 1.5 s and the `--gui-path` render from about 22 s to 18-19 s (W7.H1.a.a.a, docs/sprint/w7/H1aaa-npr.txt).

**Measuring npr.** The scorecard captures Chrome's reference right before run 1. Chrome times out on npr
(45 s) and leaves the network congested for a few seconds: manuk's `prefetch_document` then takes 8-11 s
instead of 1.4 s (DNS 1.6 s, connect 4.4 s, TLS 1.9 s). Read run 1 with that in mind.
