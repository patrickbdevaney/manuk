# A GUI tab in its own renderer paints from shipped frames

By default on Linux (`MANUK_ISOLATE=0` opts out, FL.S1.c) the shell (`shell/src/gui.rs`, `shell/src/iso_surface.rs`) keeps an `IsoTab` per http(s) tab in `App.iso`
(keyed by `TabId`) instead of an in-process `Page`. `start_fetch` diverts to `iso_load`; `paint_and_upload` asks the renderer for a
frame sized to the area below the chrome and `Canvas::from_rgba` wraps the composed window bytes (premultiplied RGBA, same as
`rgba_bytes`). Wheel goes to `TabReq::ScrollBy`, a tap to `TabReq::Click` (the renderer hit-tests; a link target comes back and the
shell `goto`s it so history stays the shell's). A renderer that dies while nobody talks to it is only noticed by polling:
`about_to_wait` runs `IsoTab::poll_dead` every 500 ms, otherwise the window keeps the stale page until the next input.
Reload (`goto_no_history` -> `start_fetch` -> `iso_load`) respawns a crashed tab's renderer.

Not yet in an isolated tab: find, selection, form focus/autofill, devtools, session restore of scroll — they all read `App.page`.
