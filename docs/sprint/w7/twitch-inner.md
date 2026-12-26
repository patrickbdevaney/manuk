# twitch: the work behind the two generic event-loop owners (USABLE.0.a.b.b.a.a.a.a.a)

chrome_ver=145.0.7632.116. Command per run: `MANUK_JS_SAMPLE=1 MANUK_NET_TRACE=<d>/net.tsv target/release/manuk render https://www.twitch.tv/ -o out.png --width 1280 --height 720 --gui-path`; gate: `python3 -I scripts/twitch-budget.py --owners <3 runs>`.

Method: with `MANUK_JS_SAMPLE=1` (and tracing) each task/microtask runs in a 1 ms stack-sampling window (watchdog interrupt, engine/js watchdog.rs); the event loop traces one `js_stack` line per distinct stack. Inner function = innermost frame (line:col stripped).

Finding (3 runs, identical to within 2 points): both generic owners are the same work: **our own CSSOM `insertRule` path** (`__splitRules`, `__ruleOf`, `asArray` in event_loop_prelude.js / collections.js), reached from the page's styled-components-style `flushStyles` -> `insertRules` -> `insertRule`.

| owner | time | `__splitRules` | `asArray` | top-5 cover |
|---|---|---|---|---|
| task `p1.onmessage` scheduler wrapper | ~2.0-2.2 s | 72.5-73.7% | 3.8-4.1% | 80.8-82.5% |
| microtask `function(){0==(6&i3)&&n5()}` | ~1.4-1.5 s | 53.7-56.0% | 20.0-21.0% | 79.6-80.3% |

Mutation: runs without `MANUK_JS_SAMPLE` (o1-o3) have no `js_stack` lines: 0 samples, gate RED.
Sampling is a diagnostic: it perturbs timing slightly (wall 12.0-13.4 s vs 12.1-16.1 s unsampled).
Follow-up: make `__splitRules` incremental (node USABLE.0.a.b.b.a.a.a.a.a.a).
