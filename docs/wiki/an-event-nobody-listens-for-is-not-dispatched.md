# An event nobody listens for is not dispatched

Every host-synthesised event used to cost a script compile, a `__dispatchEvent` walk and an event-loop
drain, even when nothing could observe it. A click fires about a dozen hover and press events before
`click`, so on a small page they were most of the click.

`__quietEvent(nid, type)` (in `LISTENER_PRELUDE`, `engine/js/src/sm/dom_bindings.rs`) answers "no observer"
only when no node on the target-to-root path has a `__listeners` entry, an `on<type>` function or an
`on<type>` attribute, and `window` has neither a listener nor `on<type>`. The host then skips the dispatch
and its drain.

- A hover or press burst asks once, for all its types (`events_quiet`): when the whole burst is
  unobserved the host also skips the rect map and the reflow scope, which grow with the page.
- Only `pointer*`, `mouse*` and key events. `click` and friends always dispatch (activation behaviour).
- A skipped press or key event still sets sticky user activation.
- A `keydown` with a default editing action (contenteditable insert/delete/Shift+Enter, any Ctrl/Meta
  chord) takes the full path: the default action lives in the same script.
- Queued tasks drain at the next real dispatch or settle, not at the skipped event.
- A new listener registry that `__dispatchEvent` consults must be added to `__quietEvent` too.

Off switch `MANUK_NO_QUIET_EVENTS=1`. Gate `engine/page/tests/g_quiet_events.rs`, red with
`MANUK_QUIET_MUTATE=always`.

FL.P1.9: the engine's own listeners count too. The capture `keydown` listener that routes Escape to close
requests made every keydown observed, so typing never took the fast path. `__quietKey` now ignores that one
function (`__manukEscapeListener`) for keys other than Escape. An engine listener added to `__listeners` must
either be excluded the same way or it silently turns the path off. Off switch `MANUK_NO_KEYDOWN_QUIET=1`.

FL.P1.9.a: the input-path events (`input`, `beforeinput`, `focus`, `focusin`, `blur`, `focusout`, `selectionchange`,
`change`) are skipped the same way, in `PageContext::dispatch` and `dispatch_input_event`. A skip must keep the typed
insertion (`__insertTyped`, one definition shared with the loud path) and counts a `select` listener against `input`,
because the insertion queues `select`. Off switch `MANUK_NO_QUIET_INPUT=1`.
