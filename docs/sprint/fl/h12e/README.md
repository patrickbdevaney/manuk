# FL.H1.2.e: retry a refused plain-http connect

chrome_ver=145.0.7632.116, 2026-12-31, release build with the fix.

Gate `g_refused_connect_retry` (engine/net/tests): the port refuses the first dial and listens 150 ms later.
Green with the fix. With `|| refused(e)` disabled it fails: `Connection refused (os error 111)`.

h94 (search.yahoo.com, `corpus.tsv`), 3 runs in `card/`: degraded D=11.1/11.1/11.2, ink_ratio 5.61/5.65/5.76.
h94 is https; its hang-up retry is FL.H1.4. This run shows it has not regressed, not that this change moved it.
