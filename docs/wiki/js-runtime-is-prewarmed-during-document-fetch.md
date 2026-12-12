# The JS runtime is built while the document request is in flight

> Landed PERF.1.4 (partial: see docs/sprint/PERF.md "PERF.1.4 results").

## Mechanism

- `manuk_js::prewarm()` (re-exported as `manuk_page::prewarm_js`) creates the thread's SpiderMonkey `Runtime` and evaluates a trivial
  script in a throwaway global, so mozjs registers its lazy thread-locals. `AgentBrowser::load_url` runs it in a `join` after `fetch_html`
  has been polled, i.e. with the request already out.
- It does NOT arm the teardown guard. The guard must register after every thread-local the page's scripts create, else exit aborts in
  `__call_tls_dtors`. `prewarm_settle()` arms it; `load_url` calls it from a drop guard so every path (fetch error included) gets it.
- One JS thread per process: only call `prewarm` on the thread that will run the page's scripts. The shell's background prefetch thread
  must not.
- `MANUK_NO_PREWARM=1` disables it (A/B arm). `engine/page/tests/g_prewarm_exit.rs` goes red if settle is missing.

## Limits

example.com script phase 51 -> 41.5 ms. The per-document global (`install` ~10 ms, event-loop preludes ~14 ms, 8 ms of it the 487 KB
prelude parse) is still on the critical path.

## One JS thread per process (PERF.1.4.c)

`prewarm()` skips when another thread already owns the engine (`engine_owned_elsewhere`) or it is shut down. Without the guard,
the multi-threaded `cargo test -p manuk-agent --lib` harness built a second live runtime on a second test thread: "outstanding
JS engine handles" abort then SIGSEGV (128 tests, 3/3 runs red at 29de29c2, 3/3 green after).

## Prelude stencils (PERF.1.4.a)

`prewarm()` also calls `event_loop::precompile`, which compiles the 14 static preludes (`event_loop_prelude.js` 487 KB first) to
SpiderMonkey stencils on the JS thread while the request is in flight. `event_loop::eval` instantiates + runs a cached stencil
(`eval_cached`, keyed by file name AND source pointer-equal text) instead of parsing; dynamic strings (`reflect_table.js`,
`determinism.js`, `wire_inline.js`) still go the plain route. `MANUK_NO_STENCIL=1` is the A/B arm.

- The stencils are released FIRST in `spidermonkey::teardown` (`release_stencils`). Left to the TLS destructor, exit segfaulted
  (rc -11, 7/7 runs) - `g_prewarm_exit` goes red on that.
- Measured (example.com, 7 paired runs, same binary, chrome_ver=145.0.7632.116): script phase 44.3 ms (`MANUK_NO_STENCIL=1`) -> 29.7 ms.
  Bar <= 25 NOT met. Remaining: native `install` ~10 ms, prelude *execution* 3.7 ms, reflect.js 2.1 ms, the rest of the 14 evals ~2 ms.

## Eager delazification is the default (W7.P1.a.a.a)

A stencil compiled with lazy inner functions saves the top-level parse only: every new realm still parses and compiles each prelude
function it calls, from source, per navigation. `compile_stencil` therefore sets `ParseEverythingEagerly`; `MANUK_STENCIL_EAGER=0`
is the lazy A/B arm. Tiny-page navigate 17.6-17.9 -> 14.1-14.2 ms (3 interleaved runs of 200, chrome_ver=145.0.7632.116). It costs
memory once, not per navigation, but only because dropped realms are collected (W7.P1.a.a). Gate: `bench/conc/w7_p1a_eager_ab.py`.
