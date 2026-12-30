# A folded settle must prove every queue empty

An `act` settles twice (after the click event, and before the observation). Each settle ran three virtual-clock
slices, and each slice rebuilt the rect map, scroll geometry and snap candidates just to eval one assignment, on a
page with nothing to run.

`Page::settle_async` now returns early when nothing can happen: no timer, fetch, `__micro` or promise job, socket
op, script navigation, element scroll, unrun injected script, frame, unfired stylesheet link or live animation.
The probe is one eval, and it adds the 1800 virtual ms the three slices would have added to `__timeBudget`, so a
later settle sees the same horizon. It returns `true`, and the MCP layer then writes the `settled:` line without
a second queue read.

Errs towards a full settle: a new host-side queue that settle drains has to be added to `settle_is_quiet`.
The mutant `MANUK_SETTLE_FOLD=always` shows the failure (a click's `fetch` is never performed).

Instrument trap: held `MANUK_PHASE_TIMING` lines were flushed inside the `settle` stage clock, so the stage read
mostly stderr writes once the real work was gone. Flush after the clock is read.
