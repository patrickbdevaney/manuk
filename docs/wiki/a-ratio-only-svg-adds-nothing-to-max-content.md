# A ratio-only `<svg>` adds nothing to a max-content width

**What.** `<svg viewBox>` with `auto` width and height has a ratio and no size. Two different questions
are asked about it, and `replaced_default_size` answered both with "all the space there is" (1e6):

- the flex **basis** inside a definite container: 1e6 is right, taffy shrinks it to the free space;
- the **max-content contribution** of a flex/grid container: Chrome 145 says 0
  (`width:max-content > flex > svg` is 0x0), or `height × ratio` once the height is decided.

The second is now answered in the closure of the flex/grid branch of `max_content_width_uncached`
(`ratio_only_svg`), so definite layouts are untouched.

**Why it was an agent bug, not a paint bug.** The blow-up moved text to x≈1e6. The injection shield reads
fragment coordinates, judged all 106 words of udriver `/trips` "offscreen", and dropped the nodes holding
them from the observation, including the "Show more trips" button. A `screenshot` call relaid the page out
and hid the fault, so the picture looked right while the observation was broken.

**How to find the next one.** `⚠hidden-text: N … (offscreen N)` on a page whose screenshot looks normal
means layout coordinates are wrong. `MANUK_SHIELD_REASONS=1` lists the withheld words.

**Not covered.** Percentage sizes (Chrome counts them differently), and an `inline-flex` `<button>` that
is a flex item still stretches (W7.A1.b.b.a.a).
