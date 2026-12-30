# FL.H1.3.c — h15 dailymotion engine-blank

## Spinning task source
A zero-delay timer, `()=>{C.getPlayer(e).then(t).catch(a)}`, waiting for an injected player script (the other
queued task is webpack's chunk timeout). The page also has a `fetch` queued, so the drain yields to the host.
The parser-script and deferred-script phases both yield before the host has any fetch pump; the second was
counted as "unserved", the page was declared non-converging, and the injected scripts never ran.

Fix (tick 1516, 11a1f6617): a yield counts as unserved only after the host has taken fetches.
Gate fixture `g_unpumped_fetch_yield_keeps_loading`: green; red with `MANUK_UNPUMPED_YIELD_COUNTS=1`.

## Measurements, chrome_ver=145.0.7632.116
`ab.log`: one binary, base = `MANUK_UNPUMPED_YIELD_COUNTS=1`, interleaved, shared Chrome references, 24-core
machine with other users' jobs (loadavg 58-77 at the start and end).
- h15: base engine-blank 3/3; fix paints 2/3 (degraded, D=20.0 ink 0.12), r2 engine-blank.
- 10 controls of FL.H1.3 plus h53: usable 3/3 in both arms. h52 bestbuy: no Chrome reference in both arms.

`h15-load160.log`: h15 again, fix only, loadavg 101-160: paints 1/3.

The blank runs seen with debug logging end in "load budget exhausted" / "settle wall budget spent": the app's
boot did not finish inside the wall budget, so nothing had rendered. A wait for loadavg < 24 (90 min) never came.

## Gate verdict: NOT MET
"h15 not engine-blank 3/3" has not been observed in a scorecard set. The painted page is still the loading
skeleton (sidebar, cookie banner, placeholders), not the video lists.
