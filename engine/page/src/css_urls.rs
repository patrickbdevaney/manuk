//! FL.H1.10.c: a relative `url()` in a linked or imported stylesheet resolves against THAT sheet's
//! URL (CSS Values 4 §4.5), but the cascade parses every sheet with the document as its base. So the
//! text is rebased before it is parsed. Without it `/static/a/_common.css` + `url(images/logo.svg)`
//! asks for `/images/logo.svg`, a 404, and the logo is blank (maps.apple.com).

use std::borrow::Cow;

/// Rewrite every relative `url()` in `css` to an absolute URL against `sheet_url`. Comments and
/// strings are skipped; absolute, `data:`, fragment-only, empty and backslash-escaped URLs are left
/// as written.
pub(crate) fn rebase<'a>(css: &'a str, sheet_url: &str) -> Cow<'a, str> {
    let Ok(base) = url::Url::parse(sheet_url) else {
        return Cow::Borrowed(css);
    };
    let b = css.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80;
    let mut out = String::new();
    let mut copied = 0;
    let mut i = 0;
    // The index just past the string opening at `q`; an unterminated one ends at its newline.
    let string_end = |q: usize| {
        let mut j = q + 1;
        while j < b.len() && b[j] != b[q] && b[j] != b'\n' {
            j += if b[j] == b'\\' { 2 } else { 1 };
        }
        (j + 1).min(b.len())
    };
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = css[i + 2..].find("*/").map_or(b.len(), |e| i + 4 + e);
            }
            b'"' | b'\'' => i = string_end(i),
            b'\\' => i += 2,
            b'u' | b'U'
                if b.len() >= i + 4
                    && b[i..i + 4].eq_ignore_ascii_case(b"url(")
                    && (i == 0 || !ident(b[i - 1])) =>
            {
                let mut s = i + 4;
                while s < b.len() && b[s].is_ascii_whitespace() {
                    s += 1;
                }
                // (value start, value end, index past the value)
                let (from, to, next) = match b.get(s) {
                    Some(b'"' | b'\'') => {
                        let e = string_end(s);
                        let closed = e >= s + 2 && b[e - 1] == b[s];
                        (s + 1, if closed { e - 1 } else { s + 1 }, e)
                    }
                    _ => {
                        let e = css[s..].find(')').map_or(b.len(), |e| s + e);
                        (s, s + css[s..e].trim_end().len(), e)
                    }
                };
                i = next.max(i + 4);
                let raw = &css[from..to];
                if raw.is_empty()
                    || raw.starts_with('#')
                    || raw.contains('\\')
                    || url::Url::parse(raw).is_ok()
                {
                    continue;
                }
                let Ok(abs) = base.join(raw) else { continue };
                // A quoted value is replaced with its quotes; `Url` percent-encodes `"`.
                let quoted = from > s;
                let (cut_from, cut_to) = if quoted { (s, to + 1) } else { (from, to) };
                out.push_str(&css[copied..cut_from]);
                out.push('"');
                out.push_str(&abs.as_str().replace('"', "%22").replace('\\', "%5C"));
                out.push('"');
                copied = cut_to;
            }
            _ => i += 1,
        }
    }
    if copied == 0 {
        return Cow::Borrowed(css);
    }
    out.push_str(&css[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::rebase;

    const SHEET: &str = "http://h/static/app/_common.css?v=1";

    #[test]
    fn relative_urls_take_the_sheet_as_their_base() {
        for (from, to) in [
            (
                "a{b:url(images/l.svg)}",
                r#"a{b:url("http://h/static/app/images/l.svg")}"#,
            ),
            (
                "a{b:URL( '../f.png' ) no-repeat}",
                r#"a{b:URL( "http://h/static/f.png" ) no-repeat}"#,
            ),
            (
                r#"a{b:url("/r.png"),url(q.png )}"#,
                r#"a{b:url("http://h/r.png"),url("http://h/static/app/q.png" )}"#,
            ),
        ] {
            assert_eq!(rebase(from, SHEET), to, "{from}");
        }
    }

    #[test]
    fn everything_else_is_left_as_written() {
        for css in [
            "a{b:url(data:image/png;base64,AA==)}",
            "a{b:url(\"https://x/y.png\")}",
            "a{b:url(#clip)}",
            "a{b:url()}",
            r"a{b:url(a\).png)}",
            "/* url(c.png) */ a{content:\"url(s.png)\"}",
            "a{b:myurl(x.png)}",
            "a{b:url(",
            "a{b:url('",
            "a{}é\\",
        ] {
            assert_eq!(rebase(css, SHEET), css, "{css}");
        }
    }
}
