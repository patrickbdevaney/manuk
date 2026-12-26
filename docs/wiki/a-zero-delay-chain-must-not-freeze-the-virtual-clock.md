# A zero-delay task chain must not freeze the virtual clock for delayed timers

The event loop orders tasks by `(due, seq)` and `__now` only moves when the next task is later than now. A chain that
re-posts at the current instant (React scheduler's MessageChannel `p1.onmessage`, `setTimeout(0)` loops) therefore keeps
`__now` at 0 while it runs, and every delayed timer queued behind it starves. On bestbuy that left the header's
`menu-lv-fallback`/`utility-nav-lv-fallback` placeholders in place (visible_text_len 931, no "Skip to content"); the
per-task animation reflow had only hidden it by making the chain end early. When a drain gives up on a spinner (task
ceiling or unserved fetch yield), `jump_clock_past_spinner` moves `__now` to the soonest delayed task inside
`__timeBudget`, so the next drain runs delayed work ahead of the chain's later re-posts. No wall time is read.
Mutant `MANUK_SPIN_CLOCK_OFF=1`. Evidence: docs/sprint/evidence/USABLE.1.d.a.c/SUMMARY.txt.
