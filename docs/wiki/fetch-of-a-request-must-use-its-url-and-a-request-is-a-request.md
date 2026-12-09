# `fetch(Request)`: a Request is a real `Request`, and its headers iterate

## The gap
crates.io (SvelteKit) painted an empty main section. Its data layer calls `fetch(new Request(url, init))`, and SvelteKit's
patched `window.fetch` runs `input instanceof Request ? input.url : String(input)`. Three engine defects stacked:

1. `fetch` used its first argument as a string, so a Request object was concatenated into the wire line as `[object Object]`.
2. `new Request(..)` returned a bare object, so `instanceof Request` was false and the wrapper turned it into the path
   `/[object%20Object]` (404, an HTML body, then `JSON.parse` threw).
3. `__makeHeaders` (the Request/Response `headers`) had no iterator: `for (const [k, v] of request.headers)` threw
   `headers is not iterable`.

## The mechanism
`engine/js/src/event_loop.rs`: `fetch` adopts a Request's `url`/`method`/`headers`/`body`/`signal` and lets `init` override field by
field; `Request` builds an instance of `Request.prototype` (own fields as before); `__makeHeaders` gains `entries`/`keys`/`values`/
`[Symbol.iterator]` (lowercased names, same-name values joined, sorted, as a real Headers).

## Gate
`engine/page/tests/w7h53_fetch_request_object.rs` (wire URL/method/headers/body of `fetch(new Request(..))`; red without the fix:
`[object Object]`) and `w7h53_request_instanceof.rs` (an SvelteKit-style wrapper plus header iteration; red with the instanceof /
iterator pieces removed). One page per test file: two SpiderMonkey pages in one test process crash.

## Not covered
crates.io's main is still empty after this (SvelteKit `missing_context`, DOMParser XML feed): follow-up W7.H5.3.a. The standalone
`Headers` class (dom_bindings.rs) still has no `Symbol.iterator`.
