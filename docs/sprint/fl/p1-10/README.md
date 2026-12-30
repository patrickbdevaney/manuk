# FL.P1.10: folding the act settles on an idle page

`Page::settle_async` now asks the page one question first (no timer, fetch, microtask, promise job, socket op,
script navigation, injected script, frame, unfired stylesheet link or live animation). If nothing is queued it
skips the three 600 ms clock slices and adds the same 1800 virtual ms to the horizon. `MANUK_SETTLE_FOLD=off`
restores the full settle; `=always` is the gate mutant (folds with work pending).

- `settle-ab.tsv`: `bench/conc/fl_p1_10_ab.py 3 15`, one binary, arms interleaved, load1 40-45.
  Settle sum of the walk click: off 1.84-1.95 ms, on 0.17-0.18 ms (bar 0.3).
- `grid.tsv`: the 7 traces plus iso, N=1 and N=5. Fold on: all pass. Mutant: `late` 0/1 and 0/5.
- `c1-late.tsv`: `bench/agent-tasks/c1_settle.py`, manuk arm. Fold on: late fixtures 3/3; mutant: late fetch 0/3.
- `engine/page/tests/fl_p1_10_settle_fold.rs`: red under `always` and under `off`.

Instrument note: the held `MANUK_PHASE_TIMING` lines were flushed inside the `settle` stage clock. The flush
now follows `effect-diff`, so both arms above are clean; older `settle` rows (0.64 ms, FL.P1.2.b.a) include it
and are not comparable with these.
