# Search for ASCII separators in CSS text as bytes, never by slicing the `&str`

`supports_condition_matches` walked a condition byte by byte and tested `c[i..].starts_with(" and ")`. `c[i..]` panics when `i` is inside a multibyte character, so any `@supports` condition containing non-ASCII text aborted the parse (nine nightly css_parse fuzz artifacts, 2026-12-16, one site, `engine/css/src/lib.rs`).

Fix: `b[i..].starts_with(b" and ")` on the byte slice. The separators are ASCII, so every split index found this way is a char boundary and the later `&c[start..i]` slices are safe. Same rule for any byte-indexed scan in the parsers: index `as_bytes()`, slice the `&str` only at offsets a match has proven.

Gate: `engine/css/tests/hostile.rs` (`every_fuzz_repro_is_survived` replays `supports-condition-multibyte-char-boundary`; `a_supports_condition_with_multibyte_text_parses`). Both panic at lib.rs:4428 without the fix and pass with it.
