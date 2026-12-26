# The load trace names every JS eval

`MANUK_NET_TRACE` used to carry network, cascade, layout and `dynscript_*` spans only; on twitch.tv that
covered ~4.2 s of a ~13 s window and the rest sat in unnamed gaps. Every host-driven eval in
`engine/js/src/sm/event_loop.rs` (`eval`, `eval_string`: timer/task runner, microtask checkpoint, fetch
delivery) now emits `js_eval <dur_us> <file>`, and `stencil_cache::evaluate_page_script` emits
`js_script <dur_us> <url> inline#N`. `MANUK_NET_TRACE_NO_JS=1` drops them (the coverage gate's mutation).

`scripts/twitch-budget.py` takes the union of all named spans over the window and fails under 90%.
Measured on twitch: 92.5-93.2%; the missing time was page JS, mostly `event_loop_tick.js` (timer tasks) and
`event_loop_micro.js` (microtasks). Evidence: docs/sprint/w7/twitch-budget.md, "Coverage follow-up".

## Owner tags: who spends the event-loop time

With `MANUK_NET_TRACE` on, every macrotask and microtask also emits `js_owner <dur_us> <task|micro> <callback source>`
(`event_loop.rs` `trace_owner`; the microtask checkpoint then runs each microtask in its own eval so it can be named).
`python3 -I scripts/twitch-budget.py --owners <3 runs>` ranks the owners and fails under 80% top-10 coverage of
`event_loop_tick.js`+`event_loop_micro.js` time. `MANUK_NET_TRACE_NO_OWNER=1` drops the tags (the mutation: 0%, red).
Twitch: 99+% tagged; ~54% sits in one generic scheduler wrapper (`p1.onmessage`), so the next question is the callback behind it.
Evidence: docs/sprint/w7/twitch-owners.md.
