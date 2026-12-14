# A supplement pass must find its rules wherever the construct nests

Stylo's servo build returns `false` from `parse_has()`, so a rule holding `:has()` is discarded and
`finish_passes` (`engine/css/src/stylo_engine.rs`) re-applies it with our own matcher. Which rules get
re-applied is decided by `Selector::has_relative()` in `engine/css/src/lib.rs`.

That filter only looked for a `:has()` sitting directly on a compound. The matcher handled
`:not(:has(..))` correctly (so `querySelector` was right), but the cascade never received the rule, and
`:is(:has(..))` / `:where(:has(..))` were dropped the same way. vimeo.com reserves its fixed header's
height with `#root:not(:has(.blog-page, ..)){padding-top:84px}`: the page slid up 84px and the hero
headline painted under the nav bar (W7.H5.2.a.b). The filter now recurses through `:not`/`:is`/`:where`,
as `incr.rs`'s sensitivity keys already did.

**Diagnosing the shape:** everything on a page offset by exactly the header height, with `querySelector`
agreeing with Chrome, points at a declaration missing from the cascade, not at positioning.

**Known limit:** the supplement applies its declarations after Stylo's cascade, ordered only among
themselves, so a `:has()` rule beats a more specific ordinary rule.

Gate: `engine/page/tests/w7h52ab_not_has_cascade.rs`.
