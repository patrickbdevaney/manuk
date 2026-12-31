# NETWORKING — how real sites actually load

## Count the WIRE, not the call

`NET_REQUESTS`/`NET_DUPES` must be incremented where the byte leaves the process, not where the fetch
function is entered. A dedupe layer that counts its own *calls* reports a perfect cache-hit rate while
hammering the network.

## The three mechanisms that actually cut load time, and what each one is for

| Mechanism | Fixes |
|---|---|
| **URL-keyed cache** | the same URL fetched twice by two different subsystems |
| **`INFLIGHT` single-flight coalescing** | the same URL fetched twice *concurrently* — a cache alone never sees the second one, because the first has not landed yet |
| **Per-navigation negative cache (`FAILED`)** | **the one everybody forgets.** A skip-list built from *successes* never remembers a *failure*, so a 404'd asset is retried by every subsystem that wants it. nytimes: **813 fetches, 507 of them duplicates.** |

## The page's own `fetch()`/XHR must actually be performed

They were queued and never made outside the shell — the oracle, `boxes`, and the agent all silently
dropped them. Likely a large share of the oracle's "missing nodes": a page that fetches its content and
never receives it renders its skeleton, which is exactly what a hydration failure looks like.

## A page's `fetch`/XHR **request headers** must reach the wire — dropping them is a silent 401

`fetch(url, {headers})` and `xhr.setRequestHeader(...)` were both no-ops: the JS surface collected no
headers, the pending-request string carried none, and the host hard-coded `Content-Type:
application/json` for every non-GET while sending **nothing** else. So an authenticated request
(`Authorization: Bearer …`) left as an anonymous one and came back 401 — and the page's `.catch`/`onerror`
made it look like a network fault, not a dropped header. Every token-auth SPA read, every OAuth token
exchange, every `application/x-www-form-urlencoded` form-POST failed this way, invisibly.

The fix threads headers end-to-end. JS `__encHeaders` flattens the three shapes a page passes (plain
object, `[name,value]` array, `forEach(value,name)` Headers-like) into `name\x02value\x02…`, appended to
the pending string as `id\x01kind\x01method\x01url\x01headers\x01body` (**body stays the greedy tail** so
it may still contain `\x01`). `drain_pending` parses it back to `Vec<(String,String)>`; the host replays
it onto `manuk_net::request`, defaulting `Content-Type` **only when the page did not set one** (overriding
an explicit form encoding is its own bug). A GET *with* headers is routed through `request` too, not the
cache-carrying `fetch` path — an `Authorization`-bearing GET is not safely shareable across auth contexts.
Response headers are still a stub (`headers.get() -> null`); that is the next half.

## A load budget must be a HARD deadline, not a between-phases courtesy

Checking the clock only *between* phases lets a phase start with a millisecond left and then run for its
full per-request timeout — a 12s budget delivered **21.6s**. Wrap the whole sequence.

Cancelling mid-phase is safe **by construction** only if each phase fetches everything it needs and
*then* applies it to the DOM: a dropped future loses that phase's *enhancement*, never a half-mutated
document.

## Speed is only real if it comes from doing the same work BETTER

*"Fast because we never loaded the images"* and *"fast because we never ran the script"* are two lies
already told and caught here. **A speed claim is only admissible next to a coverage number** — which is
why `crawl-report.sh` prints coverage first and has **no flag to print speed alone.**

---
# Backfill — mechanisms recovered from ticks 1–42 (pre-wiki)

## A browser with NO network timeout is hostage to every dead tracker

`grep -i timeout` over the net layer returned **zero lines**. One subresource that completed its TCP
handshake and then went **silent** stalled the page's `join_all` until the **kernel** gave up — *minutes*,
with the tab frozen. **This is the ordinary condition of the real web**: ad hosts, trackers, beacons and
geoblocked CDNs blackhole connections constantly.

**The contract, not the number:** *the document is what the user came for; a subresource is an
enhancement, and an enhancement that does not arrive in time is dropped.*

**Three deliberately-DIFFERENT deadlines:**

| Deadline | Why |
|---|---|
| **per-request (~8s)** | no single fetch is unbounded |
| **per-page (~12s, HARD)** | the phases are **serial by necessity** (a stylesheet can add an image; a script can add a stylesheet), so six phases × one timeout each is still a **~64s frozen tab** |
| **~30s for the DOCUMENT** | ⚠ **the asymmetry is the point.** Bounding it at the subresource deadline trades *"some sites hang"* for *"some sites are UNREACHABLE"* — a slow-but-healthy origin simply fails to open. **That is a second bug, not a fix.** |

Measured: w3schools **37,786ms → 15,062ms** (Chromium 15.2s), **and structural coverage went UP, 95.7% →
100%** — *the stalls were losing elements too.*

**A budget must be a HARD deadline, not a between-phases courtesy.** Checking the clock only *between*
phases lets a phase start with a millisecond left and run for its full per-request timeout: a 12s budget
delivered **21.6s**. And **a budget that covers one of two identical phases is decorative** —
`finish_loading` ran under the budget while `load_async`, which runs *the same two phases*, had **none at
all**.

## Classic scripts require ordered EXECUTION, not ordered FETCHING

A `for` loop awaiting each `<script src>` before starting the next cost bbc.co.uk **9.3 seconds of pure
waiting**. **Browsers have fetched these concurrently since the 2000s.** Fetch in parallel; execute in
order.

## 74–79% of a page's fetches were the same URL fetched again

Re-running subresource phases after each round of dynamic scripts re-fetched everything from scratch:
**apple.com 282 fetches for 58 distinct URLs (79% duplicate); bbc 484 for ~124 (74%)**. Per navigation,
bbc.co.uk also ran **9 full-document layouts and 4 full cascades**.

**The HTTP cache made them *cheap*, which is exactly why nobody noticed** — *cheap is not free*, and each
still costs a body clone of a multi-megabyte script.

**Four traps in one area:**

1. **Keying the image cache by `(node, url)`** still fetches one sprite **nine times** if nine elements
   name it. **Key by URL.**
2. **A skip-list built from SUCCESSES never remembers a FAILURE** — every blocked tracker and 404 is
   re-fetched on every round. **A news front page is MADE of images that fail:** nytimes **813 fetches, 507
   duplicate**; theguardian **431 of 576 (75%)**. **Remember the ATTEMPT, not the win.**
3. **The preload scanner and the loader race for the same stylesheet** — you need **single-flight
   coalescing**, because a cache alone never sees the second request (the first has not landed yet).
4. **Count the WIRE, not the call.** A dedupe layer that counts its own *calls* reports a perfect
   cache-hit rate while hammering the network. *A repeat call served from cache costs nothing; a repeat
   network request costs the user money on a metered link.*

Result: theguardian **19,175ms → 3,110ms**; nytimes 863 calls but only **335 network requests, 4 duplicate**.

## Keep-alive connections DIE with the Tokio runtime that spawned them

A process-global pooled `hyper` client's idle connections are driven by the runtime that created them.
**Building a fresh multi-thread runtime per navigation killed every warm connection**, so **every
navigation re-did DNS + TCP + TLS from cold.** *One runtime for the process lifetime.*

This is also the prerequisite for parallel subresource fetching: **without a shared pool, parallelism just
opens more cold connections.**

## Preconnect only pays off if it warms the SAME rustls session cache the navigation uses

A preconnect is a **TCP+TLS handshake only, no HTTP request**. The mechanism that makes it worth anything:
the connector is a **shared `OnceLock` cloned into BOTH the pooled client and the preconnector**, so the
speculative handshake populates **the same rustls session cache** the real navigation resumes from.

Constraints from Chrome's own experience: it **reaps idle preconnected sockets at ~10s** and warns that
**over-preconnecting saturates the pool**. And because preconnect **leaks navigation intent** (DNS+TCP+TLS),
it must be **user-initiated and same-origin only**.

## Stream hyper bodies with `BodyExt::frame()`, never `collect()`

`collect()` **buffers the whole body and destroys streaming**. Feed each `Frame`'s `Bytes` straight to
`parser.process(chunk)`, with `async-compression` wrapping the chunk stream **before** the parser for
`Content-Encoding`.

## `SameSite` is ASYMMETRIC — and getting it backwards ships the exact CSRF it prevents

- A **subresource** is judged cross-site against the **current top-level site**.
- A **top-level navigation** must be judged against the **INITIATOR** — because *the destination BECOMES
  the top level.*

**Comparing a navigation against the current top-level site would ship `SameSite=Strict` cookies on a
cross-site link click — precisely the case `Strict` exists to prevent.**

**Cookie rules that carry real security weight:** `Domain` **may not be a public suffix** (`Domain=com` —
the classic supercookie hole; **an unknown suffix must FAIL CLOSED**); **an insecure origin may not SET a
`Secure` cookie** ("Leave Secure Cookies Alone" — otherwise plaintext HTTP overwrites the HTTPS session);
`Max-Age` beats `Expires`; send-order is longest-path-then-oldest; **path matching respects segment
boundaries** (`/application` does **not** match `Path=/app`).

**And cookies must be attached INSIDE the redirect loop**, not only at the initial send site — `Set-Cookie`
must be stored before the next hop and the `Cookie` header recomputed per new host, **or a login that
redirects loses its session.**

**The live jar path enforces this only where it has request context — the page's own `fetch`/XHR.** For
a long time the asymmetric logic above lived in `storage.rs` with **zero callers**: the network's real
cookie attachment (`send_once`) called `jar.cookie_header(url)`, which judges by host alone and so shipped
**every** cookie — `Lax` and `Strict` included — on a *cross-site* `fetch()`. A page on `evil.example`
doing `fetch("https://bank.example/api")` got the bank's session cookie attached **and** read the
response: the exact CSRF/credential-leak `SameSite` exists to stop. The fix threads the **initiator** (the
page's document URL — available at the `finish_loading` fetch chokepoint as `self.final_url`) down to
`send_once`; a script-initiated request is never a top-level navigation, so `cookie_header_subresource`
withholds `Lax` **and** `Strict` cross-site and sends only `SameSite=None`. Same-site (by registrable
domain, so `app.bank.example` → `bank.example` is same-site) is unchanged. Document navigations and
subresource loads still pass `initiator = None` (the flat jar) — wiring their context is the follow-on;
this tick closes the readable-response `fetch`/XHR vector, which is the one that leaks data to script.

## `__Host-`/`__Secure-` name prefixes are a promise the client must KEEP, or it is worse than useless

A server that names its session cookie `__Host-sid` is opting into an integrity contract: *"reject this
unless it could not have been planted by a sibling-subdomain or plaintext-HTTP attacker."* A client that
stores a prefixed cookie whose preconditions do not hold has silently defeated the exact defence the name
requests — so the enforcement is not optional polish, it is the whole point of the feature (RFC 6265bis
§5.5). Enforce at `parse_set_cookie`, the ONE chokepoint both the network `Set-Cookie` path and
`document.cookie` writes funnel through:

- **`__Secure-`** → require the `Secure` attribute.
- **`__Host-`** → require `Secure` **and** host-only (**no `Domain` attribute**) **and** resolved
  `Path` exactly `/`. The Domain ban is what makes it un-forgeable from a sibling subdomain; the `Path=/`
  makes it un-shadowable by a narrower-path cookie.

Two traps: the prefix match is **case-insensitive** (`__hOsT-` still binds), and the `Path=/` test is
against the **resolved** path — a prefixed cookie with no explicit `Path` set from a deep URL inherits a
non-root default-path (`/app`) and must be dropped, not silently accepted.

## Two proxy details that are the difference between privacy and a leak

1. **Hand the target host to SOCKS5 as a DOMAIN NAME, never resolved locally** — so DNS happens at the
   proxy and does not leak the destination.
2. **A dead proxy must ERROR, never silently fall back to a direct connection** — a silent fallback leaks
   the user's IP, *which is the exact thing the proxy was for.*

## Charset sniffing is a definitive reuse

**`encoding_rs` is Gecko's** WHATWG-Encoding implementation (used in Firefox since 56); **`chardetng` is
Firefox's** fallback detector. Only the **orchestration** is hand-rolled, in WHATWG order: **BOM (peek 3
bytes) → HTTP `Content-Type` charset → `<meta>` prescan of the first 1024 bytes → chardetng → default.**
Content-decoding (gzip/br/deflate) **precedes** charset decoding.

## A download STREAMS to disk; only a document is buffered

**A document is bounded; a download is not — and they must not share a memory model or a deadline.** The
navigation entry point `fetch_document_or_download(url, dir)` decides between them **from the response
headers, before touching the body** (`is_attachment` on `Content-Disposition` / a non-renderable
`Content-Type`). A document is buffered (correct — HTML is small) and cached; a download is streamed
**decoded, chunk-by-chunk (64 KiB), straight into a `<name>.part` file** that is atomically renamed on
completion, so the file **never exists whole in RAM** and a half-written download never appears under its
real name.

**Two deadlines, not one.** The header/connect phase and the *document* body read share one `timeout_at`
deadline (`document_timeout`, ~30s) — a slow-but-alive server must not hang the tab, which is the Bar-0
reason that deadline exists. The **download body is deliberately let out from under it**: a multi-GB
transfer taking minutes is *correct*, not a hang. The old path applied the 30s document deadline to the
whole download and buffered it in a `Vec<u8>` — so a large file OOM'd or was killed mid-transfer and
surfaced as a network fault. That is the defect this closes.

**What the streaming path must NOT drop, because the buffering path did it for free.** Splitting header
detection from body consumption means re-doing, not skipping, everything `send_once`/`fetch_inner` gave the
buffered fetch: the **HTTP cache** get/put, the **wire-request accounting** (`NET_REQUESTS` + the dedup set
`G_DEDUP` reads), and **cookie carry + `Set-Cookie` storage**. The last is the trap — `send_raw` (unconsumed
body) has *no* cookie behaviour, so the streaming path uses `send_raw_with_cookies`, which attaches the
jar's `Cookie:` header and stores any `Set-Cookie` (login persistence) exactly as `send_once` does, but
leaves the body unconsumed to stream. Miss it and a logged-in navigation drops its session cookie.

## HTTP/2's win is gated on SUBRESOURCES, not on the document fetch

Advertising `h2` over ALPN is cheap and correct — but **multiplexing's payoff is real only with many
same-origin subresources.** A top-level-document-only fetch gains little over HTTP/1.1 keep-alive.

## The bot-wall fingerprint surface is known — and matching it IS the evasion

CDNs key on **TLS ClientHello (JA3/JA4)**, the **HTTP/2 fingerprint** (SETTINGS / pseudo-header / priority
order), **header order and casing**, `User-Agent`, and JS-environment probes. Tooling that matches these is
**by definition bot-evasion**.

**Two facts make an honest line drawable:** `Mozilla/5.0` is a **universal legacy token every browser
sends** (a "modern browser" marker, not impersonation), and **Cloudflare DOCUMENTS the
`cf-mitigated: challenge` response header** specifically so legitimate clients can *detect* a challenge — a
first-party signal, so **honest detection is the opposite of reverse-engineering.**

> **The strategic argument, not merely the ethical one: impersonation substitutes for the very capability
> that closes the coverage gap.**

## Native `<form method=post>` submission — POST navigation, and POST→redirect→GET

A GET form builds a query URL (`forms::submission_url`); a **POST form builds a request body** and
navigates by POSTing it — the classic login/signup/checkout that isn't JS-intercepted. Before T4 this
was a logged no-op ("method=post is not implemented — nothing was sent"), so those forms did nothing.

**The three pieces, all pre-existing but unwired:** `forms::urlencoded_submission` encodes the
successful controls as `application/x-www-form-urlencoded` into the **body** (never the URL — a
password in a query leaks into history and `Referer`); `net::post_document` POSTs under the document
deadline; `page::prefetch_document_post` runs the same off-thread subresource prep as a GET nav so the
page swaps in identically.

**POST→redirect→GET is the load-bearing detail.** Server login flows almost universally answer a
successful POST with a `303`/`302` to a dashboard (the PRG pattern — so a browser Back doesn't
re-submit). `post_document` therefore follows a `3xx` as a **GET of its `Location`**, and the
redirected page is what renders. Miss this and every login "works" but shows a blank 303 body.

**Cookies must flow across the redirect.** A POST navigation is **top-level**, so it uses the flat
cookie jar (`initiator=None`): the `Set-Cookie` the login response set is stored and then attached to
the followed GET — which is the entire point, or the user lands logged *out*. (Cross-site
POST-navigation `SameSite` — withholding `Strict` — is the follow-on; a same-site login is correct.)

**A file-input form is refused here, LOUD.** `urlencoded_submission` cannot carry file bytes, so a
`multipart/form-data` upload goes through the OS file-picker path (`forms::multipart_submission`), not
a urlencoded POST that would silently drop the files.

## Cross-site POST navigation withholds Lax/Strict (the form-POST CSRF defence)

