# A zero-delay poller yields to queued fetches

`run_deferred` (engine/js/src/sm/event_loop.rs) drains timers/microtasks but cannot perform `fetch`:
only the host does, after the drain returns. A page that polls `setTimeout(poll, 0)` for something
that fetch delivers (dailymotion's player/API wait) therefore spun the full 20,000-task ceiling, set
the give-up flag, and the host refused later script rounds, leaving a 13 px blank page.
Every 1000 tasks, if `__pendingFetches` is non-empty, the drain now returns WITHOUT recording a
give-up; the host performs the fetches and drains again. Gate: engine/page/tests/g_poller_yields_to_fetch.rs
(red with `MANUK_POLL_YIELD_OFF=1`). Not fixed: login.yahoo.com (one React task >5 s, preempted).
