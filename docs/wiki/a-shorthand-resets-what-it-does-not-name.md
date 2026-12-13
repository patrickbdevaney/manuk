# A shorthand resets what it does not name (MinimalCascade: `background`, `float`)

`manuk-agent` cascades with **MinimalCascade**, not Stylo (`agent/Cargo.toml`), so its gaps are what the
agent sees.

- `background: none` / `url(..)` / `0 0` must set the background colour back to transparent. It was left
  alone, so an `<input style="background:none;color:#fff">` kept the UA white, its typed value measured
  white-on-white, and the shield dropped **the whole field** from the a11y tree. The agent saw its own
  search box vanish after typing into it. A value with a token we cannot read (an unsupported colour
  function) still changes nothing.
- An absolute or fixed box computes `float: none` (CSS 2.1 §9.7). `float: left; position: absolute` was
  floated anyway: an icon button after a 46px block laid out 94px tall, reached into the content row,
  and that row was reported as a `MODAL OVERLAY`.

Gate: `mcp/tests/search_field.rs`, plus the unit test in `engine/css/src/lib.rs`.
