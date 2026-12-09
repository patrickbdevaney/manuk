# W7.H6.1 cold-start pricing (chrome_ver=145.0.7632.116, 2026-12-09, release build, 1 run per site)

Per-site `manuk render <url> --gui-path` wall seconds, the human-ux.py 6-site sample: h01 duckduckgo 4.64, h09 theguardian 27.99,
h17 login.live 1.65, h25 wikipedia 15.75, h33 facebook 3.77, h41 bankofamerica 11.39 (median of the 6 = 8.0 here; the scorecard's 15.77 s
is the 3-run median over all 18 runs). Chrome pin median on the same sample: 3.58 s (scorecard).

Where the time goes (MANUK_RENDER_DIAG + RUST_LOG=manuk_page=debug):
- wikipedia: prefetch+blocking scripts ~1.2 s; deferred+DCL done at 1.3 s; **settle_async to load = 8.1 s**; then stylesheets/images ~5 s more.
  The settle is not waiting on the network or sleeping: it is CPU. Each script round re-runs a full restyle+layout of an 11028 px
  document: cascade 500-650 ms + layout 1.1 s, ~1.7 s per forced reflow (3 in a row), then "FORCED-REFLOW BUDGET EXHAUSTED".
- theguardian: deferred done at 3.7 s, settle to load at 20.8 s (230 images follow).
So the 8 s settle budget is a ceiling that real pages hit because every geometry read/script round costs a whole-document cascade+layout.

Pricing: no single constant (settle budget, slice count, pump rounds) reaches <= 3.6 s without dropping content H5 scores
(cutting the budget trades visual-fidelity for time). The lever is incremental/dirty-subtree relayout and cascade (engine
layout+style), a multi-node engine project that moves cold-start only on pages with script-driven reflow (3 of 6 sample sites
sit above 10 s; the other 3 are already 1.6-4.6 s, i.e. near Chrome). Not landable as one node; BLOCKED with this measurement.
