//! W7.S5.t.css_parse.20261211.a: a bound on how deeply CSS may nest before it reaches a parser.
//!
//! Our parser, Stylo's rule/value/selector parsers and Stylo's computed-value code all recurse once
//! per nested block, so a page of `@media{` or `calc(` repeated 20,000 times overflowed the stack and
//! killed the process. Stylo is not ours to change (invariant I2), so what it is *handed* is bounded:
//! the contents of any `{}`, `()` or `[]` block beyond [`MAX_CSS_NESTING`] levels are removed, the
//! empty block stays, and the rest of the text is untouched. The emptied construct is then invalid or
//! empty by ordinary CSS error handling.
//!
//! The levels are counted by `cssparser`'s tokenizer (the one Stylo uses), so a bracket inside a
//! string, comment, escape or `url()` is not a level. The walk recurses at most `MAX_CSS_NESTING`
//! deep, and the tokenizer skips the over-deep block without recursing.
//!
//! Not bounded here: depth that only appears at computed-value time, when a chain of custom
//! properties is substituted into itself (see the follow-up row in `docs/sprint/GRAPH.tsv`).

use cssparser::{Parser, ParserInput, Token};
use std::borrow::Cow;
use std::ops::Range;

/// The most blocks that may be open at once. Hand-written and minified sheets stay in the low tens.
pub const MAX_CSS_NESTING: usize = 128;

/// `css` with the contents of every block nested deeper than [`MAX_CSS_NESTING`] removed.
/// Borrowed (unchanged) when nothing is that deep.
pub fn bound_nesting(css: &str) -> Cow<'_, str> {
    // A block can only be opened by one of these bytes, so their count bounds the depth.
    let openers = css.bytes().filter(|b| matches!(b, b'{' | b'(' | b'['));
    if openers.take(MAX_CSS_NESTING + 1).count() <= MAX_CSS_NESTING {
        return Cow::Borrowed(css);
    }
    let mut cuts = Vec::new();
    let mut input = ParserInput::new(css);
    walk(&mut Parser::new(&mut input), 0, &mut cuts);
    if cuts.is_empty() {
        return Cow::Borrowed(css);
    }
    let mut out = String::with_capacity(css.len());
    let mut kept = 0;
    for cut in cuts {
        out.push_str(&css[kept..cut.start]);
        kept = cut.end;
    }
    out.push_str(&css[kept..]);
    Cow::Owned(out)
}

/// Whether `css` nests deeper than [`MAX_CSS_NESTING`]: for callers that refuse such text outright.
pub fn nests_too_deep(css: &str) -> bool {
    matches!(bound_nesting(css), Cow::Owned(_))
}

/// Visit the blocks of one level; `depth` is the number of blocks already open around it.
fn walk(input: &mut Parser<'_, '_>, depth: usize, cuts: &mut Vec<Range<usize>>) {
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        if !matches!(
            token,
            Token::Function(_)
                | Token::ParenthesisBlock
                | Token::SquareBracketBlock
                | Token::CurlyBracketBlock
        ) {
            continue;
        }
        // The closure consumes the whole block and never fails, so there is no error to handle.
        let _ = input.parse_nested_block(|block| {
            if depth < MAX_CSS_NESTING {
                walk(block, depth + 1, cuts);
            } else {
                let start = block.position().byte_index();
                while block.next_including_whitespace_and_comments().is_ok() {}
                let end = block.position().byte_index();
                if end > start {
                    cuts.push(start..end);
                }
            }
            Ok::<_, cssparser::ParseError<'_, ()>>(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(s: &str) -> usize {
        let (mut now, mut max) = (0usize, 0);
        for b in s.bytes() {
            match b {
                b'(' | b'{' | b'[' => now += 1,
                b')' | b'}' | b']' => now = now.saturating_sub(1),
                _ => {}
            }
            max = max.max(now);
        }
        max
    }

    #[test]
    fn shallow_text_is_borrowed() {
        let many = "a{color:rgb(0,0,0)}".repeat(1000);
        assert!(matches!(bound_nesting(&many), Cow::Borrowed(_)));
        let at_limit = "(".repeat(MAX_CSS_NESTING) + &")".repeat(MAX_CSS_NESTING);
        assert!(!nests_too_deep(&at_limit));
    }

    #[test]
    fn deep_blocks_are_emptied_and_the_rest_is_kept() {
        for (open, close) in [("@media all{", "}"), ("calc(", ")"), ("[", "]")] {
            let css = format!(
                "a{{b:c}}{}x{}z{{y:é}}",
                open.repeat(5000),
                close.repeat(5000)
            );
            let out = bound_nesting(&css);
            assert_eq!(depth(&out), MAX_CSS_NESTING + 1, "{open}");
            assert!(
                out.starts_with("a{b:c}") && out.ends_with("z{y:é}"),
                "{open}"
            );
        }
    }

    #[test]
    fn unterminated_blocks_are_bounded_too() {
        assert!(depth(&bound_nesting(&"(".repeat(100_000))) <= MAX_CSS_NESTING + 1);
    }

    /// Text that only *looks* like it closes blocks must not hide the real depth.
    #[test]
    fn brackets_in_strings_comments_escapes_and_urls_are_not_levels() {
        for filler in [
            "\")\"",
            "/*)*/",
            "\\)",
            "url(a\\))",
            "url(\"}\")",
            "u\\72l(a\"b)",
        ] {
            let css = format!("calc({filler} ").repeat(1000);
            let out = bound_nesting(&css);
            assert!(out.len() < css.len() / 4, "{filler}: {}", out.len());
        }
        for harmless in ["\"(((\"", "/*(((*/", "\\(", "url(a{{{)"] {
            let css = format!("a{{b:{}}}", format!("{harmless} ").repeat(1000));
            assert!(!nests_too_deep(&css), "{harmless}");
        }
    }
}
