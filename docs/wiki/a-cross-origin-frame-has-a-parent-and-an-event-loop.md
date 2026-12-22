# A cross-origin frame has a parent and an event loop

An embedded player, payment or login frame announces "ready" with `window.parent.postMessage`, often
after its own `fetch()`. The embedder may render nothing until that message arrives: dailymotion.com's
React app awaits `dailymotion.getPlayer()`, which resolves on the player frame's `apiready`
(W7.H1.b.a.b). Both halves were missing and neither raised an error:

- A child document's `parent` was itself, so the post never left the frame.
- Nothing ran a child's event loop after its load, so a post behind a `fetch` or timer was never made.

Mechanism:
- `set_pending_frame` (before the child `Page` is built) gives a cross-origin child a message-only
  `parent`/`top` and its `window.name`, before its scripts run. `parent.document` and
  `parent.location.href` throw `SecurityError`: embeds depend on the throw to fall back to the referrer.
  `clear_pending_frame` after the build, or a scriptless frame hands its identity to the next document.
- `Page::settle_async` pumps each direct child's clock and fetches after the parent's own, republishes
  the frame registry (a child's script round can repoint that thread-local), then delivers messages.
- The sender's origin and the frame id come from the host, so a frame cannot spoof either.
  `targetOrigin` is honoured (the default `/` never matches a cross-origin parent).

Same-origin frames (FL.A1.a.a): a same-origin child's `parent` was still itself, so a button calling
`parent.postMessage(...)` (full-browser flow F06) posted to its own window and the parent's `message`
listener never ran. `set_pending_frame(.., same_origin=true)` now gives it a `parent` Proxy that reads
through to the realm's own global but routes `postMessage` to the embedder queue. An about:blank or
srcdoc child takes the embedder's URL as its origin, and a `/` target is delivered when the sender's
origin equals the receiver's. Mutating the route away turns F06 red (parent text stays `quiet`).

Gates: `engine/page/tests/g_cross_origin_frame_message.rs`,
`engine/page/tests/fl_a1aa_same_origin_frame_post_message.rs`, full-browser `run.py --only F06`.

Still open: the live window calls neither `settle_async` nor `pump_page_fetches`, so this is measured on
the `render --gui-path` and agent pipelines only; nested frames are not pumped; `event.source` is null.

**Finding the awaited thing in a silent blank SPA:** read the bundle for the promise the first render
sits behind, then log both ends of the channel that resolves it.
