//! Container query length units (`cqw cqh cqi cqb cqmin cqmax`).
//!
//! The servo build of Stylo parses them only under its `gecko` feature, so the whole declaration is
//! dropped, and Stylo is not patched here (I2). Instead `50cqw` becomes
//! `calc(50 * var(--manuk-cqw,1vw))`. The sized re-pass declares `--manuk-cqw` / `--manuk-cqh` on the
//! children of every query container ([`container_vars`]), so inheritance resolves each use against
//! its nearest container; with no container the `var()` fallback is the spec's own (the viewport).
//!
//! Known gap: an unregistered custom property holding a cq unit substitutes where it is DECLARED,
//! not where it is used. Horizontal writing modes only (`cqi` = `cqw`, `cqb` = `cqh`).

use std::borrow::Cow;

const W: &str = "var(--manuk-cqw,1vw)";
const H: &str = "var(--manuk-cqh,1vh)";

/// The declarations a query container hands to its children, from its content-box size.
pub(crate) fn container_vars(width: Option<f32>, height: Option<f32>) -> String {
    let mut out = String::new();
    if let Some(w) = width {
        out.push_str(&format!("--manuk-cqw:{}px;", w / 100.0));
    }
    if let Some(h) = height {
        out.push_str(&format!("--manuk-cqh:{}px;", h / 100.0));
    }
    out
}

fn ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'\\' | b'#') || c >= 0x80
}

/// Where the number ending just before `end` starts, or `None` if what is there is not a number
/// (it is the tail of an identifier or a hash).
fn number_start(b: &[u8], end: usize) -> Option<usize> {
    let digits = |mut j: usize| {
        while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'.') {
            j -= 1;
        }
        j
    };
    let mut j = digits(end);
    if !b[j..end].iter().any(u8::is_ascii_digit) {
        return None;
    }
    // Exponent: `1e2cqw`, `1e-2cqw`.
    let e = match j.checked_sub(1).map(|i| b[i]) {
        Some(b'+' | b'-') => j.checked_sub(2),
        _ => j.checked_sub(1),
    };
    if let Some(e) = e.filter(|&e| matches!(b[e], b'e' | b'E')) {
        let m = digits(e);
        if b[m..e].iter().any(u8::is_ascii_digit) {
            j = m;
        }
    }
    if j > 0 && matches!(b[j - 1], b'+' | b'-') {
        j -= 1;
    }
    (j == 0 || !ident_byte(b[j - 1])).then_some(j)
}

/// The unit starting at `at`: its length, what one of it multiplies, and its viewport twin.
fn unit_at(b: &[u8], at: usize) -> Option<(usize, Cow<'static, str>, &'static str)> {
    let rest = &b[at..];
    if !rest.get(..2)?.eq_ignore_ascii_case(b"cq") {
        return None;
    }
    let is = |s: &[u8]| {
        rest.get(2..2 + s.len())
            .is_some_and(|r| r.eq_ignore_ascii_case(s))
    };
    let (len, term, twin): (usize, Cow<'static, str>, _) = if is(b"min") {
        (5, format!("min({W},{H})").into(), "vmin")
    } else if is(b"max") {
        (5, format!("max({W},{H})").into(), "vmax")
    } else if is(b"w") || is(b"i") {
        (3, W.into(), "vw")
    } else if is(b"h") || is(b"b") {
        (3, H.into(), "vh")
    } else {
        return None;
    };
    rest.get(len)
        .is_none_or(|&c| !ident_byte(c))
        .then_some((len, term, twin))
}

/// An `@supports` condition with its cq units spelled as viewport units, for the validity check only:
/// same grammar and type, and unlike `var()` the parser still judges the rest of the value.
pub(crate) fn as_viewport(cond: &str) -> Cow<'_, str> {
    let b = cond.as_bytes();
    let (mut out, mut last) = (String::new(), 0);
    for i in 0..b.len() {
        if let Some((len, _, twin)) = unit_at(b, i) {
            if number_start(b, i).is_some() {
                out.push_str(&cond[last..i]);
                out.push_str(twin);
                last = i + len;
            }
        }
    }
    if last == 0 {
        return Cow::Borrowed(cond);
    }
    out.push_str(&cond[last..]);
    Cow::Owned(out)
}

