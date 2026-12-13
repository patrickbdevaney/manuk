// Copyright 2014-2017 The html5ever Project Developers. See the
// COPYRIGHT file at the top-level directory of this distribution.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

use std::fmt;

pub(crate) fn to_escaped_string<T: fmt::Debug>(x: &T) -> String {
    // Escape each character of the Debug output as it is written, so the
    // intermediate `format!` String is never allocated.
    struct EscapeDefault<'a>(&'a mut String);

    impl fmt::Write for EscapeDefault<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            for c in s.chars() {
                self.0.extend(c.escape_default());
            }
            Ok(())
        }
    }

    let mut out = String::new();
    // Writing into a String cannot fail, and `write_str` never returns Err.
    let _ = fmt::write(&mut EscapeDefault(&mut out), format_args!("{x:?}"));
    out
}

/// If `c` is an ASCII letter, return the corresponding lowercase
/// letter, otherwise None.
pub(crate) fn lower_ascii_letter(c: char) -> Option<char> {
    match c {
        'a'..='z' => Some(c),
        'A'..='Z' => Some((c as u8 - b'A' + b'a') as char),
        _ => None,
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod test {
    use super::{lower_ascii_letter, to_escaped_string};

    // The original two-allocation implementation, kept here as the oracle.
    fn reference<T: std::fmt::Debug>(x: &T) -> String {
        let string = format!("{x:?}");
        string.chars().flat_map(|c| c.escape_default()).collect()
    }

    #[test]
    fn escaped_string_matches_reference() {
        let s = "tag\n\"quoted\" \\ é \u{1F600} \t";
        assert_eq!(to_escaped_string(&s), reference(&s));
        assert_eq!(to_escaped_string(&'\u{0}'), reference(&'\u{0}'));
        let v = vec![Some("a"), None, Some("")];
        assert_eq!(to_escaped_string(&v), reference(&v));
        assert_eq!(to_escaped_string(&"plain"), "\\\"plain\\\"");
    }

    #[test]
    fn lower_letter_a_is_a() {
        assert_eq!(lower_ascii_letter('a'), Some('a'));
    }

    #[test]
    fn lower_letter_A_is_a() {
        assert_eq!(lower_ascii_letter('A'), Some('a'));
    }

    #[test]
    fn lower_letter_symbol_is_None() {
        assert_eq!(lower_ascii_letter('!'), None);
    }

    #[test]
    fn lower_letter_nonascii_is_None() {
        assert_eq!(lower_ascii_letter('\u{a66e}'), None);
    }
}
