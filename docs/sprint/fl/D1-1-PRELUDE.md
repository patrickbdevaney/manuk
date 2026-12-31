# FL.D1.1 — can ownjs run the real preludes? (measured 2026-12-18, chrome_ver=145.0.7632.116 carried for the diff rule; no browser runs)

Tool: `python3 -I bench/prelude-census/census.py` (needs release `ownjs`). It extracts the 16 event-loop preludes
(`doc_proto, clock_skew, event_loop_prelude, range, traversal, collections, attrs, reflect_table, reflect, animatable,
mutation, iframe, document_url, mse, xpath, inline_handlers`) plus `WINDOW_PRELUDE` and the two preludes that run
beside it (`LISTENER_PRELUDE`, `CSSOM_PRELUDE`) from the Rust sources (19 files, 18,454 lines), runs each whole through
`target/release/ownjs` (real parse + compile + run) and counts constructs lexically. Output: `docs/sprint/fl/d1-1/census.tsv`, `constructs.tsv`.

## Update 2026-12-31 (FL.D1.1.c): preludes are judged on the engine
Each prelude now runs after `bench/prelude-census/host_stubs.js` (the host's shapes, `doc_proto.js`, the reflect table,
and a no-op per `__native`). 14 of 19 run; 5 do not, all for engine reasons: `clock_skew`, `event_loop_prelude`,
`window_prelude` fail to parse (`new.target`), `collections` and `attrs` return at their `typeof Proxy` guard. The script
exits 1 on a host or unclassified failure; `--drop-stub document` flips 7 rows. "Runs" means the top level completes: the
stubs do not behave like a DOM, bodies of the installed functions are not exercised, and an error a prelude catches
itself is not seen. The table below is the 2026-12-18 state.

## Result at HEAD (after FL.J1.a closures): the gate FAILS, and the realm build cannot be timed
**0 of 19 preludes run on ownjs; 19 of 19 are rejected at parse.** First blocker per prelude: `new` (clock_skew, range, traversal,
iframe), `expected ';' found {` (doc_proto, animatable, mutation, document_url, inline_handlers, listener: try/catch or block
forms), `unexpected character '\'` (collections, attrs, reflect, mse, xpath, window, cssom: a backslash, most likely a regex literal or escape), `#` (event_loop_prelude),
`:` (reflect_table: an object-literal expression statement).
Because ownjs stops at the first error, a first-blocker list under-counts; the lexical census below is the breadth estimate.

Constructs the preludes use that ownjs does not implement (lexical count over all 19, comments/strings stripped; a count of
occurrences, not of distinct fixes): `new` 410, `try/catch` 307, `Object.defineProperty` 207, `Promise` 170, regex literals 106,
`in` 86, Symbol 58, `for-in/of` 40, `instanceof` 33, `JSON` 31, `Proxy/Reflect` 29, `delete` 26, getters/setters 26,
`Map/Set/WeakMap` 21, method shorthand 8, `new.target` 6, `switch` 5, generator/async 1. The preludes are ES5-style: **no
`let`, `const`, arrow, class or template literal occurs**, which are the constructs J1.a's successor slices would otherwise cost.
Needed runtime: prototypes/constructors, exceptions, regexp, Promise/Map/Set/JSON/Proxy/Reflect, accessor properties.

Gate verdict: "full prelude set runs on ownjs with no error" is NOT met, so the realm-build p50 (ownjs <= 4.5 ms vs SM 9.0 ms)
was **not measured** and no claim is made. Per the node rule the shortfall is published instead of a number. The only realm figures
that exist remain `OWN-JS.md`'s bare-engine ones (0.03 ms / 0.05 MB per empty realm), which are not a prelude measurement.
Idlharness surface count was not compared (nothing runs to produce a surface).

## Limits
Constructs are counted by a lexical scan (comments/strings stripped; regex-literal and method-shorthand patterns are heuristic),
not by a parser; 'in' includes the `in` of `for-in`. The rejection list is exact only for the first blocker per file.

## The gate can go red / green (shown)
`--drop doc_proto.js` (that prelude's source emptied) -> `1 run on ownjs, 18 rejected`, doc_proto.js `ownjs_ok`: the tool reports
success when a prelude does run. Renaming a prelude's const in the extractor -> `FAIL extract range.js`, exit 1.