A native `<form method=post>` navigation is a **top-level navigation with an *unsafe* method**, so
its `SameSite` rule matches a subresource's, not a top-level GET's: a **cross-site** POST withholds
both `SameSite=Lax` and `SameSite=Strict` (only `None` crosses). This is the CSRF defence — it stops
`evil.example` auto-submitting a form POST to `bank.example` with the victim's session cookie.

`post_document(url, ct, body, initiator)` threads the **submitting page's URL** as the initiator
(captured before the URL bar repoints) and hands it to `send_once`, which applies
`cookie_header_subresource` — same-site (incl. subdomains) sends everything so the ordinary login
lands logged in; cross-site sends only `SameSite=None`. The POST→redirect→GET follow stays flat-jar:
a top-level GET is `Lax`-eligible, so the dashboard the login redirects to is logged in even when the
action host differs from the form host. (Lax is sent on *safe* top-level navigations; withheld on the
unsafe POST — that asymmetry is the whole point.)

## CORS is a READ barrier, and a missing check leaks every cross-origin body

`SameSite` decides which *cookies* ride a request; **CORS decides whether the page may READ the
response** to a cross-origin `fetch()`/XHR. They are different halves of the same-origin policy and
both must hold. For a long time only the first existed here: the shell's `pump_fetches` performed the
request and handed the body straight back to the page regardless of origin, so
`fetch("https://api.other.example/data")` from `https://app.example/` **always** resolved with the
body — a cross-origin read the server never opted into. Chromium blocks exactly this.

`net::cors::fetch_response_readable(page_origin, request_url, response_headers, with_credentials)` is
the decision, and it is a **pure function** (the whole gate is unit tests, no socket): same-origin is
always readable; cross-origin is readable only when the response's `Access-Control-Allow-Origin`
(ACAO) opts in — `*` for an **uncredentialed** request (the wildcard may **not** carry credentials),
or a byte-exact echo of `page_origin`; a **credentialed** cross-origin read additionally needs
`Access-Control-Allow-Credentials: true`; a **missing/blank ACAO blocks** (silence is not consent).
Origins are compared as serialized tuples (`scheme://host[:port]`, default port omitted), so a
scheme, host, **or** port difference is cross-origin, and an opaque origin (`data:`) fails closed.

**A blocked read is a network failure, not an empty success.** `pump_fetches` settles the request
with `status 0`, which the JS glue turns into a rejected `fetch()` Promise (`TypeError: Failed to
fetch`) — the same shape Chromium produces — so page error-handling runs instead of the page seeing a
silently-empty body. A cross-origin request also now carries an `Origin` header (as every browser
does), so a server doing *reflective* ACAO can echo it and the read is allowed. The check fires
**only in `pump_fetches`** (script-issued subresources); top-level document navigation is
cross-origin by nature (that is what a link is) and is untouched. Default `fetch()` credentials mode
is `same-origin`, so a cross-origin request is modelled as **uncredentialed** (`with_credentials =
false`); a per-call credentials mode and the CORS **preflight** (the `OPTIONS` round-trip a non-simple
request must pass *before* it is sent) are documented follow-ons — this is the response read barrier,
the part whose absence leaked every body.

## Response headers are readable — `headers.get()` is not hard-coded to null

A page reads a `fetch()`/XHR response's status and body, and it reads the response's **headers**:
`response.headers.get('content-type')` to branch on the payload shape, `Link` for pagination,
`X-RateLimit-Remaining` before the next call, `ETag` for a conditional re-fetch. For a long time the
JS `Response` was built as `{ …, headers: { get: () => null, has: () => false, forEach: () => {} } }`
and XHR's `getResponseHeader`/`getAllResponseHeaders` were `=> null` / `=> ""` — the server's headers
never reached the page. This is the read-side twin of the tick-148 gap where the page's *request*
headers were dropped: there the request reached the server stripped, here the response reached the
page stripped.

