# The renderer reaches the network only through the broker seam

W7.S6.a.a. A sandboxed `manuk-renderer` has no socket (seccomp) and no files (Landlock), yet it must load a page with
scripts, stylesheets and subresources. `manuk_net::transport` is the seam: when a `Transport` is installed (renderer
only), the six entry points `fetch_from`/`fetch`, `fetch_document`, `post_document`, `request_from`/`request`,
`cors_preflight` and `request_streaming` turn their arguments into a serializable `NetReq`, block on the broker socket,
and rebuild a `Response` from the `NetReply`. The broker (no transport installed) runs `transport::dispatch`, which calls
the real network code, so cookies, the HTTP cache and the CORS ledger exist in exactly one process.

## Rules the broker re-checks (I6: the renderer is untrusted)

- Every request names an initiator (or defaults to its own URL); its site must be the renderer's site. `request_from`
  with no initiator is the embedder's trusted path and is refused. Another site's requests belong to another renderer.
- A cross-site response a CORS reader could not see (HTML/XML/JSON, no `Access-Control-Allow-Origin`) is withheld (ORB).
- `request_streaming` crosses the seam buffered: `on_head`, then one `on_chunk` with the whole body. Callers keep their
  ordering; true incremental streaming over the socket is not done.

## How the gate can go red

`--bypass-seam=<entry>` (gate only) makes one entry point skip the seam; in a sandboxed renderer it then tries its own
socket, fails, and the page loads without its script. Not covered yet: websocket, `document.cookie` (sync jar),
localStorage/IndexedDB, and the other `manuk_net` helpers (`fetch_streaming`, `fetch_prefix*`, `fetch_document_or_download`).
