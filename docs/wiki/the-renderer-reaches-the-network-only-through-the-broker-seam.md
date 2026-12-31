# The renderer reaches the network only through the broker seam

W7.S6.a.a. A sandboxed `manuk-renderer` has no socket (seccomp) and no files (Landlock), yet it must load a page with
scripts, stylesheets and subresources. `manuk_net::transport` is the seam: when a `Transport` is installed (renderer
only), the entry points `fetch_from`/`fetch`, `fetch_document`, `fetch_document_or_download`, `post_document`,
`request_from`/`request`, `cors_preflight`, `fetch_streaming`, `request_streaming`, `fetch_prefix[_until]`,
`document.cookie`, WebSocket, `localStorage`, IndexedDB and CacheStorage turn their arguments into a serializable `NetReq`, send it over the broker socket,
and rebuild a `Response` from the `NetReply`. The broker (no transport installed) runs `transport::dispatch`, which calls
the real network code, so cookies, the HTTP cache and the CORS ledger exist in exactly one process.

## Rules the broker re-checks (I6: the renderer is untrusted)

- Every request names an initiator (or defaults to its own URL); its site must be the renderer's site. `request_from`
  with no initiator is the embedder's trusted path and is refused. Another site's requests belong to another renderer.
- A cross-site response a CORS reader could not see (HTML/XML/JSON, no `Access-Control-Allow-Origin`) is withheld (ORB).

## Streams, downloads, probes (W7.S6.a.a.a.a)

- Both streaming entry points are pulled, not buffered: `StreamOpen` starts a broker task, `StreamRecv` returns one
  `Head`/`Chunk`/`End`/`Idle` event. ORB is applied by holding the `Head` back until the first chunk can be sniffed.
- A download is written by the broker into the BROKER's download directory; the renderer only learns the path. The
  directory argument does not cross the seam.
- `fetch_prefix_until`'s early stop is a closure and cannot cross; the broker reads the whole (capped) range.
- `sessionStorage` stays in the renderer: it dies with the tab's process, which is its lifetime.
- The agent browser loads a clicked link as a document; only the GUI-tab path turns an attachment into a download.

## One reader per socket

The engine calls the seam from background tasks too (the WebSocket pump). When each caller read the socket itself, a
poller that took the lock between "renderer sent its answer" and "renderer reads the next command" swallowed that
command as its own reply, and both ends waited forever (`seam_state` hung in 2 of 3 runs). One thread now reads the
socket and routes `Down::Net` to the seam caller and everything else to the main loop. **A channel shared by a command
loop and a callback needs a demultiplexer, not a lock.**

## How the gate can go red

`--bypass-seam=<entry>` (gate only) makes one entry point skip the seam; in a sandboxed renderer it then tries its own
socket, fails, and that feature goes red (`isolation/tests/seam_state.rs`, `seam_fetch.rs`).

## Requests overlap (FL.H2.g.a)

`Up::Net { id, req }` / `Down::Net { id, reply }`: answers come back in the order fetches finish. The renderer's side is
`Transport::start` (a future, so `join_all` overlaps and timers fire); the broker admits the request (site checks, on its
own thread), then runs it on the network runtime (`Fetcher::net_concurrent`), at most 32 on the wire per renderer and 512
queued. ORB is applied in that task. Because the broker is now legitimately silent-but-busy, the hang deadline counts only
while the renderer is owed nothing (`await_frame`).

Still served one at a time: `PostDocument`, downloads, cookies, storage, WebSocket and the streaming pair
(`StreamOpen`/`StreamRecv`), which the renderer drains with blocking `Transport::call`.

Gate: `isolation/tests/parallel_fetch.rs` (five scripts held 1 s: 1.1 s; the serial-fetcher control: 5.1 s).
