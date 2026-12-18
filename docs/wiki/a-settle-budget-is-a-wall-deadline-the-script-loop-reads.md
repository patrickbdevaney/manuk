# A settle budget is a wall deadline the script loop reads

*USABLE.1.d. The page that kept running scripts for a minute after its 8 s were spent.*

## The gap

`Page::settle_async(budget)` gives a client-rendered page a few virtual seconds to mount, and checked
`started.elapsed() >= budget` only BETWEEN its steps. One step, `fetch_and_run_dynamic_scripts`, runs every
`<script src>` the page injected, each followed by a JS drain. On www.bestbuy.com (corpus h52) a poller
spins 1000 zero-delay tasks per drain with a fetch queued (1.8 s per drain, logged as "event loop yields to the
host: fetches are queued"), and dozens of injected scripts each paid that. The step overshot the 8 s budget
to over 60 s, so `render --gui-path` hit the scorecard's 60 s timeout 3/3.

## The rule

`settle_async` publishes `started + budget` in a thread-local (`SettleDeadline`); the dynamic-script loop
checks it before each script and stops the round when it has passed (logged: "settle wall budget spent").
Scripts left unrun stay pending. `MANUK_NO_SETTLE_DEADLINE=1` restores the unbounded loop (the red control).

Measured, h52 alone, 3 runs: cold 42.5-44.4 s and a painted PNG (was `engine:timeout` at 60 s 3/3); with
`MANUK_NO_SETTLE_DEADLINE=1`: timeout 60.2 s. The remaining ~35 s is load before settle (blocking scripts
and DCL ~5 s, then the first settle slice), a follow-up, not a claim of fixed.
