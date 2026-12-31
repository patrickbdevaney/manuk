# The window tells the page about the pointer, and about time

FL.H2.h (2026-12-30). Three separate reasons a menu did nothing in `manuk browse` while the same page worked
headless or through the agent:

1. **No pointer moves.** `Page::dispatch_hover_at` existed and only the agent called it. The GUI changed the cursor
   shape on `CursorMoved` and told the page nothing, so `:hover`, `mouseenter` and `mouseover` never happened.
   Now the shell marks the move and flushes it once per loop turn (and before a press). Sandboxed tabs send
   `TabReq::Hover`, one in flight, newest position wins; an unchanged hover target replies `Unchanged` (no repaint).
2. **`:hover`/`:focus`/`:active` never matched `visibility`.** The Stylo build has no `visibility` property, so it is
   copied from the second cascade (`MinimalCascade`), whose selector matcher treated every dynamic pseudo-class as
   never matching. `li:hover > ul { opacity: 1; visibility: visible }` changed opacity and stayed hidden. Both
   matchers now read the same `Dom` state. Any property recovered from the second cascade has this shape of bug.
3. **Nothing advanced a CSS transition.** A transition is sampled at cascade time, and nothing re-cascaded after
   the input that started it: a fade-in menu kept its start value for good. `Page::step_transitions` is the
   window's frame step (in-process: `pump_live_page`; sandboxed: `TabReq::Pump`). It does not start live
   `@keyframes`.

Gates: `engine/page/tests/g_hover.rs` (the `visibility` claim) and `python3 bench/human-tasks/hover_gate.py`
(real window; `MANUK_ISOLATE=0` for the in-process path; red with `MANUK_NO_GUI_HOVER=1` or
`MANUK_NO_GUI_TRANSITIONS=1`).

Not covered: event coordinates on hover events are zero; hover inside `<iframe>` documents is not forwarded.
