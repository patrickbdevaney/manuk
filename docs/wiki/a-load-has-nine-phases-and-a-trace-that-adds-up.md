# A page load has nine phases, and `MANUK_NET_TRACE` makes them add up

> Landed PERF.1. Instrument: `scripts/perf1-profile.py` (`--self-test` is its own gate). Report: `docs/sprint/PERF.md`.

## Mechanism

- `MANUK_NET_TRACE=<file>` (engine/net/src/nettrace.rs) appends one TSV line per event: `epoch`, `dns`, `connect`
  (a NEW connection: DNS + TCP + TLS, timed by `TimedConnector` around the pooled client's connector), `req`
  (start, time to headers, status, HTTP version), `body` (decoded bytes), plus `cascade` / `layout` from
  `restyle_and_layout` and `phase` from `load_async`'s `nav_phase` and `finish_loading`'s ledger. Unset, each hook is one `OnceLock` read.
- `a11y-dump` adds `mark navigate_returned` / `mark a11y_built`, so the agent's tree build is not billed to the load.
- The profiler cuts `[first request, navigate returned]` into slices and gives each slice to one phase by priority
  (cascade > layout > dns > connect_tls > doc_fetch > subres_fetch), then to the engine phase it sits in (parse, script, settle).
  The phases therefore sum to the load time exactly; startup, a11y and teardown come from independent clocks and sum to process wall.
- The cascade event is emitted at the END of the cascade, before layout starts. Emitting both after layout put the cascade
  interval on top of the layout (found by the 500 ms-injection gate before any number was kept).

## Limits

Chrome's side is Performance.getMetrics totals, not intervals, so its CPU phases are totals and its network phases are
shrunk by the CPU fraction. Compare phases to tens of ms, not single ms.

## A click's act_click_event is split by direct timers (FL.P1.2.b.a.a.a)

With `MANUK_PHASE_TIMING` set, `Page::dispatch_click_detail` times its five phases (`click_hover_restyle`, `click_hover_events`,
`click_pointer_pair`, `click_focus`, `click_activation_event`) with an RAII timer into a static queue. The agent drains it with
`manuk_page::take_click_stages()` only after its own `act_click_event` clock is read, so printing never inflates the stage being split.
Measured on the walk click: hover events are ~73% (2.56 of 3.5 ms); the page's own handler is 0.27 ms. Gate: `scripts/fl_p1_2_b_a_a_a_gate.py`.

## The click's rect map is built on the first geometry read (FL.P1.11)

Each hover, press and click dispatch used to walk the whole box tree into a node-to-rect map before running script. The
map is now published as a `manuk_js::LazyRects` placeholder and built when a script first reads geometry. On the
1500-row page with document-level `mouseover`/`mousedown` listeners: `click_hover_events` 4.31 -> 2.56 ms,
`click_pointer_pair` 2.07 -> 0.58 ms (3 runs each arm, one binary, chrome_ver 145.0.7632.116, load1 ~49-190, rows in
`docs/sprint/fl/p1-11/ab.tsv`). The quiet-path pages did not move. `MANUK_NO_LAZY_RECTS=1` is the eager arm.
