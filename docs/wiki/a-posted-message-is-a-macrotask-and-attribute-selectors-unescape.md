# A posted message is a macrotask, and attribute-selector values are unescaped

> Landed USABLE.1.a.a. Gates: `engine/page/tests/g_messagechannel_is_a_macrotask.rs`, `engine/page/tests/g_attr_selector_escapes.rs`
> (each red when its fix is reverted). chrome_ver=145.0.7632.116.

## The mechanism

1. **`MessageChannel.postMessage` rode the microtask queue** (event_loop.rs prelude shim). React's scheduler yields every 5 ms by
   posting a message and returning, expecting the event loop to run other tasks first. As a microtask, the continuation ran before
   any network completion, so a hydrating Next app that had suspended on a chunk still in flight spun on the microtask queue and the
   chunk could never be delivered: `queueMicrotask` was called 25 000 times in 2 s, `new URL` (the AppRouter's `useMemo`) 5 000
   times, the task hit the 5 s budget and the page painted 0 px. Delivery is now `__enqueue(fn, 0)`: due now, FIFO, not clamped.
2. **Attribute-selector values were not CSS-unescaped.** `[name=oath\:guce\:consent-host]` (Yahoo's CMP) kept the backslashes and
   matched nothing; `\3a ` (hex escape, whose one terminating space belongs to the escape) was split at the space and threw
   `SyntaxError`. `parse_attr_value` now scans escapes and decodes the value (quoted or not); `scan_ident` in the validator
   consumes a hex escape's trailing space. The CMP no longer logs "Required oath:guce:consent-host meta tag is not present".

## How it was found

An env-gated prelude (uncommitted) hooking `Error`, `queueMicrotask`, `URL`, `history.*State` on the live origin; a stack of
`queueMicrotask` callers showed `performWorkUntilDeadline -> postMessage -> queueMicrotask`. The page rendered fine from a
127.0.0.1 origin (chunks arrive instantly) and failed only on the real one: latency is what exposed the starvation.

## Measured

`scripts/human-scorecard.py` row h18 (login.yahoo.com, `--gui-path`): engine-blank 3/3 before; `usable` 3/3 after, content height
1088 px. Cold start 2.9-16.9 s across the three runs (still slow, follow-up).
