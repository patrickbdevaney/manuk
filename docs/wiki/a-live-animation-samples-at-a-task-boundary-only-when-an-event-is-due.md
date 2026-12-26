# A live animation re-cascades at a task boundary only when an event is due

`document.__manukTransitionTick` (run before every macrotask) used to force a whole-page cascade+relayout whenever
`animation::is_live()`. On bestbuy a never-ending CSS animation made that ~50-80 ms per task (3.5 s of the 5 s drain).
Now `animation::event_due_at(now)` gates it: a live animation forces the boundary reflow only when sampling would queue
`animationstart`/`animationend`/a finite-count `animationiteration` (or `needs_sample` is set). An infinite animation's
iteration events coalesce into the next sample (any other reflow or frame). `MANUK_ANIM_TICK_ALWAYS=1` restores the old
behaviour (the gate's mutant). Evidence: docs/sprint/evidence/USABLE.1.d.a.a.a.a.a.a/SUMMARY.txt.
