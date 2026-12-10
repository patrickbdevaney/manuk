# Grid placement by named line (`grid-column: a / b`)

Stylo's computed `<grid-line>` carries an `ident` (custom-ident) beside `line_num`/`is_span`. `grid_line_to_ours`
only read the numbers, so a named line mapped to `GridLine::Auto` and the item took one auto-placed cell.
Now `stylo_map::grid_line_ident` fills `ComputedStyle::grid_{column,row}_idents` (`(name, n, is_span)`), and
`taffy_tree::grid_line` emits `GridPlacement::NamedLine` / `NamedSpan`. The container hands taffy its line
names through `grid_template_{column,row}_names` (`line_names`), which reuses the lockstep-expanded list
`template_line_names` builds; templates containing an auto-repeat pass no names (the count is taffy's, the
names would drift). Seen on the Guardian (`.grid{[grid-start] 0px … [grid-end]}`), where the hero
`<video>` was 0px wide, so the OS-decoded frames (W7.H8.e.a) had nowhere to paint.
Gate: `engine/page/tests/g_grid_named_line_placement.rs`.

Also (W7.H8.e.a): `manuk_page::set_os_video_codecs(true)` (the shell sets it when the confined OS decoder is
available) stops `<source type="…codecs=hvc1/vp9…">` being skipped by `media_type_rejected`; the webm
container is still rejected (no demuxer), so selection falls through to the mp4 `<source>`.