**The fix threads the real header list from the wire to the page.** `manuk_net::request` already
returns `resp.headers: Vec<(String, String)>`; both fetch pumps (the shell's `pump_fetches` and the
page's own `finish_loading`) now carry it into `Page::resolve_fetch(id, status, body, headers, …)` →
`manuk_js::resolve_fetch` → `event_loop::deliver`, which serializes the pairs as a JS array literal
and calls `__deliver(id, status, body, headers)`. `__makeResponse` builds a real `Headers` over that
list and XHR stores it as `_respHeaders`.

**The `Headers` semantics are the Fetch standard's, not a lookup table.** `get(name)` matches the
name **case-insensitively** (HTTP field names are case-insensitive — a page asking for
`'Content-Type'` finds a server's `content-type`) and comma-joins repeated fields; `has(name)` is the
same match; `getAllResponseHeaders()` emits one `name: value\r\n` line per field with the name
lower-cased. A header the server did not send is `null`, not `""` — the distinction a page's
`if (r.headers.get('x-foo'))` depends on. An **empty** header slice yields a `Headers` whose `get`
returns null, so the mock-fetcher event loop (which delivers with no headers) and every pre-existing
caller keep working unchanged — the plumbing is additive.

**Bound: cross-origin exposure is left to the CORS read barrier.** The barrier already blocks an
unreadable cross-origin *body* wholesale (settling `status 0`), so a page cannot read headers off a
response it cannot read at all. The finer per-header `Access-Control-Expose-Headers` safelist — which
in Chromium hides non-safelisted headers even on a readable cross-origin response — is a documented
follow-on; same-origin (the common case for header inspection) exposes the full list, which is
correct.

## `fetch(url, {signal})` honours AbortController — cancellation is not a no-op

`AbortController`/`AbortSignal` existed as globals (so `new AbortController()` didn't throw), but
`fetch` never read `opts.signal` — so `controller.abort()` did **nothing** to the request. This is the
single most common way modern code cancels a fetch: every React `useEffect(() => { const c = new
AbortController(); fetch(url, {signal: c.signal})…; return () => c.abort(); }, […])` depends on it, and
React 18 StrictMode's deliberate double-mount *relies* on the first request being cancelled — without
it the component sets state after unmount (the "can't update state on an unmounted component" race) and
StrictMode's effect-cleanup contract is silently broken.

**`fetch` now honours the signal, in three cases:**
- **Already aborted** when `fetch` is called → returns a **synchronously rejected** Promise and queues
  **no** network request at all (the host never sees it).
- **Aborted in flight** → the Promise rejects with the signal's `reason`, and the pending callback is
  **dropped from `__fetchCb`** so a later host delivery (`__deliverFetch(id, …)`) finds no callback and
  is a no-op — the response body can never resolve an already-cancelled fetch.
- **Never aborted** → unchanged; the request queues and resolves normally (an empty/absent signal adds
  nothing).

**The reject reason is a `DOMException` named `AbortError`,** per the Fetch/DOM standard — code
everywhere branches on `err.name === 'AbortError'` to tell a *cancel* apart from a real network
failure (a cancel is expected and swallowed; a failure is surfaced). The default abort reason in both
`AbortController.prototype.abort()` and the static `AbortSignal.abort()` was `new Error('AbortError')`
(whose `.name` is `'Error'`, not `'AbortError'`) — now a `DOMException(…, 'AbortError')`. Residue:
`XMLHttpRequest.prototype.abort()` is still a no-op (the XHR cancel path is a separate, rarer lever —
`fetch` is what the frameworks use), and `AbortSignal.timeout()` marks the signal aborted but does not
yet reject an in-flight fetch bound to it (needs the timer to route through the same drop path).

## `fetch(FormData)` sends multipart/form-data — a File is uploaded, not dropped

A `FormData` body has exactly one correct wire encoding: **`multipart/form-data`**. It is the only
encoding that can carry a file, which is the entire reason `FormData` exists. But `fetch(url, {body:
fd})` did `String(fd)`, and `FormData.toString()` is **urlencoded** — so a File part became
`String(file)` = `"[object File]"`. Every uploaded avatar, attachment, and document was **silently
dropped** and replaced with that placeholder; the server received a text field named after the input
whose value was the string `[object File]`, and the upload "succeeded" with no file. This is the
read/write mirror of the other silent-drop bugs (tick 148's dropped request headers, tick 167's
dropped multi-select values): the request reached the server *structurally intact but missing its
payload*.

**The fix encodes a FormData body as multipart, for both `fetch` and `XMLHttpRequest.send`.** A new
`FormData.prototype.__multipart(boundary)` walks the parts: a value that is a Blob/File (detected by
its `__blobText`) is emitted with `Content-Disposition: form-data; name="…"; filename="…"`, its own
`Content-Type`, and its content; a plain value is a simple text part. `fetch`/`send` generate the
boundary (`__multipartBoundary()` — `Math.random`-based, which is fine because a boundary only needs
to not occur in the body, not to be unguessable) and set `Content-Type: multipart/form-data;
boundary=…`, **replacing** any page-set Content-Type — because only the browser knows the boundary, a
page that set its own Content-Type for a FormData body would produce an unparseable request, so every
browser overrides it (`__withContentType` strips the old one first). `FormData.toString()` stays
urlencoded for the code that stringifies a FormData directly (`new URLSearchParams(fd)`); only the
request-body path changed.

**Bounds/residue.** A File's content is the Blob's `__blobText` (a JS string; the engine has no
byte-accurate binary body path yet — the same lossy-UTF-8 limitation the Blob layer already has), so a
text/JSON upload is exact and a true-binary upload rides the existing one-char-per-byte convention.
`FormData` detection is a duck-typed `__isFormData` flag rather than `instanceof FormData` (the
constructor can be shadowed). The native `<form enctype="multipart/form-data">` submission path (not
the JS `fetch`/XHR path) is a separate mechanism.

## `XMLHttpRequest.abort()` honours the cancellation — a late response no longer fires `onload`

`abort()` was `function() {}` — a literal no-op. So a cancelled XHR still fired `onload` with its full
response the moment the host delivered it: a search-as-you-type box that fires a request per keystroke
and `abort()`s the stale one would **apply the old response over the new** (the classic stale-result
race), and every request library's XHR cancel path did nothing. This is the XHR twin of the tick-172
`fetch`/AbortSignal gap.

**The fix drops the pending callback and fires the abort events.** `abort()` now `delete`s the request
from `__xhrObj`, so a later `__deliverXhr(id, …)` finds no object and is a **no-op** — the response
cannot resolve a cancelled request (the same drop-the-callback mechanism `fetch`'s abort uses). It
resets `status`/`responseText` to the cancelled state and fires `readystatechange` → `abort` →
`loadend` (the XHR standard's abort() event order), leaving `readyState` at `UNSENT`. Residue: an
`AbortSignal` passed to an XHR (rare) is still not wired; `abort()` on an already-delivered request is
a no-op (correct).

## `response.body` is a real `ReadableStream` — a streamed answer renders at all

The canonical streaming read on the modern web is three lines:

```js
const reader = (await fetch(url)).body.getReader();
for (;;) { const {done, value} = await reader.read(); if (done) break; render(decode(value)); }
```

Until tick 196 the first of those lines threw. `__makeResponse` hardcoded **`body: null`**, and
`ReadableStream` was one of the `__inertNames` stubs — a *named, empty constructor* with no
`getReader` on its prototype. So `res.body.getReader()` raised a `TypeError` **inside the response
handler**, which took the rest of the handler with it.

**The symptom is not "the answer streams in slowly" — it is that the answer never appears.** Every AI
chat (claude.ai, ChatGPT, Gemini), every cloud-console live-log tail and every inference token stream
ships this exact loop, so the entire class rendered blank. This was named the **#1 unlock** by the
Phase-0 edge audit, and it was one file.

**`typeof` would have lied.** `typeof ReadableStream === 'function'` was ALREADY true against the
inert stub, and `'body' in res` was already true against the `null`. The gate therefore asserts a
reader that actually **reads** — the `g_globals` lesson, restated: assert behaviour, never a name.

**What was built.** A real `ReadableStream` — a chunk queue plus a list of `read()` calls parked on an
empty queue, which is the entire mechanism; `enqueue`/`close`/`error` settle parked readers.
`getReader()` (locking, with `ReadableStreamDefaultReader`: `read`/`releaseLock`/`cancel`/`closed`),
`locked`, `cancel()`, `tee()` (an AI SDK forks the token stream — one branch to the UI, one to a log)
and `Symbol.asyncIterator`, so `for await (const chunk of res.body)` works as the short spelling.
`Response` gained a **lazy** `body` (constructing it eagerly would allocate a byte copy for every
response a page only calls `.json()` on), an honest accessor-backed `bodyUsed` that flips on *any*
consumption route, plus `arrayBuffer()`, `bytes()` and `blob()`.

Defining it here, ahead of the inert sweep that runs **last**, is what suppresses the stub — the same
ordering mechanism `AbortSignal` uses.

**The honest boundary, stated out loud.** The body reaches JS **fully buffered**: the host path
`manuk_net::request` → `NavEvent::PageFetch` → `event_loop::deliver` carries one `String` embedded as
a JS string literal, so this stream yields its chunks from memory, not off the wire. The *page's* code
path is entirely real — the pump loop, `done`, `TextDecoder` and SSE framing all execute exactly as
written, and the answer renders. But incremental wire-level delivery needs a per-chunk channel through
shell → page → js that does not exist below `manuk_net::fetch_streaming` (wired only to the document
loader), and that is a **subsystem, not a tick**. It is residue, and it is not claimed here. Until it
lands, a long answer appears in one go rather than token by token.

Residue: incremental wire-level chunking (above); `EventSource`/SSE remains an honest stub, so a page
using `new EventSource()` rather than fetch-with-streaming is still unserved; a double `text()` is
permissive rather than rejecting on `bodyUsed`; no BYOB readers, no backpressure (`desiredSize` is a
constant), no `WritableStream`/`TransformStream`/`pipeThrough`.

## Incremental delivery — the answer TYPES ITSELF OUT (`FetchStreamEvent`)

Tick 196 gave the page a real `response.body` to read from; it could still only be *fed* the whole
body at once, because `Page::resolve_fetch` settles a request with one complete `String`. So a
streamed answer appeared in a single lump the moment the server finished. This is the other half.

**`manuk_js::FetchStreamEvent`** is the shape the buffered path cannot express:

| step | meaning |
|---|---|
| `Head { status, headers }` | **where the page's `fetch()` promise resolves** — body still arriving |
| `Chunk(Vec<u8>)` | raw body bytes, as they come off the wire |
| `End` | the pump loop sees `{done: true}` |

One entry point per layer carries it: `Page::deliver_fetch_stream` → `manuk_js::deliver_fetch_stream`
→ `PageContext::deliver_fetch_stream` → `event_loop::{deliver_head, deliver_chunk, deliver_end}`.

**Resolving at the HEADERS is the load-bearing detail.** A real `fetch()` promise settles when the
response headers arrive, not when the body ends — that is precisely what lets a page take a reader
and pump while the rest is still in flight. Resolving at the end instead would make `response.body`
a stream that is always already complete, which is the buffered behaviour wearing a stream's costume.

**Each step runs the page's reactions before returning,** and `Page::deliver_fetch_stream`
re-cascades + re-lays-out afterwards, guarded on the dirty bit. That guard is what makes the answer
render *between* chunks rather than only at the end, at no cost for a chunk the page ignores.

**Bytes stay bytes across the Rust↔JS boundary.** `js_bytes_literal` emits one `\u00NN` escape per
byte and `__bytesFromLatin1` reads it back with `charCodeAt(i) & 0xff`. **Not**
`String::from_utf8_lossy`: a chunk boundary lands wherever the wire put it, which is routinely in the
middle of a multi-byte sequence, and lossy decoding would substitute U+FFFD and silently corrupt the
text.

**`TextDecoder` gained `{stream: true}`,** which the same fact makes mandatory. It now holds an
incomplete trailing sequence back (walk back over the `10xxxxxx` continuation bytes to the lead byte;
if the run is shorter than the length that lead byte announces, keep it) and prepends it to the next
call. Every streaming client on the web passes this flag; without it the whole `response.body` path
mangles any non-ASCII answer — "café" split after `0xC3` becomes a replacement character.

A streaming `Response` keeps a **buffered mirror** so `text()`/`json()` still work, but **drops it the
moment the page takes a reader** — otherwise an SSE stream that never ends would accumulate a copy of
every token forever. A page that streams does not also buffer. `clone()` on a still-streaming
response throws; `body.tee()` is the honest way to fork it.

Residue: the host side still calls the buffered `resolve_fetch` — `shell/src/gui.rs::pump_fetches`
uses `manuk_net::request`, and `manuk_net::fetch_streaming` is GET-only with no request headers, so
wiring the two (plus a `NavEvent` per step) is the next tick. Until then this path is exercised by
the engine and its gate, not by live navigation. `EventSource`/SSE and XHR `readyState 3` are still
stubs and should ride this same spine.

## The wire is connected — `request_streaming` + `PageFetchStream` (finish-line lever 1, done)

Tick 197 built the engine spine but the host still called the buffered `resolve_fetch`, so nothing
streamed during real navigation. This closes it.

**`manuk_net::request_streaming(method, url, headers, body, on_head, on_chunk)`** is to a page's
`fetch()` what `fetch_streaming` is to the document. It adds the three things the document-loader
version cannot do — an arbitrary **method**, request **headers** (an API call without its
`Authorization` is a 401) and a request **body** — and one it does not do: **`on_head` fires with the
response metadata before the body starts arriving.** Returning `ResponseMeta` at the end, as
`fetch_streaming` does, cannot express "headers now, body later", and handing the page its headers
only once the body finished would give it a stream that is already complete.

Redirects follow the browser rule: 301/302/303 rewrite to a bodiless `GET`, 307/308 replay method and
body as-is.

**`NavEvent::PageFetch` became `NavEvent::PageFetchStream { gen, id, event }`** — one event per step
instead of one per response. The worker sends `Head` the instant headers land, a `Chunk` per piece off
the socket, then `End`; the `gen` guard still drops a response for a page the user has navigated away
from.

**The CORS read barrier moved to the headers, and is strictly stronger there.** The buffered path
read the entire cross-origin body and *then* decided it was unreadable. Now a response the server did
not opt into sharing is refused before a single body byte is forwarded, with the chunk callback
dropping the rest on the floor. Still surfaced as Chromium does — `status 0`, rejecting the page's
promise with a `TypeError`.

**Failure has two shapes and they are not the same.** A failure *before* the headers must reject the
promise (`Head { status: 0 }`); one *after* them can only truncate the body, so it sends `End` — a
page whose reader never sees `done` spins forever waiting for an answer that is not coming.

**On the UI thread**, the follow-on work (re-pump the fetch queue, history ops, messages, persist
cookies/storage) runs **only on `End`** — doing it per chunk would re-drain the queue and re-save
cookies on every token — while `rerender()` runs on **every** step, which is the visible half of
streaming.

The gate is a timing claim, because that is the only kind buffering cannot fake: a raw-TCP server
sends the headers, half the body, then holds the rest back for 250ms. The first chunk must be
delivered at least 200ms before the last. Proven RED by making the implementation collect the body
and hand it over at the end — `chunks=1, first=last=253ms`, exactly the failure the claim names.

## WebSocket transport — borrowed, not hand-rolled (tick 200)

Phase-0 finish-line lever 3. The page-facing `WebSocket` constructor has existed for a while as an
**honest stub**: it constructs, then reports failure, so a live-news site's live-blog silently never
updated rather than throwing a ReferenceError. `manuk_net::websocket::WebSocketConn` is the transport
that makes it real.

**Borrowed from `tokio-tungstenite`.** RFC 6455 framing, client-side masking, the close handshake,
continuation frames and ping/pong are exactly the wheel that should not be reinvented — and getting
masking or the close handshake subtly wrong yields a connection that works against one server and
hangs against another.

**But the TLS is ours, and that is load-bearing.** `tokio-tungstenite`'s TLS features pull an
unpinned `tokio-rustls`, and cargo's feature **union** would re-enable the `aws-lc` backend across the
whole dependency graph — the exact failure already documented in `engine/net/Cargo.toml`, which once
broke the Windows build outright (`link.exe: exit code 1104`). So the crate is taken with
`default-features = false, features = ["handshake"]`, we connect the socket and run TLS with the
ring-pinned connector (`proxy::tls_connect`, now `pub(crate)` for exactly this), and hand tungstenite
a ready stream via `client_async`.

**Subprotocols are negotiated, not assumed.** The handshake request is built by hand so
`Sec-WebSocket-Protocol` can carry the page's offered list, and `protocol()` reports what the
**server** chose. A client that offered `["chat.v1", "chat.v0"]` and got `""` back must not then
speak chat.v1 at it.

Ping/pong are consumed rather than surfaced: they are keepalive, not page data, and the `WebSocket`
API does not expose them either.

**The close handshake is a real trap, and the gate caught it.** The first version of the gate's
*server* returned as soon as it read a `Close` frame. tungstenite replies to a close from inside
`next()`, so bailing out on the first Close drops the socket before the reply is flushed — and the
client correctly reported `Connection reset without closing handshake`. That is not a client bug: a
server that drops the socket is indistinguishable from a crashed one, and a browser is right to
surface it as an unclean close. The fix is to keep polling and let the loop end on its own.

Gated against a **real server** (tungstenite's accept side, not a mock of our own client): handshake
completes, subprotocol negotiated, text and binary round-trip intact, **the server pushes a message
the client never asked for** — the capability polling cannot express and the whole reason this
transport exists — and a clean close is observed as end-of-stream so a page's `onclose` fires instead
of hanging.

Residue: the page-facing JS `WebSocket` is **still the stub** — wiring this transport to it (plus the
shell's event pump, a per-connection id, `onopen`/`onmessage`/`onclose`/`onerror`, `bufferedAmount`
and `binaryType`) is the next tick, and finishes lever 3. No permessage-deflate (offered by many
servers, optional by spec), no auto-reconnect (correctly the page's job), no `Blob` binaryType yet.

## The page-facing `WebSocket` connects (tick 201) — lever 3's other half

Tick 200 built the transport; the JS `WebSocket` was still the honest stub. It now queues ops for the
host and receives events back — the same shape `fetch` uses, because the host owns the socket.

**Page → host: `WsOp`** — `Connect { url, protocols }`, `Send { data, binary }`, `Close { code,
reason }`, drained via `Page::take_ws_ops()`.
**Host → page: `WsEvent`** — `Open { protocol, extensions }`, `Message { data, binary }`,
`Sent { bytes }`, `Error`, `Close { code, reason, clean }`, delivered via
`Page::deliver_ws_event()`, which runs the page's handlers and re-renders if they changed the DOM.

**What the stub got wrong beyond not connecting.** It pre-filled `socket.protocol` with the client's
*first offered* subprotocol. `protocol` is what the **server** selects, and it is empty until it
does — pre-filling it tells the page a negotiation happened when none has.

**`send()` before OPEN still throws `InvalidStateError`.** That is the spec and clients are written
for it; what is new is that a socket can actually *be* open. `send()` after CLOSING drops the frame
rather than throwing, also per spec.

**`close()` moves to CLOSING(2), not straight to CLOSED(3)** — the closing handshake is not instant,
and a page that watches `readyState` sees the real intermediate state.

**Bytes stay bytes, again.** Frames cross as one char per byte, and the Rust side decodes with
`c as u32 & 0xff` rather than `as_bytes()` — the latter would UTF-8-encode 0x80..0xFF into two bytes
each and corrupt every binary frame. `binaryType` then decides the page-visible shape
(`arraybuffer` → `ArrayBuffer`, otherwise `Blob`); a client that set one and got the other breaks on
the first byte it reads.

**The `error` event carries no detail to the page,** deliberately — the spec withholds it because it
would be a cross-origin information leak. The message rides along for our logs only.

Gated by `g_websocket`: the connect op carries URL + offered protocols; `send()` before open throws
`InvalidStateError`; `onopen` reports the *server's* protocol and `readyState 1`; a frame sent from
`onopen` reaches the host queue; **an unprompted server push lands in `onmessage` and mutates the
DOM**, twice, appending; a binary frame preserves `0xFF`; `onclose` reports code, `wasClean` and
`readyState 3`. Proven RED by making `deliver_ws_event` not reach the page — `onopen` never fires and
the status stays at the pre-connect value.

Residue: **the shell is not wired yet** — nothing calls `take_ws_ops`/`deliver_ws_event` from
`gui.rs`, so this is engine-reachable but not yet live during browsing. That is the next tick and the
true end of lever 3; it needs a per-connection task holding the `WebSocketConn` plus an mpsc from the
UI thread for sends (bidirectional, unlike fetch). `bufferedAmount` decrements via `Sent` but nothing
emits it yet; no `Blob` binaryType read path; no permessage-deflate.

## WebSocket is LIVE in the browser (tick 202) — lever 3 complete

`gui.rs::pump_websockets` is the last piece: the page's ops now reach a real socket during ordinary
browsing.

**Why it is not shaped like `pump_fetches`.** A fetch is one request and one response, so its worker
can be a fire-and-forget task. **A socket stays open and is written to long after it was opened**, so
each connection gets a task that owns the `WebSocketConn` plus an `mpsc::UnboundedSender` the UI
thread queues frames onto (`App::ws_send`, keyed by socket id). The task `select!`s between "the page
wants to send" and "the server said something" — the only way to service both without one starving
the other, and the reason a polling loop would not do.

**Dropping the sender IS the close signal.** `WsOp::Close` removes the entry; the task's `rx.recv()`
returns `None`, completes the closing handshake and reports the real close back. So the page's
`onclose` reflects what actually happened rather than an optimistic local guess.

**Navigation closes every socket** — `ws_send.clear()` beside the `nav_gen` bump. A live-chat socket
must not keep streaming into a document the user has left, and the `gen` guard drops any frame
already in flight.

`WsEvent::Sent { bytes }` is emitted once a frame is actually on the wire, which is what makes
`bufferedAmount` fall — a client polling it to avoid flooding a slow socket now gets a real answer.
A failed connect sends `error` then `close(1006, wasClean: false)`, which is what a reconnect loop
backs off on.

**Gated by composition, because the shell itself cannot be.** `gui.rs` has no UI harness (the same
honest limitation as T6.1 agent-click and the tick-198 fetch wiring). But the *composition* is the
part that can silently disagree, so `g_websocket_live` does exactly what `pump_websockets` does, in
the same order, with a **real server** in the middle: drain the page's ops, connect a real
`WebSocketConn`, resolve the page's relative `'/live'` against the document URL, put the page's own
frame on the wire, pump the replies back, and assert the DOM reads
`offline[pong:ping][push](closed 1000)`. If the two halves disagreed about the op encoding, the
one-char-per-byte convention, the subprotocol or the close semantics, that gate fails where the unit
gates pass.

Residue: no `Blob` binaryType read path; no permessage-deflate; no auto-reconnect (correctly the
page's job); the close CODE from the server is not yet threaded through `WebSocketConn::recv` (a
clean close is reported as 1000 regardless of what the peer sent). Finish-line levers 4
(scroll-anchoring) and 5 (forced reflow) remain.

## `EventSource` (SSE) connects — built on our own fetch (tick 205)

The last piece of finish-line lever 1's stated scope ("ReadableStream + real SSE + readyState-3
XHR"). `EventSource` used to construct and then report that it could not connect — honest, and far
better than throwing, but it left every live-updates page dead: score tickers, CI/deploy log tails,
notification streams, dashboard metrics, and the many AI chats that use SSE rather than
fetch-streaming.

**It is implemented on top of our own `fetch`, and that is why it is small.** Ticks 196-198 made
`response.body` a real `ReadableStream` fed incrementally off the wire, and SSE is precisely *a text
stream cut into frames on blank lines*. So this needed **no new Rust plumbing at all** — the same
route a polyfill takes, except our fetch is real. It is also the first proof that the streaming spine
carries a second consumer.

The frame parser is where the correctness lives:

- **A frame ends at a blank line, not at a chunk boundary.** The trailing partial frame stays
  buffered. Dispatching per chunk delivers half a message — the gate falsifies to exactly that
  (`[first\npar/1]`).
- **CRLF/CR are normalised first.** A server sending `\r\n` would otherwise never appear to
  terminate a frame at all.
- **Multiple `data:` lines join with `\n` as ONE message**, not several.
- **One leading space after the colon is stripped** (exactly one, per spec).
- **A comment line (`: keepalive`) dispatches nothing** — it is the standard idle heartbeat.
- **A named `event:` goes to its own listener and NOT to `onmessage`.**
- `id:` persists as `lastEventId` across subsequent frames.
- `{stream: true}` decoding, because a chunk boundary can split a multi-byte character.

Residue: **no automatic reconnection.** A real `EventSource` reconnects when the stream ends, honouring
the server's `retry:` interval and resending `Last-Event-ID`; we parse `retry:` but ignore it, and a
finished stream fires `error` and stays closed. That is the one substantial gap and it is what makes
SSE resilient in practice, so it is worth closing. No `withCredentials` enforcement beyond recording
the flag.

## XHR `readyState 3` — progress instead of nothing-then-done (tick 206)

The last item in finish-line lever 1's stated scope. The streaming delivery path from ticks 197-198
only knew about `fetch`: `__deliverHead` bailed out on an XHR id, a documented residue. So an XHR
still received its whole body in one delivery — `readyState` went 1 → 4, `onprogress` never fired,
and `responseText` was empty right up until it was complete. **A download progress bar showed nothing
and then 100%**: the transfer appeared to take zero time.

The three delivery entry points now branch on which kind of request the id belongs to:

- `__deliverHead` → `readyState 2` (HEADERS_RECEIVED), status and headers readable, body still empty.
- `__deliverChunk` → append to `responseText`, `readyState 3` (LOADING), fire `readystatechange` and
  `onprogress` with `loaded`.
- `__deliverEnd` → `readyState 4` (DONE), parse `responseType: "json"` at this point (not before —
  partial JSON does not parse), then `onload`/`onerror` and `onloadend`.

Decoding uses `{stream: true}` for the same reason everything else on this path does: a chunk
boundary can split a multi-byte character.

The buffered `__deliverXhr` remains for the non-streaming path (the headless loader and the
mock-fetcher event loop), so `readyState` still goes straight to DONE there — correct, because that
path genuinely has the whole body at once.

Gated by `g_xhr_progress`: the lifecycle is `2 → 3 → 3 → 4` rather than `1 → 4`; at `readyState 3` the
page reads a **partial** `responseText` and `onprogress` reports `loaded`; the body **grows** across
chunks; `onload` has not fired while the body is unfinished, and fires once with the complete body at
the end. Proven RED by never reporting LOADING — the state string collapses from `23` to `22`.

**Finish-line lever 1 is now complete in full**: ReadableStream + `response.body` (196), the
incremental spine (197), the wire (198), real SSE (205), and XHR `readyState 3` (206).

## SSE reconnects and RESUMES (tick 207)

Tick 205 shipped `EventSource` without reconnection and flagged it as the one substantial gap. This
closes it.

**Reconnection is the defining feature of SSE, not a nicety.** The contract a page is written against
is *"this stream stays alive"*: servers close idle connections, proxies time out, laptops sleep. One
blip otherwise ends the live updates permanently — the ticker freezes, the log tail stops — and the
page has no way to know it should care.

- **The stream ending triggers a reconnect**, on a **macrotask** (`setTimeout`), so a stream that
  fails instantly cannot spin the microtask queue without yielding. That is the same reasoning the
  old honest-failure stub used.
- **`Last-Event-ID` is what makes it a RESUME rather than a restart.** The reconnect sends the last
  `id:` it saw, so the server replays what was missed instead of the page silently losing every event
  during the gap. A reconnect without it looks like it works and quietly drops data.
- **The server sets the delay.** `retry:` is now parsed and honoured (default 3000ms). This is not
  politeness: it is how a server sheds load after an incident instead of being hammered by every
  reconnecting client at its own fixed interval.
- **A `204` or any 4xx means STOP** and is not retried. Reconnecting into a 404 forever is a
  self-inflicted DoS, and the spec says so.

Gated by `g_eventsource_reconnect`: the first request carries no `Last-Event-ID`; after a frame with
`id: 42` the stream is dropped and the client reconnects to the same URL **carrying
`Last-Event-ID: 42`**; the resumed stream appends to the page state that was already there; and a
`204` is not reconnected into. Proven RED by never scheduling the reconnect — no second request is
issued at all.

Residue: the reconnect delay is not exponentially backed off beyond what the server asks for; a
network-level failure and a clean stream end are treated identically (both retry).

## The OAuth redirect flow is six features agreeing, and it works (tick 226)

`g_oauth_redirect` drives a full authorization-code login against two real `TcpListener`s on distinct
ports — genuinely cross-origin, not simulated. It passed on the first run: the capability was carried
as `unknown` and was already built.

What the flow actually requires, and where each part lives — this is the list to check when a login
breaks, because they fail into one indistinguishable symptom (the callback screen hangs):

1. **cross-origin 302 followed** — `manuk_net::fetch_document_or_download`'s redirect loop (11 hops
   max, no origin check, cookies re-evaluated per hop).
2. **query carried through the redirect** — resolution is `current.join(location)`, so an absolute
   `Location` keeps its query. The authorization code *is* the query string.
3. **post-redirect `final_url` reaching the page** — `Loaded::Document { final_url }` must be what is
   handed to `Page::load`, not the pre-redirect URL.
4. **`location.search`** — populated from that `final_url` via the prelude's `__parseUrl` shim
   (`%URL%` substitution), so 3 and 4 are the same bug when they break.
5. **cross-origin `fetch` POST with a body and the page's `Content-Type`** — a token endpoint rejects
   a form POST sent as JSON, so the header must survive, not just the body.
6. **`Authorization: Bearer` onto the wire** — headers replayed verbatim by the pump.

### Assert the wire, not just the DOM

The gate asserts what the servers *received*: the code in the POST body, the content type, the bearer
token. A DOM-only assertion can be satisfied by a page that guessed. The sharpest case is the RED
probe that drops page headers: the login still "succeeds" and renders `signedin:ANONYMOUS` — a fully
rendered logged-in shell with nobody in it. That is the failure mode that looks most like success,
and only a wire assertion catches it.

### Test hygiene: the cookie jar is process-global

`cookie_jar()` is a private `OnceLock` loaded from `$MANUK_STATE`/`$XDG_STATE_HOME/manuk` on first
use and written back after any `Set-Cookie`. A net gate must set `MANUK_STATE` to a temp dir **before
its first net call**, or it reads and rewrites the developer's real cookie file. (The implicit sharing
is also what makes a session span the provider and the app for free — there is no jar to thread.)

## Content-Security-Policy — `script-src` enforcement (tick 283)

CSP is the mechanism by which a site tells the browser *"even if an injection lands in my HTML, do
not run it."* Until this tick we **received** the header and ignored it — which is indistinguishable,
from the page's side, from having no policy at all, right up until the day an XSS lands. Every real
site that ships a CSP (GitHub, Google, every bank) relies on the browser to be the enforcing party.

### One evaluator, in `manuk-net`

The matching rules live in `engine/net/src/csp.rs` as pure functions over `(policy, request)` —
`Csp::allows_script_url(&Url)` and `Csp::allows_inline_script(nonce)` — with 19 unit tests. This is
the same shape as `cors.rs`: `manuk-js` and `manuk-page` decide *at the call site*, but neither holds
a second copy of the rules. `manuk-js` in particular has no network dependency and does not grow one;
the host installs the inline check through a `CspInlineFn` hook, exactly as it installs the
`CSS.supports` and forced-reflow hooks.

Scope is **`script-src`** (with `default-src` fallback) — the directive that carries CSP's whole
security argument. `style-src`/`img-src`/`connect-src`/`frame-ancestors`/reporting are deliberately
**absent, not stubbed**: a directive that parses but never blocks reads to the page exactly like an
enforced one, which is the class of lie this project keeps catching. `Csp::restricts_scripts()` is
how a caller tells *"CSP allowed this"* from *"there was no CSP."* `Content-Security-Policy-Report-Only`
is skipped (it is defined to observe, not enforce).

### Four layers have to agree — the gate proves they do

Enforcement is real only if every one of these holds, and each was a place it silently did not:

1. **headers survive** — `manuk_net::Response.headers` is read into `Csp::from_headers` at
   `Loaded::Document`/`Prefetched` construction, instead of being dropped at the document boundary.
2. **the policy is in force before the first script runs** — seeded via `set_pending_csp` into a
   thread-local that `Page::from_dom` consumes, the same `PENDING_IDENTITY` idiom `window.opener`
   uses. Cleared unconditionally on every construction, so a policy never leaks onto the next
   navigation (which would break an innocent page — a worse failure than not enforcing).
3. **the request is checked before it is issued** — `fetch_external_scripts` consults
   `allows_script_url` *before* fetching, and `fetch_and_run_dynamic_scripts` (the path an injected
   `<script src>` actually takes) does the same. A blocked script that is fetched anyway still leaks
   the visit to the attacker's origin; CSP is a check on the request, not only on execution.
4. **inline execution is checked** — `collect_inline_scripts` (the one choke point for both the
   blocking and deferred passes) reads each element's `nonce` and asks the hook. `'unsafe-inline'` is
   correctly *ignored* when a nonce/hash source is present — without that, every nonce-based policy on
   the web silently downgrades to no policy, because sites ship `'unsafe-inline'` as a legacy fallback.

The one subtlety the gate caught on its first run: `fetch_external_scripts` inlines a fetched script's
text and drops its `src`, so at execution time an already-URL-authorized external script is textually
identical to an author-written inline one — and would be re-judged by the *inline* nonce rule it was
never subject to. The fix is `set_pending_csp_with_authorized`: the fetch records the node it
authorized by URL, and the inline check exempts it. One load, one decision, made where the URL is
still known.

### The gate: `G_CSP` (`engine/page/tests/g_csp.rs`)

Every script appends one letter to `#out`, so the result string names exactly which scripts ran.
Under `script-src 'self' 'nonce-goodnonce'` the page must render `GS` (the nonced inline + the
same-origin external) and the third-party server's request log must be **empty** — a request that
never appears is only observable from the server side. Proven RED three ways, none of which a
constant can satisfy: dropping the URL check → `GSX`; dropping the inline check → `NGWS`; constant
deny → `""` (the no-policy control page then goes blank). A `<meta http-equiv>` policy is enforced
identically, and a no-policy control page must run everything — that control is what makes
"block everything" fail the gate.

## `navigator.sendBeacon` — the fire-and-forget POST on the way out (tick 285)

Every analytics, RUM, and error-reporting library ends a session with
`navigator.sendBeacon(url, payload)` from a `pagehide`/`visibilitychange` handler. That is the one
moment a normal `fetch` cannot be relied on — the page is unloading and nothing is left alive to hold
the request open — which is exactly what `sendBeacon` exists for: the user agent takes ownership of the
POST and delivers it after the document is gone. It was absent, so an unguarded call threw on
`undefined` and took the rest of the unload handler with it (where SPAs flush their final state).

### It routes onto the same queue `fetch` uses, but fire-and-forget

`sendBeacon` builds a `POST` and pushes it onto `__pendingFetches` — the same channel the host drains
with `take_fetches` and delivers over the network — but with **no `__fetchCb` entry**. A beacon has no
response the page can read; registering a callback would be a promise nothing ever awaits. The host
sends it; the eventual `__deliverFetch` finds no callback and is a no-op. The content-type follows the
payload's kind: a string is `text/plain;charset=UTF-8`, a typed `Blob` carries *its* type (a typeless
Blob sends none), a `FormData` becomes `multipart/form-data` with a browser-minted boundary, a
`URLSearchParams` is `application/x-www-form-urlencoded`.

### Why it must return the honest boolean, and send for real

Two failure shapes, both caught by `G_SEND_BEACON`. **The vacuous stub:** `sendBeacon` returns a
boolean, so `return true` passes every "is it a function / did it return true" check while sending
nothing — indistinguishable from a working beacon until the telemetry never arrives. The gate drains
the queue and asserts a genuine POST with the right body and content-type, not the return value alone.
**The silent drop:** the in-flight beacon payload is capped (65536 bytes here); an oversized beacon is
**refused with `false` and not queued**, because a page that checks the return value falls back to a
synchronous request, and swallowing the payload while returning `true` loses the data while telling the
page it was sent.

**Not implemented, and absent rather than wrong:** `ArrayBuffer`/typed-array payloads (stringified
rather than sent as raw bytes), and the true cross-beacon in-flight accounting (the cap is per-call,
not a running total).

## `navigator.userAgentData` — the Client Hints surface, honest and self-consistent (tick 286)

Modern sites stopped parsing the UA string and read `navigator.userAgentData` instead — the low-entropy
`{brands, mobile, platform}` synchronously, and everything else through
`getHighEntropyValues(['architecture', 'uaFullVersion', ...])`, which returns a `Promise`. When the
object is `undefined`, that call throws on `undefined` and takes the surrounding feature-detection with
it, and a headless detector reads the absence as the single loudest "not a real browser" tell there is.
So the surface is installed on the always-present `navigator` object (guarded + `try/catch`, exactly
like `clipboard`/`sendBeacon`), reporting the **same honest facts the UA string carries** — Axis F:
what we are, never a competitor's brand.

The low-entropy `brands` list is `[{brand:"Manuk", version:<major>}, {brand:"Not.A/Brand", version:"24"}]`.
The GREASE `Not.A/Brand` entry is not mimicry — it is the UA-CH guidance's own recommendation so sites do
not brittle-match an exact brand list. `platform` is the OS family (`Linux`/`macOS`/`Windows`), `mobile`
is `false`, and all of it is substituted from the same Rust facts as `honest_user_agent()`
(`%UAVER%`/`%UAFULLVER%`/`%UACHPLATFORM%`/`%UAARCH%`), so the CH surface and the UA string can never
drift apart.

### The two teeth `G_USERAGENTDATA` uses, that a stub cannot grow

`getHighEntropyValues(hints)` returns **only the hints that were asked for**, folded onto the always-present
low-entropy set — *not* a dump of every field. A shim that returns everything unconditionally fails the
`unasked-absent` claim (a hint that was not requested must be absent). And the `uaFullVersion` it reports
must actually appear inside `navigator.userAgent`, so a stub that hard-codes a Chrome version string fails
the `consistent` claim. Both were demonstrated to go red before the tick landed.

**Absent rather than wrong:** `platformVersion`/`model` are empty strings (we do not model an OS version
or device model), and the high-entropy values are static (no per-request entropy budget or user-permission
gating — every hint resolves).

### `navigator.deviceMemory` + a canonical `navigator.platform` — the last two identity gaps (tick 458)

Two small legacy facts that sat next to the modern CH surface and pushed real logged-in apps (LinkedIn,
Cloudflare-gated consoles) onto their degraded / "unknown client" path:

- **`navigator.deviceMemory` was absent.** Adaptive-loading bundles branch on `if (navigator.deviceMemory
  < 4)` to pick image quality and eager-vs-lazy hydration; on `undefined` that comparison is silently
  `false` — the *wrong* branch — and `navigator.deviceMemory.toFixed()` throws. A detector also
  cross-checks it against the UA-CH surface, so its absence *while `userAgentData` is present* is itself
  an inconsistency tell. The Device Memory spec deliberately **quantises** the value to a small
  privacy-preserving set `{0.25,0.5,1,2,4,8}` capped at 8; we report `8`, which every real desktop Chrome
  reports and which is self-consistent with a desktop `hardwareConcurrency`.
- **`navigator.platform` was the raw lowercase `"linux x86_64"`.** Real browsers do not report `os arch`
  here — they report a canonical capitalised token that UA-sniffers *exact-match*: Linux says
  `"Linux x86_64"`, every Mac (Intel or ARM) says `"MacIntel"`, every Windows (even 64-bit) says
  `"Win32"`. A page testing `navigator.platform === 'Linux x86_64'` or `/^Linux/` saw a miss on the
  lowercase `l`. This is the same Axis-F posture as everything else here — report what we *are* (Linux
  x86_64), just in the casing the platform and every real browser use.

`G_DEVICE_IDENTITY` has three teeth, each RED-proven by reverting the fix: `dm-quantised` (the value is
one of the spec's allowed numbers, not arbitrary), `plat-canonical` (the platform token's first character
is uppercase — exactly the lowercase-`l` bug), and `plat-consistent` (the legacy platform string begins
with the UA-CH platform family, so the two identity surfaces cannot disagree about which OS we are).

## `URL.canParse` / `URL.parse` — validate a URL without try/catch (tick 289)

The `URL` constructor throws on an invalid input, so the old way to *test* a URL was
`try { new URL(x); ok = true } catch { ok = false }`. The two static methods replace that dance:
`URL.canParse(url [, base])` returns a boolean, and `URL.parse(url [, base])` returns a `URL` object
or `null` — never a throw. Form validation, router libraries and input sanitizers call them directly,
and their absence is a hard `TypeError: URL.canParse is not a function` that takes the surrounding
validation with it.

The `URL` constructor is already native here, so this is purely the two missing static helpers, each a
**pure function of its arguments** — no state, so nothing to go stale. Both delegate to the constructor
(`canParse` catches the throw and returns the boolean; `parse` catches it and returns `null`), which
keeps them in exact agreement with what `new URL` would do — including that a relative URL with no base
is *not* parseable, but is once a base is supplied.

### The teeth `G_URL_STATIC` uses

`canParse` must AGREE with the constructor: `true` for a valid absolute URL, `false` (not a throw) for
garbage, `false` for a bare relative path, `true` for that path with a base. `parse` must return a real
`URL` (with the right resolved `href`) on success and `null` on failure. A stub that returns `true`/an
object unconditionally fails the negative cases; removing the shim was demonstrated to make the first
call throw `URL.canParse is not a function` before the tick landed. [[js-engine]]

## `AbortSignal.any` — compound cancellation, and the timeout that actually fires (tick 290)

The canonical shape is one request that must cancel on EITHER a user action OR a timeout:

```js
fetch(url, { signal: AbortSignal.any([userController.signal, AbortSignal.timeout(5000)]) })
```

`AbortSignal.timeout` was already present but `any` was missing, so that pattern threw
`AbortSignal.any is not a function` and a request could not be given a compound cancel. `any(signals)`
now returns a **real** `AbortSignal` (built on the native `AbortController`, so its `abort` event fires
and `aborted`/`reason` are live) that aborts as soon as ANY input does, forwarding that input's reason —
and immediately if one input is already aborted.

Wiring `any` surfaced a latent bug in `AbortSignal.timeout`: it flipped `aborted = true` on a timer but
**never dispatched the `abort` event**, so a `fetch()` given a timeout signal was never actually
cancelled (fetch listens for the event) and `any([timeout])` could not see it expire. `timeout` now
goes through a controller, so it fires the event with a `TimeoutError` DOMException reason — which is
also how a caller tells a timeout apart from a user abort.

### The teeth `G_ABORTSIGNAL_ANY` uses

`none` (not aborted until an input is), `propagates` (an input aborting aborts the combined signal AND
fires its event), `reason` (carries the source reason), `already` (an already-aborted input aborts the
result immediately), and `timeout-prop` (a `AbortSignal.timeout(0)` source propagates through `any` with
a `TimeoutError` — the claim that proves the timeout fix, not just the combinator). Gating out the shim
was demonstrated to make the first call throw before the tick landed. [[js-engine]]

## `navigator.locks` — the Web Locks API, real serialisation (tick 292)

A page coordinates EXCLUSIVE access to a named resource:

```js
navigator.locks.request('auth-token-refresh', async () => { await refreshToken(); })
```

The callback runs only while it holds the lock; a second `request` for the same name WAITS until the
first callback settles. This is how AWS/GCP/Firebase auth SDKs stop two concurrent requests from both
refreshing a token (and blowing away each other's result). It was absent, so `navigator.locks.request`
threw on `undefined`.

The implementation is REAL mutual exclusion — a per-name queue. Acquiring a held lock pushes the
granted-callback onto that name's queue; when the holder's callback promise settles, the lock is handed
to the next waiter. `request` resolves with the callback's return value. `{ ifAvailable: true }` on a
held lock does NOT wait — it invokes the callback with a `null` grant, the documented "try, don't
block" path. `query()` reports the held and pending lock names.

The point is serialisation: an inert stub that runs both callbacks at once would defeat the entire
reason the API exists. **Honest limit:** single-page only. Cross-TAB coordination (the same lock name
held across two tabs of the same origin) needs a shared broker and is the follow-on; shared (read) mode
is treated as exclusive. [[js-engine]]

### The teeth `G_WEB_LOCKS` uses

`serialised` (order is exactly `a-start, a-end, b-start` — the second holder never starts until the
first ends), `value` (request resolves with the callback's return), `if-available` (a held lock +
`ifAvailable` yields a `null` grant, no wait). Deleting the block was demonstrated to make the first
call throw before the tick landed.

## `URLPattern` — matching URLs by shape (tick 297)

SPA routers and Service Worker routing dispatch a request by its shape:

```js
const p = new URLPattern({ pathname: '/users/:id' });
if (p.test(url)) route(p.exec(url).pathname.groups.id);
```

It was absent, so `new URLPattern(...)` threw. This is a real matcher for the PATHNAME component — the
one routers key on — compiling `:name` to a named capture group and `*` to a greedy wildcard, exposing
`.test(input)` (boolean) and `.exec(input)` (a match result with `pathname.groups`, or `null` on a
miss). The input may be a full URL string (its pathname is extracted), a bare pathname, or an object
with a `pathname`. The string-shorthand constructor (`new URLPattern('/x/:y')`) is a pathname pattern.

**Honest limit:** pathname only. The other URL components (protocol / hostname / search / hash) are not
individually matched — multi-component `URLPattern` init is the follow-on. The pathname is what routing
overwhelmingly keys on. [[js-engine]]

### The teeth `G_URLPATTERN` uses

`match` (`/users/:id` matches `/users/42`), `no-match` (not `/users/42/extra` — the `$` anchor holds),
`group` (`exec` extracts `groups.id === '42'`), `null-on-miss`, `wildcard` (`*` captures the rest),
`shorthand`. A stub that always matches or never captures fails. Deleting the block was demonstrated to
make the first call throw.

## `WritableStream` + `TransformStream` — the streams that were inert names (tick 298)

`ReadableStream` was real, but its two companions were INERT NAMES: `typeof WritableStream === 'function'`
yet `new WritableStream(...).getWriter` was `undefined`, and `new TransformStream(...).readable` was
`undefined` — the "typeof lies" trap. A streaming pipeline (`body.pipeThrough(t).pipeTo(sink)`) needs
both to actually MOVE and reshape data.

`WritableStream` now implements the underlying-sink protocol: `getWriter()` returns a writer whose
`write(chunk)` delivers the chunk to `sink.write`, `close()`→`sink.close`, `abort()`→`sink.abort`.
`TransformStream` is built on the real `ReadableStream` + `WritableStream`: a chunk written to
`.writable` is passed to `transform(chunk, controller)`, which `controller.enqueue()`s onto `.readable`
(a transformer with no `transform` is the identity stream). `ReadableStream` gained `pipeTo(writable)`
(drain into a sink, chunk by chunk) and `pipeThrough(transform)` (feed `.writable`, return `.readable`),
so `src.pipeThrough(t).pipeTo(sink)` composes.

**Honest limit:** backpressure is simplified — `writer.ready`/`desiredSize` are always ready, so a slow
sink is not signalled upstream. The DELIVERY and reshaping of chunks, which is the point, is real; a
built-in `TextDecoderStream` on top is the natural follow-on.

### The teeth `G_WRITABLE_TRANSFORM_STREAMS` uses

`writable` (chunks reach the sink in order), `transform` (`pipeThrough` doubles each chunk onto the
readable), `pipe` (the full `pipeThrough().pipeTo()` delivers both). Gating out the `WritableStream`
block drops back to the inert stub and `getWriter is not a function` — demonstrated before landing.
[[js-engine]]

## `TextDecoderStream` / `TextEncoderStream` — streaming text codecs (tick 299)

The codecs that ride a fetch pipeline: `for await (const s of
res.body.pipeThrough(new TextDecoderStream())) …` turns a stream of byte chunks into a stream of decoded
strings without buffering the whole body — and correctly across a multi-byte character split over a
chunk boundary (the `{stream:true}` contract). They were absent. Now real wrappers over the real
`TransformStream` (tick 298) and the existing `TextDecoder`/`TextEncoder`: `TextDecoderStream` decodes
each `Uint8Array` chunk with `{stream:true}` (holding a partial trailing sequence back) and flushes the
remainder on close; `TextEncoderStream` encodes each string chunk to UTF-8 bytes. Both expose the
`readable`/`writable` pair and `encoding`.

### The teeth `G_TEXT_CODEC_STREAMS` uses

`decode-split` — a UTF-8 `é` (`0xC3 0xA9`) split across two chunks decodes to one `café`, not two
mojibake halves (the streaming boundary is honoured, not decoded chunk-independently) — and `encode` —
a string chunk becomes the right UTF-8 bytes. Deleting the block was demonstrated to make the pipe throw
`TextDecoderStream is not defined`. [[js-engine]]

## `Blob.stream()` — a real byte stream, not null (tick 300)

`blob.stream()` used to return `null` — inert. It now returns a real `ReadableStream` whose single chunk
is a `Uint8Array` of the blob's bytes, so `blob.stream().getReader()` reads the contents incrementally
and `blob.stream().pipeThrough(new TextDecoderStream())` reads a File/Blob as decoded text. This composes
with the stream pipeline made real in ticks 298/299 — the whole point of the `stream()` method.

### The teeth `G_BLOB_STREAM` uses

`is-stream` (returns a real ReadableStream with `getReader`, not `null`), `bytes` (`'hello'` yields the
bytes `104,101,108,108,111`), `pipe-decode` (`blob.stream().pipeThrough(new TextDecoderStream())`
decodes back to the text). Restoring the `null` return was demonstrated to make the read throw. [[js-engine]]

## `Response.json()` — the one-call JSON response (tick 301)

`return Response.json({ ok: true })` in a Service Worker `fetch` handler or an app route — the static
that builds a JSON `Response` in one call. It was missing (`Response.json is not a function`) even though
`Response` itself and the instance `res.json()` were real. It JSON-serialises `data`, defaults the
`Content-Type` to `application/json` (unless the caller sets one), honours `init.status`/`statusText`,
and is the read-symmetric of `res.json()` — a value built with it round-trips through it.

### The teeth `G_RESPONSE_JSON` uses

`status` (defaults to 200), `content-type` (application/json by default), `custom-status` (honours
`init.status` = 201), `round-trip` (`res.json()` parses the serialised data back). Deleting the static
was demonstrated to make the call throw. [[js-engine]]

## `URLSearchParams` — `sort()` and value-aware `has`/`delete` (tick 304)

Three spec holes in the query-param helper: `sort()` was absent, and `has(name, value)` /
`delete(name, value)` ignored their value argument (so `has('tab','x')` returned true even for
`?tab=y`, and `delete('k','2')` removed every `k`). Routers and query-normalisers rely on exactly these.

`sort()` stably sorts the pairs by key (name), compared by code units — equal keys keep their relative
order (decorate-with-index sort). `has(name, value)` returns true only when a pair matches BOTH; the
1-arg form is unchanged. `delete(name, value)` removes only pairs matching both, leaving other values of
the same name in place.

### The teeth `G_URLSEARCHPARAMS_COMPLETE` uses

`sorted` (`c=3&a=1&b=2&a=0` → `a=1&a=0&b=2&c=3` — sorted, and stable across the two `a`s),
`has-value-yes`/`has-value-no` (the value check discriminates), `delete-value` (`k=1&k=2&k=3` minus
`('k','2')` → `k=1&k=3`). Removing `sort` made the call throw. [[js-engine]]

## `FormData.keys()` / `values()` — the field iterators (tick 305)

`for (const name of formData.keys())` / `for (const v of formData.values())` — how a page walks a form's
fields. `entries()` and `forEach()` were present, but `keys()`/`values()` were absent — an asymmetry
that broke exactly those loops (`formData.keys is not a function`). Added both, mirroring `entries()`:
insertion order, duplicates preserved. [[js-engine]]

### The teeth `G_FORMDATA_ITERATORS` uses

`keys` (`a,b,a` for appends `a=1,b=2,a=3` — the duplicate `a` is kept), `values` (`1,2,3`). Removing
`keys` made the `for...of` loop throw.

## `crypto.subtle` HMAC — sign/verify webhook signatures & HS256 JWTs (tick 306)

`crypto.subtle.digest` was already real (RustCrypto); the HMAC path — `importKey` / `sign` / `verify` —
was absent, so a webhook-signature check (`sign` the payload, compare to the `X-Signature` header) or an
HS256 JWT verifier threw `crypto.subtle.sign is not a function`.

HMAC is a standard COMPOSITION of the existing correct hash (RFC 2104: `H((k⊕opad) || H((k⊕ipad) ||
msg))`, key hashed/zero-padded to the block size) — not a hand-rolled primitive. `importKey('raw',
keyBytes, {name:'HMAC', hash:'SHA-256'}, ...)` returns a `CryptoKey` holding the secret; `sign('HMAC',
key, data)` returns the MAC as an `ArrayBuffer`; `verify('HMAC', key, signature, data)` recomputes it and
compares in **constant time** (a timing-variable compare is a classic signature-check flaw). SHA-1/256/
384/512 hashes are supported (block size 64 or 128).

**Honest limit:** HMAC only — asymmetric signing (RSA/ECDSA), encrypt/decrypt, and deriveKey stay absent
(so a page's `if (crypto.subtle.encrypt)` guard still takes its fallback).

### The teeth `G_CRYPTO_HMAC` uses

`sign-vector` — the output matches RFC 4231 Test Case 2 EXACTLY (`5bdcc146…` for key `Jefe`, message
`what do ya want for nothing?`), a known-answer that a wrong construction cannot fake; `verify-good`
(accepts the real signature); `verify-bad` (rejects a tampered one). [[js-engine]]

## `crypto.subtle.deriveBits` — HKDF key derivation (tick 307)

HKDF (RFC 5869) expands one secret into keying material — the derivation modern protocols and token
schemes use. It was absent (`deriveBits is not a function`). Like HMAC (tick 306), it is a pure
composition of the existing hash: **Extract** (`PRK = HMAC(salt, IKM)`, salt defaulting to a zero block)
then **Expand** (`T(i) = HMAC(PRK, T(i-1) || info || i)`, concatenated and truncated to the requested
length). `importKey('raw', ikm, {name:'HKDF'}, …)` carries the input keying material; `deriveBits({name:
'HKDF', hash, salt, info}, key, lengthBits)` returns the derived bytes.

**Honest limit:** HKDF `deriveBits` only; PBKDF2 and `deriveKey` (which would wrap the bits into a
`CryptoKey`) are the follow-ons.

### The teeth `G_CRYPTO_HKDF` uses

`okm-vector` — the output matches RFC 5869 Test Case 1 EXACTLY (`3cb25f25…`, 42 bytes from the
0x0b-repeated IKM with the given salt/info), a known-answer a wrong Extract/Expand cannot fake; `length`
(42 bytes derived). [[js-engine]]

## HTTP conditional revalidation (tick 345)

The HTTP cache (`engine/net/src/lib.rs`, `http_cache`) was **fresh-only**: once `max-age` elapsed the
entry was dropped and the resource re-downloaded whole. Tick 345 adds the missing half — conditional
revalidation — alongside the fresh-cache path and the already-built gzip/br/deflate decode.

A stored `Entry` now carries the response's `etag`/`last_modified` validators. `put` keeps an entry in
two cases: it is **fresh** (positive `max-age`, served by `get`), or it is immediately stale
(`no-cache`/`max-age=0`) **but carries a validator** — kept so it can be revalidated rather than
re-fetched. `no-store`/`private` are never stored; a stale entry with no validator is still dropped.
`get` stays fresh-only. `revalidation_headers(url)` yields `If-None-Match`/`If-Modified-Since` for a
stale-but-validatable entry, and `fetch_inner` rides them on the first hop of the GET; a `304 Not
Modified` routes through `note_revalidated`, which refreshes freshness from the 304's own `Cache-Control`
and returns the stored body with no re-download. Gated by two `manuk-net` crate tests in the verify wall.
[[js-engine]]

## HTTP `Expires` header freshness (tick 347)

The cache derived freshness only from `Cache-Control` `max-age`/`s-maxage`. Tick 347 adds the older
`Expires` absolute-date header, which many CDNs and static-asset origins send *instead of* a max-age —
so those responses are now recognised as fresh rather than treated as immediately stale. `expires_secs`
reuses `cookies::parse_http_date` (now `pub(crate)` — one date parser, not two) and converts the absolute
deadline to a lifetime-from-now at store time, slotting into the existing `stored + fresh_for` model.
Precedence (RFC 7234 §5.3): `no-cache` → `max-age`/`s-maxage` → `Expires`. A past/unparseable Expires is
a zero lifetime — stale, and revalidatable iff a validator was present (composes with the tick-345 path).
[[js-engine]]

## HTTP `Age` header — CDN-aged freshness accounting (tick 348)

Completes the cache-correctness arc (revalidation t345, Expires t347). The `Age` header reports how long
a response has already sat in an upstream shared cache before reaching us, so its remaining freshness is
`lifetime - Age`, not the whole lifetime (RFC 7234 §4.2.3). `age_secs` parses the integer header and
`put` does `fresh_secs = lifetime.saturating_sub(age)`. An `Age` >= the lifetime is stale on arrival —
and, composing with t345, still revalidatable iff a validator was present. [[js-engine]]

## Heuristic freshness and the confined cache dir (W4.E3.b)

A `200` with **no** `max-age`/`s-maxage`, **no** `Expires` and **no** `no-cache` but a parseable
`Last-Modified` now gets a heuristic lifetime: 10% of (`Date` − `Last-Modified`), `Date` defaulting to now
(RFC 9111 §4.2.2). `heuristic_secs` in `engine/net/src/lib.rs` feeds `put`, after `Age` is subtracted like
any other lifetime. An explicit `max-age=0` or any `Expires` header (a past or unparseable one included)
beats the heuristic, so it never overrides an origin's own answer. Without this, static assets with a
validator but no lifetime were stored stale and revalidated on every visit. On books.toscrape.com the warm
run now serves 33 subresources from the disk cache and counts 0 wire bytes (the cold run counts 792684).
The top-level document has an `ETag` and no lifetime, so it still revalidates with a `304`; the `304` is not
counted by `WIRE_BYTES`.

`manuk-mcp --http-cache-dir <dir>` sets `MANUK_HTTP_CACHE_DIR` before the zygote fork. The confined process
could not write there at all: the Landlock write grant covered only the agent cache dir (`~/.cache/manuk`),
so every `rename` failed with `EACCES` and the disk cache stayed empty (strace showed the `EACCES` from the
`openat` on `<hash>.tmp<pid>`). `mcp/src/main.rs` now grants `MANUK_HTTP_CACHE_DIR` as a write dir, the same
way it grants `MANUK_ACTLOG_DIR`. Lesson: a disk cache that writes into a confined process needs its dir in
the write grant, or the cache is silently inert and only the wire counter shows it.

## `url.searchParams` is live; its constructor takes any iterable of pairs (tick 426)

`new URL(...)` (dom_bindings.rs) parses the href once and copies the components (`href`, `search`,
`hostname`, …) onto the object, then builds `searchParams` from `search`. Tick 426 closed two gaps on the
"build a URL with query params" path:

- **Live `searchParams`.** Each mutating `URLSearchParams` method (`set`/`append`/`delete`/`sort`) now
  calls `this.__notify()`, and the URL constructor sets `searchParams.__onchange` to rewrite `self.search`
  and `self.href`. The rewrite REPLACES the query component of the current href *string* — find the
  `#hash` (preserve it), strip any existing `?…`, splice the new query in — so it is robust to userinfo
  and port without a re-parse, and it drops the `?` entirely when the query empties. A standalone
  `URLSearchParams` (not from a URL) has no `__onchange`, so `__notify` is inert — no behaviour change.
- **Iterable constructor init.** The object branch now iterates ANY `init[Symbol.iterator]()` as
  `[name, value]` pairs — a FormData (iterable of pairs, so `new URLSearchParams(new FormData(form))` is
  the standard form→query idiom), a Map, another URLSearchParams — and only falls to the
  `record<string,string>` (`for..in`, `hasOwnProperty`-guarded) path for a plain object.

**Honest limit:** the reverse link is not wired — assigning `url.search = '…'` or `url.href = '…'` does
NOT rebuild `searchParams` (the components are plain copied values, not accessors); only the
`searchParams → url` direction is live.

## The passkey feature-detect surface exists and DEGRADES gracefully (tick 485)

`navigator.credentials` and `window.PublicKeyCredential` did not exist. A growing wall of login pages —
banks, GitHub, Microsoft, Apple, any passkey-first site — runs, inside a sign-in click handler,
`navigator.credentials.get({publicKey}).then(useAssertion).catch(showPasswordForm)`. When
`navigator.credentials` is `undefined`, the `.get(...)` is a **synchronous `TypeError`**, thrown before any
promise exists — so the `.catch()` the page attached (to the promise it expected back) never runs, the whole
ceremony dies with an uncaught error, and the page never reaches `showPasswordForm`. The user is stranded on
a login screen that does nothing. That is a hard wall, not a degraded experience — exactly the silent-failure
shape of every absent-API story in this project.

**Mechanism (prelude, `event_loop.rs`, next to `navigator.serviceWorker`).** We have NO authenticator — no
platform TPM binding, no roaming key — and the honest way to report that is not by being absent. So:
`window.PublicKeyCredential` is a constructor (whose `new` throws "Illegal constructor", like a browser) with
static `isUserVerifyingPlatformAuthenticatorAvailable()` and `isConditionalMediationAvailable()` both
resolving `false` (a site that asks first never offers the passkey button). `navigator.credentials.get`/
`create` with a `publicKey` member return a promise that **rejects with a `NotAllowedError` DOMException** —
the exact "no credential / user cancelled" signal a real browser yields, which routes the page onto its
password/TOTP fallback. A password/federated request (no `publicKey`) resolves to `null` (a missing stored
credential is not an error); `store`/`preventSilentAccess` resolve quietly. Augmented via
`navigator.credentials = …` in a try/catch for a frozen navigator, matching the serviceWorker path.

**The seam is the honest rejection.** This is DETECTION + graceful degradation, NOT WebAuthn: minting a real
assertion needs an authenticator (the vault/passkey subsystem still ahead, per PHASE0-BOUNDED-REMAINDER item
6). A future authenticator would replace exactly the two `Promise.reject(noAuth())` lines — a decoder-style
seam, not a hardcoded no.

GATE: G_WEBAUTHN_SURFACE (page) — `typeof PublicKeyCredential === 'function'`, `navigator.credentials`
present, `isUVPAA()`/`isConditionalMediationAvailable()` resolve `false`, `get`/`create({publicKey})` REJECT
(return a rejected promise, not a synchronous throw) with `NotAllowedError`, a no-publicKey request resolves
`null`, `store`/`preventSilentAccess` resolve. RED-proven by disabling the surface block →
`pkc:false creds:false THREW:TypeError` (the original synchronous hard-wall reproduced exactly).

## `@import` chains are fetched — an unfetched import DELETES a stylesheet (tick 564)

`@import url(https://fonts.googleapis.com/css?family=Lora:400,700)` inside an external sheet is how a large
share of the web delivers its fonts, and how CSS architectures hide a design system behind one `<link>`. We
parsed the at-rule (Stylo is given `AllowImportRules::Yes`) and **never fetched the bytes**, so every rule
and every `@font-face` in an imported sheet was absent — silently, and with the symptom appearing far from
the cause.

`Stylesheet::imports()` extracts the URLs in all four authored forms (`url(...)`, `url("...")`, `'...'`,
`"..."`), ignoring a trailing media list but **not** letting it suppress the fetch: the enclosing `@media`
decides *application*, the network decides *delivery*. The page pipeline then resolves each against **the
importing sheet's own URL** (that is what `@import` is relative to — not the document), dedupes through the
same `external_css` map the `<link>` sheets use so a re-entry cannot re-fetch a chain, walks to a bounded
**depth 3**, and pushes the results into `sources` so they reach the **cascade** and not only the
`@font-face` scan.

Depth is bounded because imports legitimately chain (tokens → components → page) while an unbounded walk is
a **cycle waiting to hang a tab**, and Bar 0 outranks the last sheet in a chain.

**Measured on the site that motivated it**, `martinfowler.com`: `{serif/13}` → `{lora/13}`, i.e. the webfont
now resolves. **And it revealed that the font was never the width story** — the paragraphs are `293px` wide in
Chromium and `619px` in ours *before and after*, and the instances show Chromium placing sections side by side
at `x=20` and `x=345` where we stack both at `x=20`. That is a **two-column layout we do not apply**, and the
fonts had been masking it. One capability landed, one red herring retired, one real lead exposed.
[[css-cascade]]

## Subresource Integrity — the check belongs at the fetch choke point, on the RAW bytes (tick 599)

`integrity="sha384-…"` is the page telling us, in advance, exactly which bytes it expects — the one
control a page has against a compromised or swapped CDN, and the reason a site can host its framework
somewhere it does not control. Surface audit #33 found it **absent**, and carried in the map as
`unknown`, which for a security control is the worst available status: nobody can rely on it and
nobody is alarmed.

**The failure was silent, which is what made it this repo's recurring shape rather than a missing
feature.** A substituted script ran, nothing threw, nothing was logged, and the page that did
everything right could not tell.

It is enforced in `fetch_external_scripts` — the single place classic `<script src>` bytes land
before being inlined into the element and executed. Three decisions there are load-bearing:

**Hash the raw body, never `decoded_text()`.** A transcode to UTF-8 changes the bytes, so every hash
on a BOM-prefixed or non-UTF-8 script would fail *for the wrong reason*. A security control that
fires on innocent content teaches everyone to remove it, which is worse than not having it.

**Read `integrity` before the fetch, with the node.** After the fetch the element has been rewritten
(`src` dropped, source inlined) and the attribute would have to be re-found on a node that no longer
looks external.

**Implement SRI §3.3.4's strength selection, don't approximate it.** When several algorithms are
listed, the **strongest present** decides. The tempting shortcut — "valid if any listed hash matches"
— would let a page's own stale `sha256` fallback authorise content its `sha512` rejects. That is an
attack on the mechanism, not a rounding error.

And the mirror-image trap, §3.3.3: an attribute with **no recognised metadata** (`integrity=""`, or
only `md5-…`) is **no requirement at all** and must not block. Failing closed there feels like the
cautious choice and is the wrong one — it bricks pages while protecting nobody. The gate asserts both
directions, because an implementation that blocks everything passes any "did it block the bad one?"
test while making the browser useless.

⚠ Residue: `<link rel=stylesheet integrity>` and module scripts are not covered — classic
`<script src>` is the dominant SRI carrier and the only one routed through this choke point today.
`X-Frame-Options` / CSP `frame-ancestors` remain **missing** (measured, not unknown); their
enforcement point is the iframe document load, and the two share it.

## Anti-framing — two mechanisms, one enforcement point, and `frame-ancestors` WINS (tick 600)

`X-Frame-Options` and CSP `frame-ancestors` are the only clickjacking defence a page has: they are
how a bank says its transfer form may not be loaded invisibly on top of someone's game. Both were
absent (t599 measured it; the map had carried the row as `unknown` while `csp.rs`'s own header
already documented `frame-ancestors` as unimplemented — the source knew and the map did not).

Ignoring them is **silent**, and that is what makes it this engine's recurring shape: the frame
renders, the user interacts with it believing it is the outer site, and nothing anywhere reports that
a stated policy was overruled. It matters more here than in an ordinary browser, because an agentic
browser composes pages it did not author and then *acts inside them*.

Both are enforced at one point — the async subframe pass, which is where the response headers are
still in hand. `fetch_html` was split rather than widened (`fetch_html_with_headers`) so its dozen
other callers stay unchanged: a framing decision is the only one that cares.

### The thing an implementation written from intuition gets wrong

**`frame-ancestors` overrides `X-Frame-Options` entirely** (CSP3 §7.4.1) — *including* overriding a
`DENY`. Checking both and taking the stricter answer is the natural thing to write and it is wrong: a
site migrating from the legacy header to the modern directive deliberately leaves a stale
`X-Frame-Options: DENY` behind, and honouring it breaks the framing the site has just decided to
allow. That is the normal migration path, so the "safe" reading breaks working sites at scale.

### Two failure directions, and they point opposite ways

- An **unrecognised `X-Frame-Options` value** is *ignored*, not treated as `DENY`. The header has one
  meaningful value the spec still defines; a typo must not silently un-frame a working embed.
- An **unrecognised `frame-ancestors` source** does *not* match. There the page said "only these may
  frame me", so an unparseable source must not become a wildcard.

Same "we don't understand this token" input, opposite correct answers — because the two headers make
opposite default claims. Getting this from a single "fail open" or "fail closed" instinct is how one
of them ends up wrong.

A refused frame renders **nothing** and the element stays empty. Rendering the body anyway "so the
user sees something" is precisely the outcome the header exists to prevent.

⚠ Residue: no error page inside the refused frame (Chrome draws one), `ALLOW-FROM` unsupported (it
was removed from every engine because it could not express the origin the navigation came from), and
no violation reporting.

## An HTTP error status is a DOCUMENT, and its body is what the site chose to say

A `404`, a `403` bot-wall interstitial, a `429` rate-limit notice and a `500` stack trace all arrive
with a real HTML body. **Every browser renders it.** This engine used to `bail!` on `status >= 400`,
which converts *"the server answered"* into *"the network broke"* — the user gets a blank tab where
Chrome shows the page, and the engine cannot tell a dead origin from a site that simply said no.

**The rule, and it is one line:** a response with a status is a response. Only a *transport* failure
— refused connection, DNS failure, TLS failure, timeout — is a network error. The status rides on
`Response::status` for the callers that care (the UI, `iframe` load semantics), and is logged so an
error page is never silently indistinguishable from a normal one.

**Two places enforced it wrongly, and they are the two top-level navigation paths:**

| path | used by | was |
|---|---|---|
| `manuk_net::fetch_document_or_download` | the shell's navigation | `bail!("server returned HTTP …")` |
| `manuk_page::fetch_html_with_headers` | iframes, the agent, the fidelity instrument | same |

The iframe one is the nastier of the two, because its failure is *silent*: `fetch_and_load_iframes`
does `fetch_html_with_headers(&url).await.ok()?`, so a framed OAuth consent screen or 3DS challenge
that answered `403` rendered as **nothing at all** inside an otherwise-working page, with no error
anywhere.

**Why it mattered more than it sounds.** Measured on the certification pilot's own corpus (t606, the
20 HEAD sites of `corpus-v2.tsv`): **five of twenty answer `403`** with a ~5.5KB challenge page.
Those five were the bulk of the pilot's `fetch failed, skipping` column — a quarter of the head of
the representative web was unscoreable by the Phase-0 exit measurement for a reason that had nothing
to do with rendering.

**The part worth remembering.** `page::prefetch_document_post` — the *POST* navigation, eight hundred
lines away — already carried the correct rule, in a comment: *"A 4xx/5xx still has a body worth
showing (the server's 'invalid password' page), so it is rendered rather than turned into an error —
matching a real browser, which shows the page."* So one repo held two answers to one question, and
the wrong one sat on the path virtually every navigation takes. When a rule is found violated, grep
for **every implementation of that rule**, not for the shape the bug presented in: the odds are good
that one of them is already right and nobody reconciled them.

**The gate's honesty floor.** `G_ERROR_DOCUMENT` binds a port, learns it, drops the listener, and
asserts the resulting fetch still `Err`s. Without that claim an engine that never reported a network
failure at all would pass every "did it render?" assertion in the file — *"an error status is a
document"* must not decay into *"nothing ever fails"*. Its mirror is the `200` vacuity guard, which
stayed green under both RED patches and is what proves the other claims failed for the real reason.

## The connection cap — a page's images are lost to our own stampede, not to the network (t609)

Every subresource phase in `manuk-page` is an unbounded `futures_util::future::join_all` over its
whole worklist — images, external CSS, `@import`, scripts, icon masks, background images. Nothing
underneath them bounded the result either, so **N images meant N simultaneous sockets.** That reads
like a tuning detail. It is not one.

**Measured on `mangago.me`, a HEAD site of `docs/bench/corpus-v2.tsv`:**

```text
  MANUK_MAX_CONNS_PER_HOST=0     26 of 173 images in 8013ms      ← what shipped
  MANUK_MAX_CONNS_PER_HOST=6    171 of 173 images in 9487ms
```

147 images did not fail slowly or partially. They ran out the **8s subresource deadline while queued
behind our own requests**, and the per-navigation negative cache (`FAILED`) then remembered each one
as dead, so within that navigation they were never asked for again. The page rendered 85% imageless.

**The origin was healthy the entire time**, which is what makes this ours rather than the web's: a
single request for one of those images returns `200` in **0.52s**, and 27 of them fetched
concurrently by `curl` all succeed in 3.2s. We were the only thing failing.

**So the deadline was measuring the wrong interval.** A request's clock exists to bound *the
server's* slowness. It was instead being consumed by our own backlog, which converts a healthy
origin into an indistinguishably dead one. The permit is what puts the clock back on the server: a
request waits for a permit with no deadline running, and `fetch_with_deadline` starts only once the
request actually reaches the wire. Total waiting is bounded a level up by `manuk-page`'s load budget,
which is the right home for it — *"how long may this PAGE take"* is a page question, not a socket
question.

**The number was measured, not cited.** The knee is sharp:

```text
  cap  0 → 26/173      cap 12 → 59/173      cap 48 → 26/173
  cap  6 → 171/173     cap 24 → 26/173
```

24 and 48 are indistinguishable from no cap at all, because 173 images across ~8 hosts is only ~22
per host to begin with. 6 sits on the right side of a cliff the engine was falling off, and it
happens to coincide with Chromium's HTTP/1.1 per-host limit — but the agreement is a check on the
number, not its justification.

**This is not a speed/capability trade, and that distinction is the whole point.** The North Star's
standing trap is *"fast because we never loaded the images"*. Here the engine was **both** slower
**and** not loading the images, and one change moves both: on well-behaved sites the image phase gets
*faster* while landing the same content (bbc.com 22/22 in 2825ms → 22/22 in 1282ms; wikipedia 6/6 in
1071ms → 6/6 in 399ms). Doing less concurrently gets more content, sooner.

**Placement: one choke point, not one per phase.** The permit lives in `fetch_scoped`, which every
subresource in every phase passes through, rather than in each phase's `join_all`. A rule implemented
once cannot have copies that disagree — the defect shape §VI.3 was extended for. Two orderings there
are load-bearing:

- **After** the single-flight `INFLIGHT` gate, so a caller parked on a URL lock holds no permit and
  therefore cannot starve the very request it is waiting for. The deadlock is avoided by
  construction rather than by argument.
- **Before** `fetch_with_deadline`, so the 8s clock starts at the wire and not at the queue.

**The document is deliberately exempt.** `fetch_document` does not route through `fetch_scoped` at
all, so the thing the user came for never waits behind a tracker. Capping it would trade *"some
sites are slow"* for *"some sites are unreachable"*, which is the same non-trade `document_timeout`
already exists to refuse.

**Keyed by origin `(scheme, host, port)`, not by host.** A socket to `:443` is not a socket to
`:8080`, and two origins sharing a hostname must not queue behind one another.

`max_conns_per_host()` is deliberately **not** memoised into a `OnceLock`, unlike `request_timeout`
and for the reason `g_load_document.rs` documents at its head: `G_CONN_CAP` has to run its capped and
uncapped arms in one process to show that the cap is what moves the number, and a `OnceLock` would
let whichever arm ran first decide for both.

## XMLHttpRequest had the legacy half of its API and none of the EventTarget half (tick 613)

```text
  xhr.onload            function      xhr.addEventListener      undefined
  xhr.onerror           function      xhr.removeEventListener   undefined
  xhr.onreadystatechange function     xhr.dispatchEvent         undefined
  xhr.onabort/onloadend function      xhr instanceof EventTarget false
                                      prototype chain           ? > Object
```

`XMLHttpRequest` is defined in the JS prelude as a plain object with `on*` handler properties. It was
never an EventTarget, so `xhr.addEventListener('load', fn)` — the idiom essentially all modern code
uses — was **`TypeError: ... is not a function`**, which under strict mode kills the calling frame. The
request is not merely un-listened-to; it is **never sent**, and whatever else that frame was doing dies
with it.

### The population, measured

Across the 20 HEAD sites of `corpus-v2.tsv` (each site's HTML plus up to 12 of its external bundles):

```text
  use `new XMLHttpRequest`               8 of 16 sites   (50%)
  addEventListener within 500ch of one   4 of 16 sites   (25%)
  XHR-specific listener event names      readystatechange 9 · progress 4 · loadend 3 · timeout 2
```

`readystatechange` and `loadend` are names essentially nothing else fires, so those are XHR by
construction. This is also `www.welt.de`'s second failure rung, behind t612's `innerText`.

### Six open-coded dispatch sites, and they had already drifted

Every XHR event was fired by hand at each site, across three delivery paths — and the two disagreed:

| event | streaming (`__deliverEnd`) | buffered (`__deliverXhr`) |
|---|---|---|
| `readystatechange` | fired | fired |
| `load` / `error` | fired | fired |
| **`loadend`** | **fired** | **NOT fired** |

So whether `onloadend` ran was a function of **whether the response happened to arrive in chunks** — a
spec event whose delivery depended on transport framing. Everything now goes through a single
`__xhrFire(x, type, ev)` that runs the `on*` handler and then the listener list, so there is no longer
a place to fire an event *from*. Both delivery paths are gated separately, because a gate on one path
would have called the divergence green.

`onprogress` had the mirror-image bug: the streaming path *fired* it, but the constructor never
*declared* it, so `'onprogress' in xhr` — the ordinary feature test — answered NO about an event we
genuinely deliver. **A capability we have and deny is the same class of lie as one we claim and lack.**

### What the listener list must do to be an EventTarget rather than an array

Listeners live in JS on the instance (an XHR has no node reflector for the Rust EventTarget bindings to
operate on), so the observable contract is what carries the weight:

- **duplicate registration collapses** — same callback twice registers once
- **`once` removes before invoking**, not after
- **the list is copied before dispatch**, so removing during dispatch does not skip the next listener
- **a throwing listener does not prevent the others** — one page's bug must not become a dead request
  for everything else listening
- the event object is real: `type`, `target`, `currentTarget` are set

### Still missing on XHR, named rather than implied

`upload` (the progress object for uploads), `timeout`/`ontimeout`, `withCredentials`,
`overrideMimeType`, and `responseXML`. Also not EventTargets: `performance` and `screen.orientation` —
neither showed any usage in the corpus scan, and neither should be built until one does.

⚠ **A grep over a registration macro cannot tell you what is writable or callable.** t612 closed by
listing `nodeValue` as an unwritable property, derived by grepping `prop_guarded!(prop, …, None)`.
Probing found `nodeValue` **already writable** from a setter on another prototype the grep never saw.
The same instrument-artifact shape as the stale `[id]` message deleted at t611. **Probe; do not grep.**
[[board-and-constellation-stale]]

## A 404 page is a document to RENDER, not code to EXECUTE (tick 616)

t607 stopped `manuk_net::fetch` failing on `status >= 400`, because an error status arrives with a real
body and every browser renders it. That was right, and its comment promised the rest:

> *"The status is not swallowed: it rides on `Response::status` for every caller that cares."*

**None of the six subresource callers cared.** All six were the same line:

```rust
let text = manuk_net::fetch(&url).await.ok().map(|r| r.decoded_text());
```

reading *"the request completed"* as *"the request succeeded"*. The consequences, by consumer:

| subresource | what a 404 produced |
|---|---|
| `<script src>` | the error page injected into the node **as inline JavaScript** |
| `<script type=module>` | the error page **compiled as a module** — `SyntaxError: expected expression, got '<'` |
| `<link rel=stylesheet>` | HTML parsed as CSS |

And a `SyntaxError` is not a quiet failure: t612 and t615 spent two ticks on what a throw costs the
frame that raised it.

### One fact, three consumers, three different correct answers

A 403 challenge page is:

- a **document** to the navigation path — render it (t607)
- **not evidence** to the certificate — refuse to score it (t611)
- **not code** to a subresource loader — do not execute or apply it (t616)

**Getting one right does not settle the others**, which is exactly how a correct tick introduced this
defect. The fix is a single `subresource_text(&Response) -> Option<String>` that all six sites route
through, because patching six sites is how you get a seventh.

`< 400` rather than `2xx` on purpose: redirects are already followed by the time a caller sees a
response, and a revalidated `304` returns the **stored** entry (status 200), so this rejects exactly
the error statuses and cannot regress a path that works today.

### The refusal must leave the ESTABLISHED "nothing to run" state

A failed fetch and an SRI mismatch both leave `src` in place, precisely so `collect_inline_scripts`
skips the node. An error response lands in that same state rather than inventing a third one — a RED
probe that removed `src` on the error path goes red, because the node then stops looking external and
the rest of the pipeline would try to run an empty script.

⚠ **`Page::load` DOES NOT FETCH.** The gate's first draft used it, so every assertion was true by
construction and it passed **with the fix disabled**. `Page::load_async` is the path the shell and the
renderer take and the one that fetches subresources. A network gate written against the sync
constructor measures nothing. [[page-gates-need-features]]

## `join_all` is one future — a fan-out under a cancelling deadline delivers all or nothing (tick 655)

**The load budget is enforced as a hard `tokio::time::timeout` around the whole subresource phase
sequence.** The justification written above it is that cancelling mid-phase is safe by construction:
*"each phase fetches everything it needs and only then applies it to the DOM, so a dropped future
loses that phase's ENHANCEMENT and never a half-mutated document."*

That is true of a phase and **false of a fan-out**, and the difference is the whole bug:

```rust
// the shape, five times over: images, external CSS, @import rounds, background images, masks
let fetched = futures_util::future::join_all(urls.map(|u| async move { (u, fetch(&u).await) })).await;
for (url, bytes) in fetched { /* decode, cache, apply */ }
```

`join_all` is a **single** future. It yields its vector when the *last* member settles — so under a
cancelling deadline, one host that accepts the connection and never answers discards every response
that had already arrived, decoded, in memory, paid for. The phase does not lose the work it had not
done yet; **it loses the work it had.** On a page whose pictures are the content, that is not a lost
enhancement — it is the page.

### The primitive

```rust
async fn collect_before_deadline<F, T>(futs: impl IntoIterator<Item = F>, deadline: Option<Instant>)
    -> Vec<T> where F: Future<Output = T>
{
    let mut pending: FuturesUnordered<F> = futs.into_iter().collect();
    let mut out = Vec::with_capacity(pending.len());
    let Some(deadline) = deadline else {                    // un-budgeted: exactly as join_all
        while let Some(v) = pending.next().await { out.push(v) }
        return out;
    };
    loop {
        match tokio::time::timeout_at(deadline.into(), pending.next()).await {
            Ok(Some(v)) => out.push(v),   // banked AS IT LANDS
            Ok(None)    => break,         // everything settled, with time to spare
            Err(_)      => break,         // the deadline ends the WAITING, not the RESULTS
        }
    }
    out
}
```

`FuturesUnordered` polled item by item is the entire difference: each answer leaves the future's
stack and lands in `out` the moment it arrives, so a cancellation costs only what had not arrived.

### Three things that are easy to get wrong

**1. The deadline must be held back from the budget's end, and taken OUT of the budget.** A fan-out
that stops fetching at exactly the deadline still lands nothing, because the outer `timeout` drops the
decode-and-apply along with the fetch. `COMMIT_RESERVE` (400ms) is subtracted from the budget for
precisely that window. Adding it to the budget instead would buy correctness by extending how long a
tab can be busy — trading a Bar 0 promise for a capability, which the ratchet refuses.

**2. `settled` ≠ `attempted`.** Every one of these phases keeps a *"we already asked"* set so a dead
endpoint is asked once and remembered (the nytimes storm: 507 duplicates of 813 fetches, and why
`G_DEDUP` exists). A request the deadline interrupted **did not answer "no"** — nobody asked it to
finish. Recording it there turns a slow host into a permanently blank image for the rest of the
navigation: the deadline deciding a capability question it was never asked. So the bookkeeping is
filtered to what actually settled — and the mask phase's marking had to **move to after the fetch**,
where writing it early was harmless only while the whole phase died together with it.

**3. The cancellation was itself a duplicate-fetch source.** `load_async` runs a budgeted image pass
and `finish_loading` runs another. When the first was cancelled it lost the *record* along with the
bytes, so the second re-fetched everything: measured **4 responses for 2 images**, a `G_DEDUP`-class
storm caused by the cancellation rather than by the dedup logic. Banking what arrived banks the
bookkeeping, and the count falls to 2. `G_IMAGES_SURVIVE_BUDGET` asserts that count, so the
bookkeeping half cannot rot silently behind the visible half.

### Where it is applied, and where it deliberately is not

Applied: `<img>`/`<video poster>` images, external `<link>` stylesheets (the phase tick 654 made
*ordering*-correct — still all-or-nothing one level down), `@import` rounds, background images, mask
images. **Not applied:** `pump_page_fetches` and the script fan-out, where a *partial* set has
ordering semantics this primitive does not answer. Naming the exclusion is the point — the recurring
failure here is *one rule, N implementations*, and an unlisted N is how it recurs.

### The control that saved the gate

`G_IMAGES_SURVIVE_BUDGET` first asserted on the element's **laid-out width**. It read 784 (the full
content width) for all three images *with the fix in*, which looked exactly like the fix failing. The
control — no stall, generous budget, same page — reported `decoded=Some((41, 23))` with
`rect_w=Some(784)`: the bytes are there and correct, and **the natural size never reaches layout.**
That is a separate, larger fidelity defect. Without the control this tick would have reported a
working fix as broken and then gone looking for the wrong organ. *Suspect the instrument before the
subject; and when a fix and a control disagree, the control is the one that measured something.*

## We hung up on it — h2's 16 KiB header limit makes a class of origins unreachable (tick 658)

**`h2`'s default `SETTINGS_MAX_HEADER_LIST_SIZE` is 16 KiB.** A response whose header block exceeds
it is not truncated, not downgraded and not retried: the client sends `RST_STREAM(PROTOCOL_ERROR)`
and the navigation fails. The page does not load slowly or partially. **It does not load, and it is
indistinguishable from a dead host.**

`playhop.com`, a HEAD site of `corpus-v2.tsv`, booked `unreachable` in the tick-657 certificate
sweep. `curl` fetched the same URL in 2.5s and 978 KB. `RUST_LOG=trace` named the organ:

```text
  connecting to [2a02:6b8::549]:443 · connected · TLS ok · h2 ok · request sent
  h2::proto::streams::recv: stream error REQUEST_HEADER_FIELDS_TOO_LARGE
                            -- recv_headers: frame is over size; stream=StreamId(1)
  send_reset(..., reason=PROTOCOL_ERROR, initiator=Library)
```

**`initiator=Library` is the confession — we reset the stream.**

### It is a class, and the number is not ours to choose

A long `Set-Cookie` ladder, a fat `Content-Security-Policy`, a `Link:` preload list: the ordinary
output of any session-heavy portal crosses 16 KiB. Chrome announces **256 KiB**, and the North Star
settles the value without a debate — *on capability, Chromium is the CEILING to MATCH*. This is not a
knob tuned until one site worked; it is the number the web is built against.

```rust
Client::builder(TokioExecutor::new())
    .http2_max_header_list_size(HTTP2_MAX_HEADER_LIST_SIZE)   // 256 KiB, Chrome's announced value
    .build(connector())
```

```text
  before   playhop.com  UNMEASURABLE [unreachable]
  after    playhop.com  sites 1 · scored 1 · h-overflow clean · dead-target clean
```

### The finding underneath the finding: a bucket that assigned blame

`Unmeasurable::Unreachable` explained itself as *"the request never completed
(DNS/TLS/connect/timeout) — no HTTP status exists, so this is a corpus or network problem, **not a
rendering one**."* That last clause is a **conclusion, not an observation**, and it was false on the
first row anyone checked. The bucket is four causes wide — DNS, TLS, connect, **protocol** — and the
protocol one is always potentially ours.

This is `STATUS.md` Lesson 4 in a new place: *an oracle must never be able to charge its own slowness
to your account.* Here it was charging its own **defect** to the corpus, and the mechanism was a
sentence rather than a number. The text now names what is not known instead of asserting what is, and
tells the reader the discriminator: **fetch it with curl before believing it is not ours.**

### The cheap discriminator, and what it found

One `curl` per host with a real Chrome UA separates the whole bucket in about a minute:

```text
  service.smt.docomo.ne.jp   curl(35)  SSL: unsafe legacy renegotiation disabled   <- open question
  bill.pitc.com.pk           curl(28)  connection timed out after 20s              <- dead host
  www.fawanews.sc            curl(60)  cert subject name does not match            <- a browser refuses too
  playhop.com                http=200  978,840 bytes in 2.5s                       <- OURS
  www.imdb.com               http=202  0 bytes                                     <- bot wall by another name
```

Three of four `unreachable` rows really were not rendering work — and they say so now **because they
were checked**, which is a different epistemic state from a string that said so by default.
`docomo`'s legacy-renegotiation demand is left as a named question rather than a verdict: a browser
that accepted unsafe renegotiation to win a site would be trading a security property for a score.

### Gating a transport setting honestly

`G_H2_LARGE_RESPONSE_HEADERS` runs a genuine h2 exchange over loopback (`http2_only` gives prior
knowledge, so no TLS/ALPN is needed): a hyper h2 server answering with a ~40 KiB header block against
a client built from `manuk_net::HTTP2_MAX_HEADER_LIST_SIZE`.

- **The control runs FIRST and is asserted** — the same exchange at h2's 16 KiB default must FAIL, so
  a green can never mean *"the fixture forgot to send big headers"*.
- **A third assertion pins the constant at ≥256 KiB.** Without it, an edit that shrank the constant
  *and* the fixture together would still pass the exchange — the gate would move with the bug.
- **It states its own limit.** It proves the VALUE suffices; it does not prove the one line that
  hands the constant to the process client, because a cleartext loopback socket negotiates HTTP/1.1
  and that is a different limit and a different defect. Saying so is cheaper than a gate that quietly
  claims more than it tests.

## A reload inherited the previous load's failures, for the life of the process (tick 683)

`manuk_net::FAILED` is the per-navigation negative cache: a dead tracker is not asked for again while
one page loads, which is half of what keeps `G_DEDUP` at zero duplicate network requests. Its own doc
comment has said, since it was written:

> *"Cleared per navigation, so a reload really does retry."*

**Nothing on the navigation path ever cleared it.** `reset_fetch_stats()` — the only function that
does — had exactly two callers: `g_dedup` itself, and one unrelated `manuk-wpt` subcommand. So in the
shell, in `Page::load_async` and in the fidelity sweep, the negative cache (and the `NETWORKED` /
`SEEN` / `INFLIGHT` sets with it) was effectively **per-PROCESS**.

The user-visible consequence is the opposite of dedup: **pressing reload on a page that half-loaded
gives you the same half-load, for the life of the process.** A dead CDN at 9am is a dead CDN until the
browser restarts. And it is silent — from the fetch layer's point of view, this is the feature working.

`manuk_net::begin_navigation()` clears `FAILED` / `NETWORKED` / `SEEN` / `INFLIGHT`, and is called at
the top of `Page::load_async`.

- **Not `Page::load`**, deliberately: `render_iframe` calls `load` for a SUBFRAME, and resetting there
  would clear the parent navigation's state in the middle of it.
- **Separate from `reset_fetch_stats`**, deliberately: the COUNTERS are what `G_DEDUP` reads, and a
  navigation that zeroed them would erase the measurement of itself. This clears caches, not accounting.
- **The POSITIVE HTTP cache is untouched.** A navigation should still be served what it already has;
  only the record of *failure* is per-navigation.

`G_DEDUP` now asserts both halves, because they are opposites and a fix could buy one with the other:
a second navigation must issue network requests again (**0 without the fix — RED**), *and* it must
still make zero duplicates within itself (a retry bought by turning dedup off trades the nytimes bug
back in for the reload bug).

### What it did NOT fix, stated plainly

This was found while chasing `www.agoda.com`'s bimodal render — 65 paths shared with Chrome on the
first navigation in a process, 10 on every one after, with `external scripts` going 1072ms → 9ms → 4ms.
**The fix did not move it.** Draws 2 and 3 still take 4–10ms in that phase, so the negative cache was
not the cause there; the positive HTTP cache serving those scripts is the more likely story and it is
not yet explained.

⚠ And agoda is a poor lever for the next attempt, which is worth writing down rather than rediscovering:
across runs the **ORACLE's** own population for that site ranges from **13 paths to 808**. The site
serves Chrome a shell sometimes and a full application other times, so both sides of the comparison
move. Tick 682's retraction established that within one sweep the oracle was stable at 808; across
sweeps it is not. A site that is unstable on both sides cannot settle a question about our render.

[[reliability-doctrine]] [[conformance-and-oracles]]

## A comma is a legal URL character, and the reference does not wait for images (tick 1046)

### The defect: `srcset` split on commas

`parse_srcset` split candidates on `,` and justified it in its own comment — *"a comma inside a URL is
vanishingly rare compared to a missing space after one."* One grep over the burndown corpus, no build:

```text
   pages with a real body ..................... 170
   ships a `srcset` ...........................  40   23.5%
   …with a COMMA inside a candidate URL .......   4   ← one site in TEN that uses the attribute
      www.kuechenmomente.de · www.kroftools.com · xhdesign.today · www.timeline.com
```

Two ordinary shapes produce it: **an image CDN's transform segment**
(`/upload/w_400,h_300,c_fill/hero.jpg 400w` — Cloudinary's standard form) and **every `data:` URI in
existence**. A shredded candidate is not a smaller image: the fragments are not URLs, the list yields
nothing, and the element renders a **broken-image placeholder**.

HTML's scan is two-phase, and that is what disambiguates the comma:

- **the URL runs to the next WHITESPACE** — an interior comma is simply part of it — and only a
  *trailing* comma ends the candidate (the spec's signal for "no descriptor");
- **the descriptor then runs to the next COMMA**, not to whitespace.

`a.png,b.png` therefore stays **one** URL, which is what Chrome does too, and is asserted as a control.

### ⚠⚠⚠ Instrument trap 1: `--dump-dom` does not wait for network images

Served the same battery over real HTTP and **every image came back `0x0` in the reference — including
the negative rows**, a plain `<img src="a.png">`. `--virtual-time-budget=5000` fixed it once and the
**identical command returned `0x0` again**. That is not a mis-provisioned reference to work around; it
is **no steady state**, and a reading that does not repeat is not a reading.

> **The caveat this creates is bigger than the tick.** Any battery whose subject is an image *loaded
> over the network* has been compared against a reference that may not have loaded it. `data:`-URI and
> CSS-only batteries are unaffected (the bytes are present synchronously). **Build a load-settled
> reference before pointing the method at images again.**

### ⚠⚠⚠ Instrument trap 2: the battery could not express its own subject

Having retreated to `data:` URIs to dodge trap 1, **every `srcset` row was doomed before it ran** — a
`data:` URI contains a comma, and the parser split on commas. The battery's sixteen "srcset is
ignored" rows were measuring the very bug that made the battery invalid.

**A fixture that cannot express its subject reports the subject as broken.** This is the sharpest
instance yet of *the first run of a new instrument measures the instrument*, and the tell was that the
**negative rows disagreed with the positive ones for the same reason** — `<img src="data:…">` worked
while `<img srcset="data:…">` did not, on the same bytes.

### And a fix that could not be made to fail was reverted

`select_image_url`'s doc says *"One function because there are two callers … Two independent
selections is the two-cascades trap in a different organ"* — and `decode_inline_images` is a **third**
caller reading `attr("src")` directly. Routing it through the selector is right by that contract,
compiles, and **changed not one row**. t834 decides it: *a copy of a rule added for symmetry is
unreachable code guarded by a test that cannot fail.* Reverted, and recorded so the next tick knows
the call site is still there and why it was left.

### Open, and it needs an instrument before it needs an engine change

Whether `srcset`/`<picture>` selection works on the **network** path is **unknown** — that is the
26.5%-of-corpus question, and it cannot be answered until the reference settles its loads. Pending
that: Chrome picks the **2x** candidate at `devicePixelRatio: 1` on every `x`-descriptor row
(reproduced on two instruments, DPR read back as `1`), which contradicts the obvious reading of the
selection algorithm and **must be confirmed against a non-headless Chrome before any engine change
chases it**.

## The engine picked the candidate and the DOM published `src` (tick 1274)

`select_image_url` has run the full `<picture>` → `srcset` → `src` selection since t582, and its own
doc-comment is emphatic that there must be **one** selection for all its callers. There were two
answers all along, because a *third* consumer was never wired to it: `<img>.currentSrc`, the DOM
property, was a getter that returned `this.src`.

The comment above that getter is the part worth keeping, because it was **true when written and
nobody re-read it**: *"This engine loads an `<img>`'s `src` attribute (it does not yet do
srcset/`<picture>` candidate selection for the bitmap)."* That was an honest statement of a real
limitation in the tick that wrote it, and it became false one tick later when `select_image_url`
landed — at which point it stopped documenting a limitation and started **justifying a bug**.

### The empty string, and why one of them cost 795 subtests

`<img srcset="…">` with **no `src` at all** is legal, and it is what WordPress, every CMS and every
image CDN emit. There, `this.src` is `''`. So the property did not merely name the wrong file; for
the most common authoring shape on the modern web it named **no file**.

WPT's `the-img-element/sizes` harness reads the reference image's `currentSrc` **once per
paragraph** and calls `assert_unreached` on every sibling when it is falsy. One empty string at the
top of a group therefore failed the entire group, and the directory read **0 of 795** — zero, not a
long tail. Publishing the selection took it to 472.

### ⚠⚠⚠ The correction that arrived as a regression

The sibling directory `the-img-element/srcset` went **188 → 131** the moment `currentSrc` became
real. That drop is not a new defect; it is the old one becoming visible. Those rows feed a
**malformed** `srcset` — `1x 1x`, `1w 1w`, `1w 1x`, `0w`, `-1w` — and assert that the element
selects **nothing**. Our parser accepted every one of them, but every image published `''`, which is
the same `''` an invalid list is required to produce. A wrong mechanism was agreeing with the right
answer, and 57 subtests were scoring on the agreement.

> **A vacuous pass is a debt whose interest is charged to the tick that fixes the real thing.**
> Publishing a real value did not break those tests; it removed the accident that had been paying
> for them. The parser was always wrong and the metric could not see it.

Tightening `parse_srcset` to HTML's own descriptor rules did not merely repay the 57 — the directory
finished at **241/252**, above where it started. The rules that were missing, each of which the old
"read only the first descriptor token" shortcut silently ignored:

| Rule | Rejects |
|---|---|
| at most one `w`, at most one `x`, never both | `1w 1w` · `1x 1x` · `1w 1x` · `1x 1w` |
| a width is a positive integer | `0w` · `-1w` · `1.5w` |
| `h` is meaningless without a `w` beside it | `1h` alone (but `1h 900w` is valid) |
| any unrecognised descriptor is an error for that candidate | `bogus` |

### Two boundaries, and they are separate arms

Descriptor **validation** decides whether a candidate survives. The descriptor **scan** decides
where the next candidate *begins*, and it is parenthesis-aware: every comma between `(` and `)`
belongs to one token, so `data:,a ( , data:,b 1x, ), data:,c` is **two** candidates and the answer is
`c`, while an unclosed `(` swallows the rest of the attribute and yields **nothing**. Splitting at
the first comma instead selects `b` — a URL the author never offered. `G_IMG_CURRENT_SRC` proves
each arm under its **own** mutation; asserting both under one is how a gate ends up pinning half of
what its message claims.

### The table is keyed by `(arena, NodeId)`

The selection is published from `manuk-page` into a side table that `manuk-js` reads, rather than
recomputed in the getter — a second selection of the same image is the two-cascades trap the
function's doc-comment already warns about. The key carries the **arena** because a `NodeId` means
nothing outside its own document, and the fixture that matters here is *iframed*: keyed on the id
alone, the child's node #7 answers with the parent's node #7, confidently and about a different
element. That is the one-arena bug `node_and_dom` was written to close, recurring in a new table.

### Not trimmed, and that is a test

A `srcset` URL was already delimited by **ASCII** whitespace, so anything still attached to it is
part of the URL. Rust's `str::trim` is **Unicode**-aware and eats U+00A0 — and WPT checks exactly
that: `<img srcset="\u{a0}data:,a">` must resolve to `…/%C2%A0data:,a`. One convenience call turned
two conformance rows into silent wrong answers.

## `sizes` is a FIRST-MATCH list, not a last entry (tick 1275)

HTML's *"parse a sizes attribute"* is a list of `<source-size>` — each an optional
`<media-condition>` followed by a `<source-size-value>` — and **the first entry whose condition
matches wins**. `sizes_slot_width` took the **last** entry, and understood exactly `px` and `vw`.

### The old code estimated its own damage, and the estimate was wrong

Its comment was honest and specific: *"we take the LAST entry's length, which is that unconditional
fallback… one candidate step off at worst, where ignoring `sizes` entirely is the
thumbnail-across-a-hero bug this replaces."* Shipping that was the right call at the time.

But the canonical responsive-image idiom on the real web is

```html
<img srcset="…" sizes="(max-width: 600px) 100vw, 50vw">
```

— *"full width on a phone, half width on a desktop"* — and on a phone we answered **50vw**. That is
not one candidate step: **the narrow viewport got the smaller file precisely because it was
narrow**, which is the exact inversion of what the author wrote. `sizes` is how a page states how
big the image will BE, so a wrong answer is a wrong intrinsic size, and a wrong intrinsic size
re-wraps everything below it.

> **A bounded approximation should carry its bound as a MEASUREMENT, not as an estimate.** This one
> said "one step off at worst" and was never tested against the idiom it would most often meet.

### What the rewrite covers

First-match ordering · the full length-unit table · `calc()`/`min()`/`max()`/`clamp()` ·
top-level-comma splitting that is aware of `()`/`[]`/`{}` · parse errors falling back to `100vw`.

Two details that are easy to get backwards, both pinned by `G_SIZES_FIRST_MATCH`:

- **The unit table must be longest-suffix-first.** `vmin` ends in `in`; a shortest-first table turns
  `0.1vmin` into 96 pixels.
- **`clamp(1px, -50px, 100px)` is `1px`, not a parse error.** The clamping happens before the sign
  is judged, so the negative middle argument never reaches the validity check.

### ⚠⚠⚠ One histogram bar, two mechanisms — the rank was right and the price was wrong

t1274 left this directory at 472/795 and the 323 remainder *looked* like one more `sizes` push. It
was not. Re-histogramming by the **sibling's own** `sizes` value — the failing element, rather than
the paragraph's reference, which is what the first pass keyed on — the survivors are almost entirely
**media-query grammar**:

```text
  not (unknown "general-enclosed") 100vw, 1px
  (min-width:0) or (unknown-mf-name) 1px
  not print 100vw, 1px          not } 100vw, 1px
```

Those belong to `manuk_css::media_query_matches`, which knows `not`/`only`/`and` and features, and
does not know `or` or Media Queries Level 4's *"an unknown condition evaluates to FALSE"* rule. So
the leg landed here is worth **+40**, and ~283 sits behind a different mechanism in a different
crate — one that `<picture>`'s `<source media>` and every `@media` block also read, which makes it
worth more than this directory alone.

This is t1179's *"an AREA is not a CAUSE"* recurring one level down: **a directory is not a cause
either, and neither is a single failing-message shape.**

## TLS chain completion via AIA (R0.1.a.a)

Some servers send only their leaf certificate and omit the intermediate CA (found: `ebanking.bdm-sa.com`,
leaf issued by Sectigo OV R36). Chrome follows the leaf's Authority Information Access `caIssuers` URL and
downloads the missing intermediate; bare rustls/webpki does not, so fetches failed with
`invalid peer certificate: UnknownIssuer`. `engine/net/src/aia.rs` wraps `WebPkiServerVerifier`: only on
`UnknownIssuer` it fetches the intermediate over plain HTTP (cached per URL, ≤3 hops, ≤64 KiB, 5s timeouts)
and re-verifies against the SAME webpki root store — so trust is never relaxed; an untrusted root or
self-signed leaf still fails. Gates: `aia::tests` (hermetic openssl-minted chain; plain webpki is the
red mutant). Note ebanking.bdm-sa.com itself intermittently drops the TLS handshake (EOF) even for
`openssl s_client`, so a live "3/3" on that host is bounded by the server, not the client.

## Gate-mutation seam is a cargo feature, not an env var (REVIEW.1.a)

`MANUK_SCOPE_MUTATE` / `MANUK_POLICY_MUTATE` used to disable the egress fence and the consent policy in any
build. They are now read only through `manuk_net::scope::mutant(var)`, which is a constant `false` unless the
non-default `gate-mutation` feature (manuk-net, forwarded by manuk-mcp) is on. Shipped builds never read the
env vars; `mcp/tests/exfil8.rs` asserts that in a default build (`mutation_env_is_inert_in_release_seam_off_build`)
and keeps the red-path test (`fence_mutation_turns_every_live_channel_red`) under `--features gate-mutation`.

## A settled `fetch` body needs BOTH channels — the wire bytes and the decoded text

A `Response` has two readings: `text()`/`json()` use the host's decoded string, while `arrayBuffer()`, `bytes()`,
`body` and an `arraybuffer` XHR use the bytes. `pump_page_fetches` (headless load, `--gui-path`, the agent's settle)
passed only `decoded_text()` to `resolve_fetch`, which re-encodes that text as UTF-8 for the byte channel: every byte
above 0x7F arrived doubled (`d9 c4` -> `c3 99 c3 84`). Nothing throws. The visible symptom was on x.com: its sign-in
column is a binary payload served as `text/plain`, so the client rendered an empty element over the server's buttons
and email field (W7.H5.1.b). The GUI window's streaming path passed chunks as bytes and was not affected.

Rule: a host that has the wire bytes calls `resolve_fetch_bytes` (or the `_inner` form with both); `resolve_fetch` is
only for a caller whose body really is text. Gate: `engine/page/tests/w7h51b_fetch_binary_body.rs`.

Tracing note: with `resp.body`, `console.error` silent and no boot error, a `Proxy` around the response and a byte
dump of the first chunk is what showed it; X's `console.debug(Error)` lines are its own fingerprinting, not a fault.

FL.P1.4.a.a.b.a: `fetch_ttfb` splits (MANUK_PHASE_TIMING) into `ttfb_write` / `ttfb_server` / `ttfb_read` via `TimedIo`, a delegating IO wrapper on the connector's
streams (process-global stamps, one request in flight; only writes of >0 bytes count, hyper flushes an empty buffer after the response). On the keep-alive arm of
the loopback bench the pooled ttfb rise (~+132 us over fresh connect) is request-write (+127 us), not the server. See docs/sprint/fl/p1/fl_p1_4_a_a_b_a.md.

FL.P1.4.a.a.b.a.a: `ttfb_write` splits further into `ttfb_handoff` (request to hyper -> entry of the first write call) and `ttfb_sock` (the write call itself; `TimedIo` stamps the
FL.P1.4.a.a.b.a.a.a: `ttfb_handoff` splits into `ttfb_wake` (request submitted -> the connection task's first IO call, stamped `IO_POLL_FIRST`) and `ttfb_dispatch` (that call -> first write). Pooled keep-alive loopback: wake ~152 us vs ~17 us fresh, dispatch 2 vs 7 us, so the rise is the idle-task wake-up (worker scheduling / dispatch-channel waker / OS thread wake are not separated). Evidence: docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a.md. No speed claim.
write ENTRY, since hyper sends the request in one write and an exit stamp makes sock read 0). On the keep-alive loopback arm the pooled write rise (+125 us) is the handoff to the
idle connection task (154 us vs 24.5 us fresh); the socket write is not slower (16 vs 21 us). Wake-up vs worker hand-off vs dispatch channel is not yet separated. See docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a.md.
FL.P1.4.a.a.b.a.a.a.a: `ttfb_wake` splits into `ttfb_wake_call` (submit -> first `Waker::wake` on the hyper task, stamped by a waker wrapper in `ProbeExec`, MANUK_PHASE_TIMING only) and `ttfb_wake_sched` (wake -> first IO poll). Pooled loopback: call 4 us, sched ~146 us (fresh: 0), so the idle-task wake-up cost is scheduling / thread wake, not the wake() call. Evidence: docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a.md. No speed claim.

FL.P1.4.a.a.b.a.a.a.a.a.a.a: `ttfb_wake_sched` splits further (MANUK_PHASE_TIMING only; unpark hook on the session runtime): `ttfb_sched_park` (wake() -> worker's next unpark) 146 us, `ttfb_sched_runq` 0, `ttfb_sched_task` 0 — the delay is before the worker returns from park, not in task dispatch. Evidence: docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a.md. No speed claim.

FL.P1.4.a.a.b.a.a.a.a.a.a.a.a: `ttfb_sched_park` splits (MANUK_PHASE_TIMING only; `on_thread_park` stamp): `ttfb_sched_busy` (wake() -> park entry) 148 us, `ttfb_sched_idle` 0 — the session thread is running, not parked, for the whole pooled wake->unpark span. Evidence: docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a.md. No speed claim.

FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a: the ~150 us busy span splits (MANUK_PHASE_TIMING only; `CallerProbe` on the pooled request future): `ttfb_busy_caller` (wake() -> request poll returns) 0 us, `ttfb_busy_rest` (poll return -> connection task first poll) 153 us (99-100%) — the work is on the session thread after the request future yields. Data: docs/sprint/fl/p1/FL_P1_4_a_a_b_a_a_a_a_a_a_a_a_a.md.

FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a (phase-timing only): `RootProbe` on the session `block_on` future splits `ttfb_busy_rest`; ~150 us (100%, 3x200 ka, chrome_ver=145.0.7632.116) is the root future's own poll after the request future yields (`ttfb_rest_root`), post 0. See docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a.md.
- FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a (phase-timing only): on a pooled navigate the ~150 us the session thread spends before the connection task's first poll is `prewarm_js()` (second arm of `load_url`'s join), 99% of `ttfb_rest_root`; see docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a.md.
- FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a: pooled prewarm_js (~145 us p50) = global_eval 123 us (85%), engine_handle 11, precompile 10 (see docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a.md)
- FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a (phase-timing only): the pooled prewarm's ttfb_pw_global ~126 us = JS_NewGlobalObject 80 us (63%) + evaluate_script("0") ~46 us (see docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a.md)
- FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a: pooled prewarm_js skips the throwaway global after the first per thread (MANUK_PREWARM_ALWAYS_GLOBAL=1 restores it): ttfb_pw_global 125 -> 9 us, ttfb_root_prewarm 147 -> 31 us p50.

## TLS key exchange is hybrid post-quantum (PQC.1)

`engine/net/src/pq.rs` is the one place a rustls crypto provider is installed (`pq::install_default()`; lib.rs connector,
proxy.rs tunnel, aia tests). It is ring's provider with `X25519MLKEM768` prepended (libcrux-ml-kem + ring X25519, RFC 10024
layout: ML-KEM part first). Group order X25519MLKEM768, x25519, secp256r1, secp384r1 matches Chrome. rustls offers only the
first group's key_share, so a classical-only server costs one HelloRetryRequest (Chrome also sends an x25519 share). Never
PQ-only. Gate: `pq::tests` (loopback: hybrid / HRR / red mutant) and `examples/kex_trace` against a Cloudflare trace.
Capture + JA4 notes: docs/sprint/pqc1/README.md.

## A hang-up before the response head is not a connect error (FL.H1.4)

search.yahoo.com closes about one connection in ten after reading the request. hyper reports
`SendRequest` with `is_connect() == false`, so the handshake retry never saw it and the whole navigation
failed. `send_raw_timed` now replays GET/HEAD twice (`DROPPED_RETRIES`) when the cause chain holds
`IncompleteMessage` or an EOF/reset `io::Error`. POST is never replayed. Gate: `g_dropped_response_retry`.

## A refused plain-http connect is retried too (FL.H1.2.e)

Only https connect errors were redialled, so one refused `http://` dial failed the navigation.
`send_raw_timed` now replays GET/HEAD on `ConnectionRefused`, on the same budget as a hang-up
(`DROPPED_RETRIES` = 2, 900 ms of backoff in all): a dead port stays dead, so it does not get the 8
https attempts. POST is never replayed. Gate: `g_refused_connect_retry`.
