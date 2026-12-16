# A flex/grid container's `height:<percentage>` must reach taffy as a length

> Landed USABLE.0.a.b.b. Gate: `usable_0_a_b_b_percent_height_flex_container_gives_percent_children_a_height` (engine/layout/src/lib.rs), red with `MANUK_PCT_FLEX_H_OFF=1`.

## The mechanism

`layout_flex_or_grid` pinned the taffy root only for `height: <px>`; a percentage was left `auto`. A container whose own height is
`100%` of a definite containing block (twitch.tv: `html,body,.root{display:flex;flex-direction:column;height:100%}`) therefore lost
that definiteness for ITS percentage-height child: `.root` collapsed to 0 and the page painted only the body background.
`layout_block` knows the containing block's height (`pch`), so it records the resolved length in `Ctx::pct_container_h` and the
taffy hand-off reads it.

## Measured

twitch.tv: DOM was complete (860 chars of visible text, "Log In", "Sign Up", streams) but `.root` was 1024x0, so the render was
blank. After: scorecard h14 degraded (not engine-blank) 3/3 with chrome_ver=145.0.7632.116; with `MANUK_PCT_FLEX_H_OFF=1` broken 3/3.
`MANUK_RENDER_EVAL=<js>` (shell `render`) runs a probe after load; `console.warn` prints it.
