# A prelude whose source varies per page cannot be compiled once

*W7.P1. A tiny-page navigate cost ~38 ms; 11-15 ms of it was compiling a string that only differed in seven values.*

## The gap

Every navigation builds a fresh JS global and runs the engine's JS preludes in it. Fourteen of them were already compiled once per runtime (PERF.1.4.a, `event_loop::precompile`, a stencil
cache keyed by file + exact source). `WINDOW_PRELUDE` (329 KB: `window`, `navigator`, `location`, ...) was not: it embedded the UA, platform, UA-CH values and the document URL by text substitution
(`%URL%`...), so its source differed on every page and the cache could never hit. Measured on a 15-node page: `from_dom` 26-28 ms, of which layout 0.06-0.18 ms and the window prelude 11-15 ms.

## The rule

**Keep per-document values out of cached source; pass them as data.** `install` now sets `globalThis.__wpv = {ua, platform, uaver, uafullver, uachplatform, uaarch, url}` with a one-line script, and the prelude
reads it into a closure variable and deletes the global. The prelude's text is then constant, goes through `event_loop::eval_stenciled`, and `MANUK_NO_STENCIL=1` falls back to a plain eval (the A/B arm).

## What not to do

Do not cache by hashing the substituted text (a different hash per URL, a growing cache) and do not leave `__wpv` on the global: a page could read it, and the second document of a runtime would see the first one's URL
if a reset were skipped. Gate: `bench/conc/w7_p1_prelude_check.py` (two navigations, stencil ON == OFF, no leaked `__wpv`; FAILs under `--mutate`). Numbers: `docs/sprint/w7/p1/ATTRIBUTION.md`.
