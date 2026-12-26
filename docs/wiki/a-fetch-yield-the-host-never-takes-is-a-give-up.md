# A fetch-yield the host never takes is a give-up

`run_deferred` yields to the host every 1000 tasks while a fetch is queued (USABLE.0.a), so a poller waiting on that
fetch can see it land. The yield never counted as a give-up. On bestbuy a React-scheduler MessageChannel chain never
ends, and settle re-entered JS 16 times (stylesheet link events, clock evals) before its fetch pump took the request:
16 drains of exactly 1000 tasks (~2.8 s each), 41 s of an 8 s settle budget, 60 s timeouts in the scorecard.
Now a SECOND yield in a row with no `drain_pending` (the host's `take_fetches`) in between calls
`note_drain_stopped_short`, so later drains get the 250-task ceiling. A served yield (the host took the fetch) resets
the count and stays free. `MANUK_YIELD_UNSERVED_OFF=1` restores the old behaviour (mutant).
Gate: `engine/page/tests/g_unserved_fetch_yield_gives_up.rs`. Evidence: docs/sprint/evidence/USABLE.1.d.a/SUMMARY.txt.
