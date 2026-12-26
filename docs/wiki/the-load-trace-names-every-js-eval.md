# The load trace names every JS eval

`MANUK_NET_TRACE` used to carry network, cascade, layout and `dynscript_*` spans only; on twitch.tv that
covered ~4.2 s of a ~13 s window and the rest sat in unnamed gaps. Every host-driven eval in
`engine/js/src/sm/event_loop.rs` (`eval`, `eval_string`: timer/task runner, microtask checkpoint, fetch
delivery) now emits `js_eval <dur_us> <file>`, and `stencil_cache::evaluate_page_script` emits
`js_script <dur_us> <url> inline#N`. `MANUK_NET_TRACE_NO_JS=1` drops them (the coverage gate's mutation).

`scripts/twitch-budget.py` takes the union of all named spans over the window and fails under 90%.
Measured on twitch: 92.5-93.2%; the missing time was page JS, mostly `event_loop_tick.js` (timer tasks) and
`event_loop_micro.js` (microtasks). Evidence: docs/sprint/w7/twitch-budget.md, "Coverage follow-up".
