# FL.H1.4: search.yahoo (h94) rc=1

chrome_ver=145.0.7632.116, 2026-12-30, release build with the fix.

Before (HEAD df74d3087), run 10 of 10 `manuk render https://search.yahoo.com/ --gui-path`:

    Error: fetching https://search.yahoo.com/
    1: client error (SendRequest)
    2: connection error
    3: peer closed connection without sending TLS close_notify

After: 10 consecutive runs exit 0. `RUST_LOG=manuk_net=debug` shows the retry firing in runs 1, 3, 5 (twice)
and 10, error `UnexpectedEof`.

Scorecard (`card/`, corpus.tsv = h94 only, 3 runs): degraded D=11.5 ink_ratio=5.89 in 3/3. The frozen Chrome
reference is an "HTTP ERROR 500" page (card/h94.ref.png); manuk paints the search page (card/h94.r1.png).
The rubric is unchanged.
