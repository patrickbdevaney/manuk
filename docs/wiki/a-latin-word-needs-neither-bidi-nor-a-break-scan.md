# A Latin word needs neither bidi nor a break scan

**What.** A repeat layout of a text-heavy page (`tests/fixtures/scroll/heavy.html`, 4.5k nodes) spent
most of its time in per-word overhead that could not change any answer (W7.H6.4.b.a, found by sampling
an unstripped build with gdb):

- `reorder_line_bidi` ran UAX #9 over every LTR line. With an LTR base, nothing below U+0590 can leave
  level 0 (`cannot_reorder_under_ltr`).
- `push_word` ran the UAX #14 scanner over every word. ASCII letters and digits with trailing
  `.,;:!?` have no interior opportunity (`is_plain_word`). `-` and `/` do, and are not in the set.
- `break_overwide_words` rebuilt the item list though no item asked for `overflow-wrap`.
- `MANUK_INLINE_TRACE` was read from the environment once per inline item.
- `text_style` resolved the family list twice; `FontContext::measure` allocated a `String` per cache hit.

**Invariant.** Each fast path must give the slow path's answer. The test
`plain_word_and_ltr_fast_paths_agree_with_the_full_algorithms` enumerates it, and goes red if the
threshold is raised past the Hebrew block or if `-` is admitted as a plain word character.

**Not done.** `StyleMap` still hashes `NodeId` with SipHash, which shows in the same profile.
`FontContext`'s measure cache is not cleared when a web font registers (pre-existing, unchanged).