/// `css` (a sheet, or the text of a `style=` attribute) with every cq length in a declaration VALUE
/// rewritten. Selectors, at-rule preludes, strings, comments and `url()` are left alone.
pub(crate) fn rewrite(css: &str) -> Cow<'_, str> {
    let b = css.as_bytes();
    if !b.windows(2).any(|w| w.eq_ignore_ascii_case(b"cq")) {
        return Cow::Borrowed(css);
    }
    // Replacements `(start, end, text)`; those of the segment still being read sit past `committed`
    // and are dropped if it turns out to be a prelude.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let (mut committed, mut depth, mut in_value) = (0usize, 0u32, false);
    let mut segment = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = css[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 1);
            }
            b'(' => {
                depth += 1;
                let url = i >= 3 && b[i - 3..i].eq_ignore_ascii_case(b"url");
                let quoted = b[i + 1..]
                    .iter()
                    .find(|c| !c.is_ascii_whitespace())
                    .is_some_and(|c| matches!(c, b'"' | b'\''));
                if url && !quoted {
                    while i + 1 < b.len() && b[i + 1] != b')' {
                        i += if b[i + 1] == b'\\' { 2 } else { 1 };
                    }
                }
            }
            b')' => depth = depth.saturating_sub(1),
            b'{' => {
                edits.truncate(committed);
                if css[segment..i].contains("@supports") {
                    if let Cow::Owned(text) = as_viewport(&css[segment..i]) {
                        edits.push((segment, i, text));
                        committed = edits.len();
                    }
                }
                (depth, in_value, segment) = (0, false, i + 1);
            }
            b'}' => {
                committed = edits.len();
                (depth, in_value, segment) = (0, false, i + 1);
            }
            b';' if depth == 0 => {
                committed = edits.len();
                (in_value, segment) = (false, i + 1);
            }
            b':' if depth == 0 => in_value = true,
            b'c' | b'C' if in_value => {
                if let Some((len, term, _)) = unit_at(b, i) {
                    if let Some(start) = number_start(b, i) {
                        let text = format!("calc({} * {term})", &css[start..i]);
                        edits.push((start, i + len, text));
                        i += len - 1;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    if edits.is_empty() {
        return Cow::Borrowed(css);
    }
    let mut out = String::with_capacity(css.len() + edits.len() * 40);
    let mut last = 0;
    for (start, end, text) in edits {
        out.push_str(&css[last..start]);
        out.push_str(&text);
        last = end;
    }
    out.push_str(&css[last..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: &str) -> String {
        rewrite(x).into_owned()
    }

    #[test]
    fn values_are_rewritten() {
        assert_eq!(
            r("a{width:50cqw}"),
            "a{width:calc(50 * var(--manuk-cqw,1vw))}"
        );
        assert_eq!(
            r("height:-.5CQH"),
            "height:calc(-.5 * var(--manuk-cqh,1vh))"
        );
        assert_eq!(
            r("a{w:min(100cqi - 4rem, 1e2cqb);}"),
            "a{w:min(calc(100 * var(--manuk-cqw,1vw)) - 4rem, calc(1e2 * var(--manuk-cqh,1vh)));}"
        );
        assert_eq!(
            r("@container (min-width:1px){a:hover{margin:2cqmin 3cqmax}}"),
            "@container (min-width:1px){a:hover{margin:calc(2 * min(var(--manuk-cqw,1vw),var(--manuk-cqh,1vh))) \
             calc(3 * max(var(--manuk-cqw,1vw),var(--manuk-cqh,1vh)))}}"
        );
    }

    #[test]
    fn supports_conditions_keep_their_type() {
        assert_eq!(
            r("@supports (width:1cqw) and (height:2cqmin){a{b:c}}"),
            "@supports (width:1vw) and (height:2vmin){a{b:c}}"
        );
        assert_eq!(as_viewport("color: 5cqh"), "color: 5vh");
    }

    #[test]
    fn everything_that_is_not_a_value_is_left_alone() {
        for css in [
            r".w-\[50cqw\]:hover{color:red}",
            ".a:not(.b-5cqw){x:y}",
            "a:hover 5cqw{x:y}",
            "@container (min-width: 5cqw){a{x:y}}",
            "a{content:\"5cqw; b:1cqw\"}",
            "a{x:y /* w: 5cqw */}",
            "a{background:url(data:x;base64,AA/5cqw+B)}",
            "a{color:#5cqw;font-family:a1cqw;b:5cqwx;c:cqw}",
        ] {
            assert_eq!(r(css), css);
        }
    }
}

/// FL.H3.3.a: Stylo's `container` SHORTHAND is `engine = "gecko"` only (stylo-0.19 `shorthands.toml`), so the
/// servo build drops `container: aside / inline-size` at parse while its two longhands parse fine. Tailwind v4's
/// `@container/aside` emits exactly that shorthand, so every `@xl/aside:*` rule on proton.me/mail never matched
/// (the trust row stayed a column). Expand it to `container-name` + `container-type` in the source text.
/// `css` is a sheet or a `style=` attribute; selectors (a `{` before the next `;`/`}`) are left alone.
pub(crate) fn expand_container_shorthand(css: &str) -> Cow<'_, str> {
    if !css.to_ascii_lowercase().contains("container") {
        return Cow::Borrowed(css);
    }
    let b = css.as_bytes();
    let mut out = String::new();
    let (mut copied, mut i) = (0usize, 0usize);
    let mut at_decl = true; // previous significant byte opens a declaration position
    while i < b.len() {
        let c = b[i];
        if c == b'\\' {
            i += 2;
            at_decl = false;
            continue;
        }
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c && b[i] != b'\n' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            at_decl = false;
        } else if matches!(c, b'{' | b';' | b'}') {
            at_decl = true;
        } else if c.is_ascii_whitespace() {
        } else if at_decl && b.len() >= i + 9 && b[i..i + 9].eq_ignore_ascii_case(b"container") {
            let mut j = i + 9;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if b.get(j) == Some(&b':') {
                let vstart = j + 1;
                let (mut k, mut depth) = (vstart, 0u32);
                while k < b.len() {
                    match b[k] {
                        b'(' => depth += 1,
                        b')' => depth = depth.saturating_sub(1),
                        b';' | b'}' | b'{' if depth == 0 => break,
                        _ => {}
                    }
                    k += 1;
                }
                if b.get(k) != Some(&b'{') {
                    let raw = css[vstart..k].trim();
                    let (val, imp) = match raw.to_ascii_lowercase().rfind("!important") {
                        Some(p) => (raw[..p].trim(), " !important"),
                        None => (raw, ""),
                    };
                    let (name, ty) = match val.split_once('/') {
                        Some((n, t)) => (n.trim(), t.trim()),
                        None => (val, ""),
                    };
                    let global = matches!(
                        val.to_ascii_lowercase().as_str(),
                        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
                    );
                    if !val.is_empty() {
                        let (n, t) = if global {
                            (val, val)
                        } else {
                            (name, if ty.is_empty() { "normal" } else { ty })
                        };
                        out.push_str(&css[copied..i]);
                        out.push_str(&format!("container-name:{n}{imp};container-type:{t}{imp}"));
                        copied = k;
                    }
                    i = k;
                    at_decl = false;
                    continue;
                }
            }
            at_decl = false;
        } else {
            at_decl = false;
        }
        i += 1;
    }
    if copied == 0 {
        return Cow::Borrowed(css);
    }
    out.push_str(&css[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod container_shorthand_tests {
    use super::expand_container_shorthand as x;

    #[test]
    fn expands_name_and_type() {
        assert_eq!(
            x(".c{container:aside/inline-size}"),
            ".c{container-name:aside;container-type:inline-size}"
        );
        assert_eq!(
            x(".c{color:red; container : a b / size !important;}"),
            ".c{color:red; container-name:a b !important;container-type:size !important;}"
        );
        assert_eq!(x("container:n"), "container-name:n;container-type:normal");
        assert_eq!(
            x(".c{container:inherit}"),
            ".c{container-name:inherit;container-type:inherit}"
        );
    }

    #[test]
    fn leaves_selectors_and_other_properties_alone() {
        for s in [
            ".container:hover{color:red}",
            "a{container-type:size}",
            "container:hover{x:y}",
            "a{--container:x/y}",
            "a{background:url(container:x)}",
            "a{content:\"container:a/b\"}",
            "@media x{container:hover{color:red}}",
        ] {
            assert_eq!(x(s), s, "{s}");
        }
    }
}
